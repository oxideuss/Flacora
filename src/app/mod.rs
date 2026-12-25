//! App state, messages from background threads, and user actions.
//! The download queue lives in `jobs`.

mod actions;
mod navigation;
mod notifications;
pub use navigation::Step;

pub use actions::HelperAction;
pub use notifications::{Notification, NotificationKind, UndoAction};

use crate::{
    extensions,
    extension_updates::{self, CheckState, Versions},
    jobs::Job,
    library::{self, Entry},
    runner::{JobEvent, JobHandle},
    services,
    store::{self, ExtensionStatus, Installed, Paths, Settings, Tools},
    updates,
};
use crate::compat::{Image, ImageCache, TextEdit, Tx, Waker};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread,
    time::Duration,
};

/// Key in `settings.preferred` of the resolver to use when several are installed.
pub const RESOLVER_KEY: &str = "resolver";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Downloads,
    Catalog,
    Library,
    Extensions,
    Settings,
    FlacChecker,
}

/// The part of Settings that is showing.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum SettingsSection {
    #[default]
    Downloads,
    Appearance,
    Defaults,
    Helpers,
    Queue,
    Storage,
    About,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum QueueFilter {
    #[default]
    All,
    Active,
    Choosing,
    Failed,
    Interrupted,
    Cancelled,
    Retrying,
    Done,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum LibraryStatusFilter {
    #[default]
    All,
    HasLyrics,
    Missing,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum LibrarySort {
    #[default]
    Newest,
    Title,
    Artist,
}

impl LibrarySort {
    pub const ALL: [LibrarySort; 3] = [LibrarySort::Newest, LibrarySort::Title, LibrarySort::Artist];

    pub fn label(self) -> &'static str {
        match self {
            LibrarySort::Newest => "Newest",
            LibrarySort::Title => "Title",
            LibrarySort::Artist => "Artist",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfirmAction {
    CancelAll,
    Exit,
    ClearUnsuccessful,
    RemoveExtension(String),
    RemoveAllExtensions,
    /// Downloads still need extensions that were all to be removed. A question of its own, so its
    /// button cannot turn into "Remove All" under the pointer once they finish.
    ExtensionsInUse,
    ResetDownloadSettings,
}

/// Coalesces rapid background disk saves without losing the latest mutation.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum SaveState {
    #[default]
    Idle,
    Saving,
    Dirty,
}

pub enum Msg {
    Loaded { installed: Vec<Installed>, settings: Box<Settings>, history: Result<(library::Database, Vec<Entry>), String>, queue: Result<crate::queue::Loaded, String> },
    PackagesPicked(Vec<PathBuf>),
    /// A downloaded FLAC got its last touches.
    Finished(crate::finishing::Event),
    /// A package file was installed (or refused).
    Imported(PathBuf, Result<Box<Installed>, String>),
    Removed(String, Result<(), String>),
    ExtensionsRemoved(Vec<(String, Result<(), String>)>),
    Tools(store::HelperPaths, Tools),
    /// Newest helper builds; `true` when the user asked for the check.
    HelpersChecked(bool, Result<crate::helpers::Latest, String>),
    HelperProgress(crate::helpers::Helper, f32),
    HelperInstalled(crate::helpers::Helper, Result<String, String>),
    UpdateChecked(Option<updates::Release>),
    ManualUpdateChecked(Result<Option<updates::Release>, String>),
    ExtensionVersionsChecked(Result<Versions, String>),
    ExtensionBackup(Result<(),String>),
    ReadBackup(Result<Box<crate::management::Backup>,String>),
    Checksum(Result<String,String>),
    ExtensionStatus { id: String, check: u64, status: ExtensionStatus },
    SettingsSaved(Result<(), String>),
    HistorySaved(Result<(), String>),
    QueueSaved(u64, Result<(), String>),
    QueueLoaded(Result<crate::queue::Loaded, String>),
    Job(u64, JobEvent),
    JobStaging(u64, tempfile::TempDir),
    Space(Option<u64>),
    Catalog(u64, JobEvent),
    CatalogArtwork(String, Option<Vec<u8>>),
    RecoveryFinished(u64, Result<(Vec<String>,String,u64), crate::protocol::Failure>),
    JobValidated(u64, Result<Vec<String>, String>),
    LyricsSaved(u64, Vec<String>, Result<crate::lyrics::Outcome, String>),
    LocalLyrics(String, Result<crate::lyrics::Outcome, String>),
    TagsWritten(u64, Result<library::TaggedTrack, String>),
    /// Cover art for a job: the cached file and its bytes.
    JobCover(u64, PathBuf, Vec<u8>),
    /// Bytes of a cached cover, for the history (`None` when the file could not be read).
    Image(String, Option<Vec<u8>>),
    LibraryFiles(u64, BTreeMap<String, library::SidecarInfo>),
    /// The free space on the download folder's drive.
    FreeSpace(Option<u64>),
    ScanFinished(library::collection::Scan),
    Editor(Box<library::editor::Event>),
    Upgraded(String, Result<Box<Entry>, String>),
    Relocated((u64, String), Result<Box<Entry>, String>),
    AudioIndexed(Vec<(String, library::collection::Audio)>),
    TrackSpecs(String, Option<library::TrackSpecs>),
    LibraryExported(Result<(PathBuf, usize), String>),
    Error(String),
}

/// Channel from background threads to `poll`, and the waker that runs it.
pub struct Link {
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    waker: Waker,
}

impl Link {
    pub fn new(waker: Waker) -> Link {
        let (tx, rx) = channel();
        Link { tx, rx, waker }
    }

    pub fn sender(&self) -> impl Fn(Msg) + Send + Sync + Clone + 'static {
        let tx = Arc::new(Mutex::new(self.tx.clone()));
        let waker = self.waker.clone();
        move |msg| {
            if let Ok(tx) = tx.lock() {
                let _ = tx.send(msg);
            }
            waker();
        }
    }
}

/// A running status command, which removing or replacing its extension stops.
#[derive(Clone)]
struct StatusCommand {
    handle: JobHandle,
    /// Disconnects once the command has ended.
    ended: Arc<Mutex<Receiver<()>>>,
    /// Set by [`Self::stop`]; a check that times out cancels its own handle.
    stopped: Arc<AtomicBool>,
}

impl StatusCommand {
    fn wait(&self) -> bool {
        let ended = self.ended.lock().unwrap_or_else(|error| error.into_inner());
        ended.recv_timeout(Duration::from_secs(10)) != Err(RecvTimeoutError::Timeout)
    }

    /// Stops the command; true once it has ended and its files can be replaced.
    fn stop(&self) -> bool {
        self.stopped.store(true, Ordering::SeqCst);
        self.handle.cancel();
        self.wait()
    }
}

pub struct App {
    pub paths: Paths,
    pub page: Page,
    pub url: TextEdit,
    /// The destination chosen for an exact Downloads draft.
    pub(crate) batch_destination: Option<(String, &'static services::Service)>,
    pub(crate) batch_manual: Option<String>,
    pub search: TextEdit,
    pub template_draft: TextEdit,
    pub catalog: crate::catalog::Catalog,
    pub flac_checker: crate::flac_checker::Checker,
    pub player: Option<crate::player::Playback>,
    /// Whether the volume changed since it was last saved.
    pub volume_unsaved: bool,
    pub loaded: bool,
    pub settings: Settings,
    pub settings_picker_open: Option<&'static str>,
    pub installed: Vec<Installed>,
    pub removing: BTreeSet<String>,
    pub jobs: Vec<Job>,
    pub next_job: u64,
    pub queue_paused: bool,
    pub queue_filter: QueueFilter,
    pub queue_menu_open: bool,
    /// The Library row whose actions menu is open.
    pub library_menu: Option<usize>,
    /// The player fills the window, with the lyrics.
    pub player_full: bool,
    /// The queue is open beside the page while the mini player plays.
    pub player_queue: bool,
    pub automation: crate::automation::Tools,
    pub finishing: crate::finishing::Finishing,
    pub history: Vec<Entry>,
    pub(crate) library_db: Option<library::Database>,
    pub(crate) library_revision: u64,
    pub library_sort: LibrarySort,
    pub scanning: bool,
    pub browse: library::browse::Browse,
    pub editor: library::editor::Editor,
    pub(crate) indexing: BTreeSet<String>,
    pub library_service: Option<String>,
    pub library_status_filter: LibraryStatusFilter,
    pub library_select_mode: bool,
    pub library_selected: BTreeSet<(u64, String)>,
    pub library_batch_lookup_open: bool,
    pub library_files: BTreeMap<String, library::SidecarInfo>,
    /// The free space on the download folder's drive, once known.
    pub free_space: Option<u64>,
    pub(crate) library_scan_serial: u64,
    pub lookup_picker: Option<(u64, String)>,
    /// The lookup whose log the Library shows.
    pub lookup_details: Option<u64>,
    pub track_inspector: Option<(u64, String)>,
    pub track_specs: BTreeMap<String, Option<library::TrackSpecs>>,
    pub pending_writes: BTreeSet<PathBuf>,
    pub extension_settings: Option<String>,
    pub extension_details:Option<String>,
    pub restore_extensions:Option<Box<crate::management::Backup>>,
    pub extension_status_details: Option<String>,
    pub extension_filter: Option<extensions::Kind>,
    pub(crate) settings_save: SaveState,
    pub(crate) history_save: SaveState,
    pub(crate) queue_lease: Option<std::fs::File>,
    pub(crate) queue_revision: u64,
    pub(crate) queue_fingerprint: Option<u64>,
    pub(crate) queue_saving: bool,
    pub queue_loading: bool,
    pub queue_error: Option<String>,
    pub(crate) provider_cooldowns: BTreeMap<String, u64>,
    /// Decoded covers by cached file path.
    pub images: BTreeMap<String, Image>,
    pub(crate) image_order: VecDeque<String>,
    pub image_cache: Option<ImageCache>,
    pub tools: Option<Tools>,
    /// Newest published helper builds, once checked.
    pub helper_latest: Option<crate::helpers::Latest>,
    /// Helpers being installed, with download progress from 0 to 1.
    pub helper_installs: BTreeMap<crate::helpers::Helper, f32>,
    pub available_update: Option<updates::Release>,
    pub checking_app_update: bool,
    pub extension_versions: Versions,
    pub extension_update_check: CheckState,
    pub extension_update_error: Option<String>,
    pub extension_status: BTreeMap<String, ExtensionStatus>,
    /// Offline placement retained when a later check cannot confirm recovery.
    offline_order: BTreeSet<String>,
    /// Extensions whose status check is running.
    pub checking: BTreeMap<String, u64>,
    /// The status commands behind those checks.
    status_commands: BTreeMap<String, StatusCommand>,
    pub(crate) status_queue: VecDeque<String>,
    pub(crate) status_serial: u64,
    pub(crate) cover_loading: BTreeSet<String>,
    /// Flacora's own icon, shown in the sidebar.
    pub logo: Option<Image>,
    pub project_logos: Option<[Image; 2]>,
    pub provider_logos: BTreeMap<&'static str, Image>,
    pub notice: Option<Notification>,
    pub info: Option<Notification>,
    pub notice_hovered: bool,
    pub info_hovered: bool,
    /// Notices screen readers have yet to say, and whether at once.
    pub unsaid: Vec<(bool, String)>,
    pub undo: Option<UndoAction>,
    /// Lookups started from the Library whose result is still to be reported.
    pub watched_lookups: Vec<u64>,
    pub confirm_action: Option<ConfirmAction>,
    pub settings_section: SettingsSection,
    pub(crate) places: navigation::History,
    /// Package files being installed.
    pub importing: usize,
    pub(crate) browsing_packages: bool,
    pub(crate) pending_imports: VecDeque<PathBuf>,
    pub(crate) pending_checks: BTreeSet<String>,
    /// Extension packages are being dragged over the window.
    pub drop_over: bool,
    pub flac_drop_over: bool,
    pub(crate) waker: Option<Waker>,
    pub link: Option<Link>,
    /// Interface-only state: pending file dialogs, the applied theme and the clock.
    pub(crate) shell: crate::ui::Shell,
}

impl Default for App {
    fn default() -> Self {
        App {
            paths: Paths::detect(),
            page: Page::Downloads,
            url: TextEdit::default(),
            batch_destination: None,
            batch_manual: None,
            search: TextEdit::default(),
            template_draft: TextEdit::default(),
            catalog: crate::catalog::Catalog::default(),
            flac_checker: crate::flac_checker::Checker::default(),
            player: None,
            volume_unsaved: false,
            loaded: false,
            settings: Settings::default(),
            settings_picker_open: None,
            installed: Vec::new(),
            removing: BTreeSet::new(),
            jobs: Vec::new(),
            next_job: 1,
            queue_paused: false,
            queue_filter: QueueFilter::All,
            queue_menu_open: false,
            library_menu: None,
            player_full: false,
            player_queue: false,
            automation: Default::default(),
            finishing: Default::default(),
            history: Vec::new(),
            library_db: None,
            library_revision: 0,
            library_sort: LibrarySort::Newest,
            scanning: false,
            browse: Default::default(),
            editor: Default::default(),
            indexing: BTreeSet::new(),
            library_service: None,
            library_status_filter: LibraryStatusFilter::All,
            library_select_mode: false,
            library_selected: BTreeSet::new(),
            library_batch_lookup_open: false,
            library_files: BTreeMap::new(),
            free_space: None,
            library_scan_serial: 0,
            lookup_picker: None,
            lookup_details: None,
            track_inspector: None,
            track_specs: BTreeMap::new(),
            pending_writes: BTreeSet::new(),
            extension_settings: None,
            extension_details:None,
            restore_extensions:None,
            extension_status_details: None,
            extension_filter: None,
            settings_save: SaveState::Idle,
            history_save: SaveState::Idle,
            queue_lease: None,
            queue_revision: 0,
            queue_fingerprint: None,
            queue_saving: false,
            queue_loading: false,
            queue_error: None,
            provider_cooldowns: BTreeMap::new(),
            images: BTreeMap::new(),
            image_order: VecDeque::new(),
            image_cache: None,
            tools: None,
            helper_latest: None,
            helper_installs: BTreeMap::new(),
            available_update: None,
            checking_app_update: false,
            extension_versions: Versions::default(),
            extension_update_check: CheckState::Idle,
            extension_update_error: None,
            extension_status: BTreeMap::new(),
            offline_order: BTreeSet::new(),
            checking: BTreeMap::new(),
            status_commands: BTreeMap::new(),
            status_queue: VecDeque::new(),
            status_serial: 0,
            cover_loading: BTreeSet::new(),
            logo: None,
            project_logos: None,
            provider_logos: BTreeMap::new(),
            notice: None,
            info: None,
            notice_hovered: false,
            info_hovered: false,
            unsaid: Vec::new(),
            undo: None,
            watched_lookups: Vec::new(),
            confirm_action: None,
            settings_section: SettingsSection::default(),
            places: navigation::History::default(),
            importing: 0,
            browsing_packages: false,
            pending_imports: VecDeque::new(),
            pending_checks: BTreeSet::new(),
            drop_over: false,
            flac_drop_over: false,
            waker: None,
            link: None,
            shell: Default::default(),
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.flush_queue();
        if self.link.is_none() {
            return;
        }
        if self.settings_save != SaveState::Idle {
            let _ = store::save_settings(&self.paths, &self.settings);
        }
        if self.history_save != SaveState::Idle && let Some(db) = &self.library_db {
            let _ = db.save(self.library_revision + 1, &self.history);
        }
    }
}

impl App {
    /// Sets up image decoding for covers and embedded artwork.
    pub fn images(&mut self, waker: Waker) {
        let cache = ImageCache::new(waker);
        self.logo = Some(cache.load(crate::LOGO));
        self.project_logos = Some(crate::ui::project_logos(&cache));
        self.provider_logos = services::LOGOS.into_iter().chain(extensions::METADATA_LOGOS)
            .map(|(id, bytes)| (id, cache.load(bytes))).collect();
        self.image_cache = Some(cache);
    }

    /// Connects background work to the window and starts loading.
    pub fn connect(&mut self, waker: Waker) {
        self.queue_loading = true;
        if self.image_cache.is_none() {
            self.images(waker.clone());
        }
        self.link = Some(Link::new(waker));
        let paths = self.paths.clone();
        self.background(move || {
            store::cleanup_stale_temps(&paths);
            // Nothing runs yet, so versions replaced by an update can go.
            crate::helpers::remove_old(&paths, crate::helpers::Helper::Browser);
            crate::helpers::remove_old(&paths, crate::helpers::Helper::Ffmpeg);
            Msg::Loaded {
                installed: store::load_installed(&paths),
                settings: Box::new(store::load_settings(&paths)),
                history: library::load(&paths),
                queue: crate::queue::load(&paths),
            }
        });
        self.background(|| Msg::UpdateChecked(updates::check()));
        self.check_extension_updates();
        self.check_helpers(false);
    }

    pub fn check_extension_updates(&mut self) {
        if self.extension_update_check == CheckState::Checking { return; }
        self.extension_update_check = CheckState::Checking;
        self.background(|| Msg::ExtensionVersionsChecked(extension_updates::check()));
    }

    pub fn background(&self, work: impl FnOnce() -> Msg + Send + 'static) {
        if let Some(link) = &self.link {
            let send = link.sender();
            thread::spawn(move || send(work()));
        }
    }

    pub fn background_opt(&self, work: impl FnOnce() -> Option<Msg> + Send + 'static) {
        if let Some(link) = &self.link {
            let send = link.sender();
            thread::spawn(move || {
                if let Some(msg) = work() {
                    send(msg);
                }
            });
        }
    }

    /// Applies every message that arrived; true when something changed.
    /// Startup hydration in the first second lands with `tx.instant()` so launch stays still.
    pub fn drain_with(&mut self, clock: f64, tx: &mut Tx) -> bool {
        let mut messages = Vec::new();
        if let Some(link) = &self.link {
            while let Ok(msg) = link.rx.try_recv() {
                messages.push(msg);
            }
        }
        let changed = !messages.is_empty();
        let mut startup_only = changed && clock < 1.0;
        for msg in messages {
            if !matches!(
                msg,
                Msg::Loaded { .. }
                    | Msg::Tools(..)
                    | Msg::HelpersChecked(false, _)
                    | Msg::UpdateChecked(_)
                    | Msg::ExtensionVersionsChecked(_)
                    | Msg::LibraryFiles(_, _)
                    | Msg::FreeSpace(_)
                    | Msg::Image(_, _)
                    | Msg::ExtensionStatus { .. }
            ) {
                startup_only = false;
            }
            self.apply(msg);
        }
        if startup_only {
            tx.instant();
        }
        changed
    }

    pub fn apply(&mut self, msg: Msg) {
        match msg {
            Msg::Loaded { installed, settings, history, queue } => {
                self.queue_loading = false;
                self.installed = installed;
                self.settings = *settings;
                self.flac_checker.analysis = self.settings.verifier.analysis;
                self.flac_checker.look = self.settings.verifier.look;
                self.template_draft = TextEdit::new(&self.settings.layout.template);
                match history {
                    Ok((db, entries)) => {
                        self.history = entries;
                        self.library_db = Some(db);
                    }
                    Err(error) => self.error(format!("Library unavailable. Changes cannot be saved: {error}")),
                }
                self.loaded = true;
                match queue {
                    Ok(queue) => self.restore_queue(queue),
                    Err(error) => self.queue_error = Some(error),
                }
                for installed in self.installed.clone() {self.migrate_extension_references(&installed);}
                self.load_catalog_home_if_idle();
                self.refresh_tools();
                self.load_history_covers();
                self.refresh_library_files();
                if self.importing == 0 {
                    self.check_all();
                } else {
                    self.pending_checks.extend(self.installed.iter().map(|i| i.manifest.id.clone()));
                    self.start_import();
                }
                self.pump();
            }
            Msg::PackagesPicked(mut files) => {
                self.browsing_packages = false;
                let count = files.len();
                files.retain(|file| file.extension().is_some_and(|ext| ext.eq_ignore_ascii_case(store::PACKAGE)));
                if files.len() != count {
                    self.warn(format!("Select only .{} extension packages.", store::PACKAGE));
                }
                if !files.is_empty() {
                    self.install_files(&files);
                }
            }
            Msg::Imported(file, result) => {
                self.importing = self.importing.saturating_sub(1);
                let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                match result {
                    Ok(installed) => {
                        self.success(format!("Installed {} {} from {name}", installed.manifest.name, installed.manifest.version));
                        self.add_installed(*installed);
                    }
                    Err(e) => self.error(format!("{name}: {e}")),
                }
                if self.importing == 0 {
                    self.load_catalog_home_if_idle();
                    for id in std::mem::take(&mut self.pending_checks) {
                        self.check_status(&id);
                    }
                    self.apply_waiting_batch_services();
                    self.pump();
                } else {
                    self.start_import();
                }
            }
            Msg::Removed(id, result) => {
                self.removing.remove(&id);
                match result {
                    Ok(()) => {
                        let name = self
                            .installed
                            .iter()
                            .find(|i| i.manifest.id == id)
                            .map(|i| i.manifest.name.clone())
                            .unwrap_or_else(|| id.clone());
                        self.forget_extension(&id);
                        self.load_catalog_home_if_idle();
                        self.success(format!("Removed {name}"));
                    }
                    Err(e) => {
                        self.error(e);
                        self.recheck_kept(&id);
                    }
                }
                self.pump_status_checks();
            }
            Msg::ExtensionsRemoved(results) => {
                let total = results.len();
                let mut removed = 0;
                let mut first_error = None;
                for (id, result) in results {
                    self.removing.remove(&id);
                    match result {
                        Ok(()) => {
                            self.forget_extension(&id);
                            removed += 1;
                        }
                        Err(error) => {
                            first_error.get_or_insert(error);
                            self.recheck_kept(&id);
                        }
                    }
                }
                self.load_catalog_home_if_idle();
                if let Some(error) = first_error {
                    self.error(format!("Removed {removed} of {total} extensions. {error}"));
                } else {
                    self.success(format!("Removed {removed} extension{}", if removed == 1 { "" } else { "s" }));
                }
            }
            Msg::Tools(paths, tools) => {
                if paths == self.settings.helpers {
                    self.tools = Some(tools);
                }
            }
            Msg::HelpersChecked(manual, result) => match result {
                Ok(latest) => self.helper_latest = Some(latest),
                Err(error) if manual => self.warn(error),
                Err(_) => {}
            },
            Msg::HelperProgress(helper, progress) => {
                if let Some(value) = self.helper_installs.get_mut(&helper) {
                    *value = progress;
                }
            }
            Msg::HelperInstalled(helper, result) => self.helper_installed(helper, result),
            Msg::UpdateChecked(release) => self.available_update = release,
            Msg::ManualUpdateChecked(result) => {
                self.checking_app_update = false;
                match result {
                    Ok(Some(release)) => {
                        self.success(format!("Flacora v{} is available.", release.version));
                        self.available_update = Some(release);
                    }
                    Ok(None) => {
                        self.available_update = None;
                        self.success(format!("Flacora v{} is up to date.", updates::CURRENT_VERSION));
                    }
                    Err(error) => self.warn(error),
                }
            }
            Msg::Checksum(result)=>match result {
                Ok(name)=>self.success(format!("{name} passed SHA-256 verification.")),
                Err(e)=>self.error(e),
            },
            Msg::ExtensionBackup(result)=>match result{
                Ok(())=>self.success("Extension settings backed up."), Err(e)=>self.error(e),
            },
            Msg::ReadBackup(result)=>match result{
                Ok(backup)=>self.restore_extensions=Some(backup),Err(e)=>self.error(e),
            },
            Msg::ExtensionVersionsChecked(result) => match result {
                Ok(versions) => {
                    self.extension_versions = versions;
                    self.extension_update_check = CheckState::Ready;
                    self.extension_update_error = None;
                }
                Err(error) => {
                    self.extension_update_check = CheckState::Failed;
                    self.extension_update_error = Some(error);
                }
            },
            Msg::ExtensionStatus { id, check, status } => {
                if self.checking.get(&id) == Some(&check) {
                    self.checking.remove(&id);
                    // A package whose installation then failed stopped the check, so it says nothing.
                    if self.status_commands.remove(&id).is_some_and(|command| command.stopped.load(Ordering::SeqCst)) {
                        if self.importing > 0 {
                            self.pending_checks.insert(id);
                        } else {
                            self.check_status(&id);
                        }
                        return;
                    }
                    if matches!(&status, ExtensionStatus::Unknown(_) | ExtensionStatus::Degraded)
                        && self.extension_sorts_as_offline(&id)
                    {
                        self.offline_order.insert(id.clone());
                    } else {
                        self.offline_order.remove(&id);
                    }
                    self.extension_status.insert(id, status);
                    self.pump_status_checks();
                    self.pump();
                }
            }
            Msg::SettingsSaved(result) => {
                if let Err(error) = result {
                    self.error(format!("Could not save settings: {error}"));
                }
                if self.settings_save.finish() {
                    self.save_settings();
                }
            }
            Msg::HistorySaved(result) => {
                if let Err(error) = result {
                    self.error(format!("Could not save the history: {error}"));
                }
                if self.history_save.finish() {
                    self.save_history();
                }
            }
            Msg::QueueSaved(fingerprint, result) => {
                self.queue_saving = false;
                self.queue_fingerprint = Some(fingerprint);
                match result {
                    Ok(()) => self.pump(),
                    Err(error) => {
                        self.queue_error = Some(format!("Could not save the queue: {error}"));
                    }
                }
            }
            Msg::QueueLoaded(result) => {
                self.queue_loading = false;
                match result {
                    Ok(queue) => { self.restore_queue(queue); self.pump(); }
                    Err(error) => self.queue_error = Some(error),
                }
            }
            Msg::Job(id, event) => self.job_event(id, event),
            Msg::JobStaging(id, staging) => {
                if let Some(job) = self.jobs.iter_mut().find(|j| j.id == id && j.is_running()) {
                    job.staging = Some(staging);
                }
            }
            Msg::Catalog(id, event) => {
                let finished=matches!(event,JobEvent::Exit(_));
                let provider=self.catalog.active_extension().map(str::to_owned);
                self.catalog.event(id, event);
                if finished && !self.catalog.busy() && let Some(provider)=provider {
                    self.log_attempt(provider,self.catalog.error.is_none(),None);
                }
                if finished && !self.catalog.busy() {
                    self.complete_saved_artwork();
                }
                if !self.catalog.busy() && let Some(action) = self.catalog.shelf.collecting.take()
                    && self.catalog.error.is_none() {
                    self.collect_catalog(action);
                }
            }
            Msg::CatalogArtwork(url, bytes) => self.catalog_artwork_loaded(url, bytes),
            Msg::RecoveryFinished(id, result) => match result {
                Ok((files,summary,bytes)) => {
                    if let Some(job)=self.jobs.iter_mut().find(|j|j.id==id) {
                        job.log.push(summary.clone());
                        job.control.verification=Some(summary);
                        job.control.saved_bytes=bytes;
                    }
                    self.download_placed(id, Ok(files));
                }
                Err(failure) => {
                    if let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) {
                        job.options_need_review = failure.code == "quality_unavailable";
                        job.control.failure = Some(failure.clone());
                    }
                    self.download_placed(id, Err(failure.message));
                }
            },
            Msg::JobValidated(id, result) => self.job_validated(id, result),
            Msg::Space(space)=>self.automation.low_space=space.filter(|v|*v<1024*1024*1024),
            Msg::LyricsSaved(id, files, result) => self.lyrics_saved(id, files, result),
            Msg::LocalLyrics(file, result) => {
                if let Ok(path) = std::path::absolute(&file) {
                    self.pending_writes.remove(&path);
                }
                match result {
                    Ok(crate::lyrics::Outcome::Embedded) => self.success("Lyrics embedded in the FLAC."),
                    Ok(crate::lyrics::Outcome::Preserved) => self.warn("The FLAC already has lyrics. Existing lyrics were kept."),
                    Err(error) => self.error(format!("Could not embed lyrics: {error}")),
                }
                self.refresh_track_specs(file);
                self.pump();
            }
            Msg::TagsWritten(id, result) => self.tags_written(id, result),
            Msg::JobCover(id, path, bytes) => self.job_cover(id, path, bytes),
            Msg::Image(path, bytes) => {
                self.cover_loading.remove(&path);
                if let Some(bytes) = bytes {
                    self.load_image(path, bytes);
                }
            }
            Msg::LibraryFiles(serial, files) => {
                if serial == self.library_scan_serial {
                    self.library_files = files;
                }
            }
            Msg::FreeSpace(space) => self.free_space = space,
            Msg::ScanFinished(scan) => self.finish_scan(scan),
            Msg::Finished(event) => self.on_finished(event),
            Msg::Editor(event) => self.on_edit_event(*event),
            Msg::Upgraded(path,result) => self.finish_upgrade(path,result),
            Msg::Relocated(key, result) => self.finish_relocation(key, result),
            Msg::AudioIndexed(index) => self.apply_audio_index(index),
            Msg::TrackSpecs(path, specs) => {
                self.track_specs.insert(path, specs);
            }
            Msg::LibraryExported(result) => match result {
                Ok((path, count)) => {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string());
                    self.success(format!(
                        "Exported {count} track{} to {name}",
                        if count == 1 { "" } else { "s" }
                    ));
                }
                Err(error) => self.error(format!("Could not export library: {error}")),
            },
            Msg::Error(e) if e.is_empty() => {}
            Msg::Error(e) => self.error(e),
        }
        self.checkpoint_queue();
    }

    fn add_installed(&mut self, installed: Installed) {
        let id = installed.manifest.id.clone();
        let alias=extensions::legacy_web_id(&id);
        let previous:Vec<String>=self.installed.iter().filter(|item| installed.manifest.replaces(&item.manifest.id) || alias==Some(item.manifest.id.as_str()))
            .map(|item|item.manifest.id.clone()).collect();
        self.migrate_extension_references(&installed);
        if self.extension_settings.as_deref().is_some_and(|old|installed.manifest.replaces(old)) {self.extension_settings=Some(id.clone());}
        self.installed.retain(|item|item.manifest.id!=id && !previous.contains(&item.manifest.id));
        if self.catalog.provider.as_ref().is_some_and(|provider|previous.contains(provider)) {self.catalog.select_provider(id.clone());}
        self.installed.push(installed);
        self.installed.sort_by_key(|item|item.manifest.name.to_lowercase());
        for old in previous {self.forget_status(&old);}
        for index in 0..self.jobs.len() {
            if self.jobs[index].status==crate::jobs::Status::Choosing {self.jobs[index].choices=self.download_choices(&self.jobs[index].links);}
        }
        self.forget_status(&id);
        self.pending_checks.insert(id);
    }

    fn forget_extension(&mut self, id: &str) {
        self.installed.retain(|i| i.manifest.id != id);
        self.forget_status(id);
        self.catalog.clear_for_removed(id);
        if self.extension_settings.as_deref() == Some(id) {
            self.extension_settings = None;
        }
        if let Some(kind) = self.extension_filter
            && !self.installed.iter().any(|i| i.manifest.kind == kind)
        {
            self.extension_filter = None;
        }
    }

    fn forget_status(&mut self, id: &str) {
        self.checking.remove(id);
        self.status_commands.remove(id);
        self.extension_status.remove(id);
        self.offline_order.remove(id);
        self.pending_checks.remove(id);
        self.status_queue.retain(|queued| queued != id);
        if self.extension_status_details.as_deref() == Some(id) {
            self.extension_status_details = None;
        }
    }

    pub fn show_settings(&mut self) {
        let entering = self.page != Page::Settings;
        self.page = Page::Settings;
        self.dismiss_page_overlays();
        if entering {
            let ids: Vec<_> = self.installed.iter()
                .filter(|i| i.manifest.kind == extensions::Kind::Downloader && !i.manifest.status.is_empty())
                .map(|i| i.manifest.id.clone())
                .collect();
            for id in ids {
                self.check_status(&id);
            }
        }
    }

    /// Refreshes the online status of every installed extension.
    pub fn check_all(&mut self) {
        if self.importing > 0 {
            return;
        }
        let ids: Vec<_> = self.installed.iter().map(|i| i.manifest.id.clone()).collect();
        for id in ids {
            self.check_status(&id);
        }
    }

    /// Refreshes the online status of one installed extension.
    pub fn check_extension(&mut self, id: &str) {
        if self.importing > 0 {
            return;
        }
        self.check_status(id);
    }

    fn check_status(&mut self, id: &str) {
        if self.link.is_none()
            || self.settings.disabled.contains(id)
            || self.checking.contains_key(id)
            || self.removing.contains(id)
            || self.status_queue.iter().any(|queued| queued == id)
        {
            return;
        }
        if !self.installed.iter().any(|i| i.manifest.id == id && !i.manifest.requires_update()) {
            return;
        }
        if self.extension_status_details.as_deref() == Some(id) {
            self.extension_status_details = None;
        }
        self.status_queue.push_back(id.to_owned());
        self.pump_status_checks();
    }

    pub fn pump_status_checks(&mut self) {
        const MAX_CONCURRENT_CHECKS: usize = 4;
        if self.link.is_none() || self.importing > 0 {
            return;
        }
        let mut browser_busy = self.jobs.iter().any(|j| j.is_running() && j.extension.manifest.browser)
            || self.installed.iter().any(|i| {
                i.manifest.browser && !i.manifest.status.is_empty() && self.checking.contains_key(&i.manifest.id)
            });
        let mut scanned = 0;
        let total = self.status_queue.len();
        while self.checking.len() < MAX_CONCURRENT_CHECKS && scanned < total {
            let Some(id) = self.status_queue.pop_front() else { break };
            scanned += 1;
            if self.checking.contains_key(&id) || self.removing.contains(&id) || self.settings.disabled.contains(&id) {
                continue;
            }
            let Some(installed) = self.installed.iter().find(|i| i.manifest.id == id && !i.manifest.requires_update()).cloned() else {
                continue;
            };
            let needs_browser = installed.manifest.browser && !installed.manifest.status.is_empty();
            if needs_browser && browser_busy {
                self.status_queue.push_back(id);
                continue;
            }
            if needs_browser {
                browser_busy = true;
            }
            self.status_serial += 1;
            let check = self.status_serial;
            self.checking.insert(id.clone(), check);
            let paths = self.paths.clone();
            let helpers = self.settings.helpers.clone();
            let handle = JobHandle::detached();
            let (running, ended) = channel();
            if !installed.manifest.status.is_empty() {
                self.status_commands.insert(id.clone(), StatusCommand { handle: handle.clone(), ended: Arc::new(Mutex::new(ended)), stopped: Arc::default() });
            }
            self.background(move || {
                let status = store::check_status(&paths, &helpers, &installed, &handle);
                drop(running);
                Msg::ExtensionStatus { id, check, status }
            });
        }
    }

    /// Ends the check of an extension about to be removed. A status command that ran is
    /// returned, as its files cannot go before it has ended.
    fn stop_check(&mut self, id: &str) -> Option<StatusCommand> {
        self.status_queue.retain(|queued| queued != id);
        self.checking.remove(id);
        let command = self.status_commands.remove(id)?;
        command.handle.cancel();
        Some(command)
    }

    /// Checks an extension again whose removal failed after it ended the check.
    fn recheck_kept(&mut self, id: &str) {
        if !self.extension_status.contains_key(id) {
            self.check_status(id);
        }
    }

    pub fn is_checking(&self, id: &str) -> bool {
        self.checking.contains_key(id) || self.status_queue.iter().any(|queued| queued == id)
    }

    pub fn any_checking(&self) -> bool {
        !self.checking.is_empty() || !self.status_queue.is_empty()
    }

    pub fn extension_sorts_as_offline(&self, id: &str) -> bool {
        self.offline_order.contains(id) || match self.extension_status.get(id) {
            Some(ExtensionStatus::Offline(_)) => true,
            Some(ExtensionStatus::Services(services)) => services.is_empty(),
            _ => false,
        }
    }

    /// The services to show for an extension: what works now when it checked, else what it declares.
    pub fn services_of<'a>(&'a self, id: &str, declared: &'a [String]) -> &'a [String] {
        match self.extension_status.get(id) {
            Some(ExtensionStatus::Services(services)) => services,
            _ => declared,
        }
    }

    pub const IMAGE_CACHE_LIMIT: usize = 192;

    pub fn load_image(&mut self, path: String, bytes: Vec<u8>) {
        let Some(cache) = &self.image_cache else { return };
        if self.images.contains_key(&path) {
            return;
        }
        self.images.insert(path.clone(), cache.load(bytes));
        self.image_order.push_back(path);
        self.evict_images();
    }

    fn evict_images(&mut self) {
        let mut attempts = self.image_order.len();
        while self.images.len() > Self::IMAGE_CACHE_LIMIT && attempts > 0 {
            attempts -= 1;
            let Some(oldest) = self.image_order.pop_front() else { break };
            if self.jobs.iter().any(|job| job.cover.as_deref() == Some(oldest.as_str())) {
                self.image_order.push_back(oldest);
                continue;
            }
            self.images.remove(&oldest);
        }
    }

    pub fn image(&self, path: Option<&str>) -> Option<&Image> {
        self.images.get(path?)
    }

    pub(crate) fn load_history_covers(&mut self) {
        const INITIAL_COVERS: usize = 64;
        let Some(link) = &self.link else { return };
        let mut seen = BTreeSet::new();
        let covers: Vec<String> = self
            .history
            .iter()
            .filter_map(|e| e.cover.as_ref())
            .filter(|path| !self.images.contains_key(*path) && seen.insert((*path).clone()))
            .take(INITIAL_COVERS)
            .cloned()
            .collect();
        if covers.is_empty() {
            return;
        }
        for path in &covers {
            self.cover_loading.insert(path.clone());
        }
        let send = link.sender();
        let paths = self.paths.clone();
        thread::spawn(move || {
            for path in covers {
                let bytes = library::read_cover(&paths, &path);
                send(Msg::Image(path, bytes));
            }
        });
    }

    pub fn request_history_cover(&mut self, path: &str) {
        if self.link.is_none() || self.images.contains_key(path) || !self.cover_loading.insert(path.to_owned()) {
            return;
        }
        let paths = self.paths.clone();
        let path = path.to_owned();
        self.background(move || {
            let bytes = library::read_cover(&paths, &path);
            Msg::Image(path, bytes)
        });
    }
}

#[cfg(test)]
mod tests;
