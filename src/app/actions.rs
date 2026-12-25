//! Routing, settings persistence, extension management, and library actions.

use super::{App, ConfirmAction, LibrarySort, LibraryStatusFilter, Msg, Page, QueueFilter, RESOLVER_KEY, SaveState, StatusCommand, UndoAction};
use crate::{
    extensions::{self, Kind},
    helpers::Helper,
    library::{self, Entry},
    runner,
    services::{self, Service},
    store::{self, ExtensionStatus, Installed, Theme, ThemePreset},
};
use crate::compat::{FileDialogOptions, TextEdit, Tx};
use std::path::PathBuf;

/// The button a helper's settings row shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelperAction {
    Install,
    Update,
}

impl App {
    pub fn dismiss_page_overlays(&mut self) {
        self.queue_menu_open = false;
        self.library_menu = None;
        self.settings_picker_open = None;
        self.confirm_action = None;
        self.browse.upgrade = None;
        self.restore_extensions = None;
        self.flac_checker.detail = None;
    }

    // ------------------------------------------------------------ routing

    /// Host of the first link being typed.
    pub fn host(&self) -> Option<String> {
        self.url.text.split_whitespace().find_map(extensions::url_host)
    }

    pub fn service(&self) -> Option<&'static Service> {
        self.detect_service(&self.host()?)
    }

    pub fn detect_service(&self, host: &str) -> Option<&'static Service> {
        services::detect(host).or_else(|| {
            self.enabled_extensions().filter(|item| item.manifest.kind == Kind::Downloader)
                .filter_map(|item| services::by_name(&item.manifest.name)
                    .filter(|service| service.primary_host().is_none())
                    .map(|service| (service, &item.manifest.hosts)))
                .find_map(|(service, hosts)| extensions::host_matches(hosts, host).then_some(service))
        })
    }

    pub(crate) fn source_downloader(&self, service: &Service) -> Option<&Installed> {
        if service.primary_host().is_some() {
            return None;
        }
        self.enabled_extensions().find(|item| item.manifest.kind == Kind::Downloader
            && item.manifest.name.eq_ignore_ascii_case(service.name))
    }

    pub(crate) fn host_for_service(&self, service: &Service) -> Option<&str> {
        service.primary_host().or_else(|| self.source_downloader(service)
            .and_then(|item| item.manifest.hosts.first()).map(String::as_str))
    }

    pub fn batch_has_downloader(&self, service: &Service) -> bool {
        self.host_for_service(service).is_some_and(|host| {
            self.installed_downloaders_for(host).iter().any(|item| !self.removing.contains(&item.manifest.id))
        })
    }

    pub fn batch_service(&self) -> Option<&'static Service> {
        let (draft, service) = self.batch_destination.as_ref()?;
        (draft == &self.url.text && self.batch_has_downloader(service)).then_some(*service)
    }

    pub fn set_batch_service(&mut self, service: Option<&'static Service>) {
        self.batch_manual = service.is_none().then(||self.url.text.clone());
        self.batch_destination = service.map(|service| (self.url.text.clone(), service));
    }

    pub fn batch_is_manual(&self) -> bool { self.batch_manual.as_deref()==Some(self.url.text.as_str()) }

    pub fn use_saved_batch_policy(&mut self) { self.batch_destination=None; self.batch_manual=None; }

    /// Installed downloaders that accept links on `host`, best first, regardless of status.
    pub fn installed_downloaders_for(&self, host: &str) -> Vec<&Installed> {
        if services::is_excluded_host(host) {
            return Vec::new();
        }
        let mut found: Vec<&Installed> = self.enabled_extensions()
            .filter(|i| i.manifest.kind == Kind::Downloader && !i.manifest.requires_update() && extensions::host_matches(&i.manifest.hosts, host))
            .collect();
        found.sort_by_key(|i| (extensions::rank(&i.manifest), i.manifest.name.to_lowercase()));
        found
    }

    /// Installed downloaders that accept links on `host`, best first. A downloader whose status
    /// check says the link's service is down right now is left out, and globally offline downloaders
    /// sort behind healthy or unchecked ones.
    pub fn candidates_for(&self, host: &str) -> Vec<&Installed> {
        let service = self.detect_service(host);
        let mut found: Vec<&Installed> = self
            .installed_downloaders_for(host)
            .into_iter()
            .filter(|i| !self.removing.contains(&i.manifest.id))
            .filter(|i| match (self.extension_status.get(&i.manifest.id), service) {
                (Some(ExtensionStatus::Services(live)), Some(service)) => {
                    live.iter().any(|s| s.eq_ignore_ascii_case(service.name))
                }
                _ => true,
            })
            .collect();
        found.sort_by_key(|i| {
            let offline = matches!(self.extension_status.get(&i.manifest.id), Some(ExtensionStatus::Offline(_)));
            (offline, extensions::rank(&i.manifest), i.manifest.name.to_lowercase())
        });
        found
    }

    /// Installed resolvers that take links on `host`, best first.
    pub fn resolvers_for(&self, host: &str) -> Vec<&Installed> {
        if services::is_excluded_host(host) {
            return Vec::new();
        }
        let mut found: Vec<&Installed> = self.enabled_extensions()
            .filter(|i| i.manifest.kind == Kind::Resolver && !i.manifest.requires_update() && !self.removing.contains(&i.manifest.id)
                && extensions::host_matches(&i.manifest.hosts, host))
            .collect();
        found.sort_by_key(|i| (extensions::rank(&i.manifest), i.manifest.name.to_lowercase()));
        found
    }

    /// The resolver that takes links on `host` when no downloader does: the preferred one
    /// (stored under [`RESOLVER_KEY`]) or the best.
    pub fn resolver_for(&self, host: &str) -> Option<&Installed> {
        if !self.candidates_for(host).is_empty() {
            return None;
        }
        let found = self.resolvers_for(host);
        let preferred = self.settings.preferred.get(RESOLVER_KEY);
        found.iter().find(|i| Some(&i.manifest.id) == preferred).or(found.first()).copied()
    }

    pub fn resolver(&self) -> Option<&Installed> {
        self.resolver_for(&self.host()?)
    }

    pub fn resolvers(&self) -> Vec<&Installed> {
        self.host().map(|h| self.resolvers_for(&h)).unwrap_or_default()
    }

    pub fn candidates(&self) -> Vec<&Installed> {
        self.host().map(|h| self.candidates_for(&h)).unwrap_or_default()
    }

    /// Key under which the preferred extension for a host is stored.
    pub fn service_key(&self, host: &str) -> String {
        self.detect_service(host).map_or_else(|| host.to_owned(), |service| {
            self.source_downloader(service).map_or_else(|| service.key.to_owned(), |item| item.manifest.id.clone())
        })
    }

    pub fn selected_for(&self, host: &str) -> Option<&Installed> {
        let candidates = self.candidates_for(host);
        let preferred = self.settings.preferred.get(&self.service_key(host));
        candidates.iter().find(|i| Some(&i.manifest.id) == preferred).or(candidates.first()).copied()
    }

    pub fn route_needs_update(&self, host: &str) -> bool {
        self.enabled_extensions().any(|item| {
            matches!(item.manifest.kind, Kind::Downloader | Kind::Resolver)
                && item.manifest.requires_update()
                && extensions::host_matches(&item.manifest.hosts, host)
        })
    }

    pub fn selected(&self) -> Option<&Installed> {
        self.selected_for(&self.host()?)
    }

    pub fn pick_index(&self, extension: &str, option: &extensions::ExtOption) -> usize {
        self.settings
            .options
            .get(&format!("{extension}/{}", option.key))
            .and_then(|value| option.choices.iter().position(|c| &c.value == value))
            .unwrap_or_else(|| option.default_index())
    }

    pub fn set_pick(&mut self, extension: &str, option: &str, index: usize) {
        let value = self
            .installed
            .iter()
            .find(|i| i.manifest.id == extension)
            .and_then(|i| i.manifest.options.iter().find(|o| o.key == option))
            .and_then(|o| o.choices.get(index))
            .map(|c| c.value.clone());
        if let Some(value) = value {
            self.settings.options.insert(format!("{extension}/{option}"), value);
            self.save_settings();
        }
    }

    pub fn set_preferred(&mut self, service_key: &str, extension: Option<String>) {
        match extension {
            Some(id) => self.settings.preferred.insert(service_key.to_owned(), id),
            None => self.settings.preferred.remove(service_key),
        };
        self.save_settings();
    }

    // ------------------------------------------------------------ settings

    pub fn reset_download_settings(&mut self) {
        let defaults = store::Settings::default();
        self.settings.output = defaults.output;
        self.refresh_free_space();
        self.settings.layout = defaults.layout;
        self.template_draft = TextEdit::default();
        self.settings.auto_tag = defaults.auto_tag;
        self.settings.lyrics = defaults.lyrics;
        self.settings.finishing = defaults.finishing;
        self.save_settings();
    }

    pub fn reset_appearance_settings(&mut self) {
        self.settings.theme = Theme::default();
        self.settings.theme_preset = ThemePreset::default();
        self.save_settings();
    }

    pub fn reset_preferred_extensions(&mut self) {
        self.settings.preferred.clear();
        self.save_settings();
    }

    pub fn set_output(&mut self, output: PathBuf) {
        self.settings.output = output;
        self.refresh_free_space();
        self.save_settings();
    }

    pub fn set_output_layout(&mut self, mut layout: crate::output::Layout) {
        if layout.filename == crate::output::Filename::Custom {
            if layout.template.is_empty() { layout.template = crate::output::template::DEFAULT.into(); }
            // Another option of the layout leaves an unsaved draft alone.
            if (layout.filename, &layout.template) != (self.settings.layout.filename, &self.settings.layout.template) {
                self.template_draft = TextEdit::new(&layout.template);
            }
        }
        self.settings.layout = layout;
        self.save_settings();
    }

    pub fn apply_template(&mut self) {
        if let Err(message) = crate::output::template::preview(&self.template_draft.text) {
            self.warn(message);
            return;
        }
        self.settings.layout.template.clone_from(&self.template_draft.text);
        self.save_settings();
    }

    pub fn set_finishing(&mut self, finishing: crate::finishing::Preferences) {
        self.settings.finishing = finishing;
        self.save_settings();
    }

    pub fn toggle_auto_tag(&mut self) {
        self.settings.auto_tag = !self.settings.auto_tag;
        self.save_settings();
    }

    pub fn set_max_concurrent_jobs(&mut self, count: usize) {
        let clamped = count.clamp(1, 4);
        if self.settings.max_concurrent_jobs != clamped {
            self.settings.max_concurrent_jobs = clamped;
            self.save_settings();
            self.pump();
        }
    }

    pub fn set_resume_queue_on_start(&mut self, enabled: bool) {
        self.settings.resume_queue_on_start = enabled;
        self.save_settings();
    }

    pub fn set_resolver_failover(&mut self, enabled: bool) {
        self.settings.resolver_failover = enabled;
        self.save_settings();
    }

    pub fn set_retry_limit(&mut self, limit: usize) {
        self.settings.retry_limit = limit.clamp(1, 5) as u8;
        self.save_settings();
    }

    pub fn reset_queue_settings(&mut self) {
        let defaults = store::Settings::default();
        self.settings.max_concurrent_jobs = defaults.max_concurrent_jobs;
        self.settings.resume_queue_on_start = defaults.resume_queue_on_start;
        self.settings.resolver_failover = defaults.resolver_failover;
        self.settings.downloader_failover = defaults.downloader_failover;
        self.settings.retry_limit = defaults.retry_limit;
        self.settings.job_timeout_seconds = defaults.job_timeout_seconds;
        self.settings.destination_services.clear();
        self.settings.force_destination = false;
        self.save_settings();
    }

    pub fn recheck_app_update(&mut self) {
        if self.checking_app_update || self.link.is_none() {
            return;
        }
        self.checking_app_update = true;
        self.background(|| Msg::ManualUpdateChecked(crate::updates::check_result()));
    }

    pub fn clear_cover_cache(&mut self) {
        let keep: Vec<String> = self
            .jobs
            .iter()
            .filter_map(|j| j.cover.clone())
            .chain(self.history.iter().filter_map(|e| e.cover.clone()))
            .collect();
        self.images.retain(|path, _| keep.contains(path));
        self.image_order.retain(|path| self.images.contains_key(path));
        let paths = self.paths.clone();
        self.background_opt(move || {
            library::prune_unused_covers(&paths, &keep);
            None
        });
        self.success("Cleaned unused cached cover artwork.");
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.settings.theme = theme;
        self.save_settings();
    }

    pub fn set_theme_preset(&mut self, preset: ThemePreset) {
        if self.settings.theme_preset != preset {
            self.settings.theme_preset = preset;
            self.save_settings();
        }
    }

    pub(crate) fn save_settings(&mut self) {
        if self.link.is_none() {
            return;
        }
        if !self.settings_save.request() {
            return;
        }
        let (paths, settings) = (self.paths.clone(), self.settings.clone());
        self.background(move || Msg::SettingsSaved(store::save_settings(&paths, &settings)));
    }

    pub fn refresh_tools(&self) {
        let paths = self.paths.clone();
        let helpers = self.settings.helpers.clone();
        self.background(move || {
            let tools = store::tools(&paths, &helpers);
            Msg::Tools(helpers, tools)
        });
    }

    pub fn choose_ffmpeg(&mut self, path: PathBuf) {
        match store::select_ffmpeg_dir(&path) {
            Ok(path) => {
                self.settings.helpers.ffmpeg_dir = Some(path);
                self.helpers_changed();
            }
            Err(error) => self.error(error),
        }
    }

    pub fn choose_browser(&mut self, path: PathBuf) {
        match store::select_browser_executable(&path) {
            Ok(path) => {
                self.settings.helpers.browser_executable = Some(path);
                self.helpers_changed();
            }
            Err(error) => self.error(error),
        }
    }

    pub fn reset_helpers(&mut self) {
        self.settings.helpers = store::HelperPaths::default();
        self.helpers_changed();
    }

    fn helpers_changed(&mut self) {
        self.tools = None;
        self.save_settings();
        self.refresh_tools();
    }

    /// Looks up the newest CloakBrowser and FFmpeg builds.
    pub fn check_helpers(&self, manual: bool) {
        self.background(move || Msg::HelpersChecked(manual, crate::helpers::check()));
    }

    /// What the helper's row offers: installing the newest build, or updating to it.
    /// Nothing for a chosen folder or executable, or FFmpeg found on PATH.
    pub fn helper_action(&self, helper: Helper) -> Option<(HelperAction, &crate::helpers::Build)> {
        let build = self.helper_latest.as_ref()?.get(helper)?;
        let tools = self.tools.as_ref()?;
        let installed = match helper {
            Helper::Browser if self.settings.helpers.browser_executable.is_some() => return None,
            Helper::Browser => tools.browser.as_deref(),
            Helper::Ffmpeg if self.settings.helpers.ffmpeg_dir.is_some() => return None,
            Helper::Ffmpeg if tools.ffmpeg.is_some() && tools.ffmpeg_managed.is_none() => return None,
            Helper::Ffmpeg => tools.ffmpeg_managed.as_deref(),
        };
        match installed {
            None => Some((HelperAction::Install, build)),
            Some(version) if crate::helpers::is_newer(&build.version, version) => Some((HelperAction::Update, build)),
            Some(_) => None,
        }
    }

    pub fn install_helper(&mut self, helper: Helper) {
        if self.helper_installs.contains_key(&helper) {
            return;
        }
        let Some((_, build)) = self.helper_action(helper) else { return };
        let build = build.clone();
        self.helper_installs.insert(helper, 0.0);
        let Some(link) = &self.link else { return };
        let (send, paths) = (link.sender(), self.paths.clone());
        std::thread::spawn(move || {
            let mut shown = u64::MAX;
            let result = crate::helpers::install(&paths, helper, &build, |done, total| {
                let percent = done.min(total) * 100 / total.max(1);
                if percent != shown {
                    shown = percent;
                    send(Msg::HelperProgress(helper, percent as f32 / 100.0));
                }
            });
            send(Msg::HelperInstalled(helper, result));
        });
    }

    pub(crate) fn helper_installed(&mut self, helper: Helper, result: Result<String, String>) {
        self.helper_installs.remove(&helper);
        match result {
            // Extensions use the newest install from now on; older ones go at the next start.
            Ok(version) => self.success(format!("{} {version} is installed.", helper.name())),
            Err(error) => self.error(error),
        }
        self.refresh_tools();
    }

    pub fn refresh_tools_if_missing(&self) {
        let missing = self
            .tools
            .as_ref()
            .is_none_or(|t| t.ffmpeg.is_none() || t.browser.is_none());
        if missing {
            self.refresh_tools();
        }
    }

    // ------------------------------------------------------------ extensions

    pub fn remove(&mut self, id: &str) {
        if self.link.is_none() || self.importing > 0 {
            return;
        }
        if self.needed_extension(id) {
            self.warn("Finish or cancel this extension's jobs before removing it.");
            return;
        }
        if !self.removing.insert(id.to_owned()) {
            return;
        }
        let command = self.stop_check(id);
        let (paths, id) = (self.paths.clone(), id.to_owned());
        self.background(move || {
            let result = remove_stopped(&paths, &id, command);
            Msg::Removed(id, result)
        });
    }

    pub fn remove_all_extensions_blocker(&self) -> Option<&'static str> {
        if self.importing > 0 {
            Some("Wait for the current installation to finish.")
        } else if !self.removing.is_empty() {
            Some("Wait for the current removal to finish.")
        } else if self.downloads_need_extensions() {
            Some("Finish or cancel the active downloads first.")
        } else if self.installed.iter().any(|i| self.needed_extension(&i.manifest.id)) {
            Some("Wait for the Library and the Catalog to finish.")
        } else {
            None
        }
    }

    fn downloads_need_extensions(&self) -> bool {
        self.downloads().any(|job| job.needs_extension() && self.installed.iter().any(|i| i.manifest.id == job.extension.manifest.id))
    }

    /// Asks before removing every extension, or points to the downloads that need them.
    pub fn ask_remove_all_extensions(&mut self) {
        if self.removing.is_empty() {
            let blocked = self.downloads_need_extensions();
            self.confirm_action = Some(if blocked { ConfirmAction::ExtensionsInUse } else { ConfirmAction::RemoveAllExtensions });
        }
    }

    pub fn show_downloads_in_use(&mut self) {
        self.confirm_action = None;
        self.queue_filter = QueueFilter::All;
        self.page = Page::Downloads;
    }

    pub fn remove_all_extensions(&mut self) {
        if self.link.is_none() || self.installed.is_empty() {
            return;
        }
        if self.downloads_need_extensions() {
            self.confirm_action = Some(ConfirmAction::ExtensionsInUse);
            return;
        }
        if let Some(reason) = self.remove_all_extensions_blocker() {
            self.warn(reason);
            return;
        }
        self.confirm_action = None;
        let ids: Vec<_> = self.installed.iter().map(|i| i.manifest.id.clone()).collect();
        self.removing.extend(ids.iter().cloned());
        // Every check stops before the first wait, so none starts in the place of another.
        let stopped: Vec<_> = ids.into_iter().map(|id| {
            let command = self.stop_check(&id);
            (id, command)
        }).collect();
        let paths = self.paths.clone();
        self.background(move || Msg::ExtensionsRemoved(stopped.into_iter().map(|(id, command)| {
            let result = remove_stopped(&paths, &id, command);
            (id, result)
        }).collect()));
    }

    pub fn browse_packages(&mut self, tx: &mut Tx) {
        if self.browsing_packages {
            return;
        }
        self.browsing_packages = true;
        let options = FileDialogOptions { title: "Select Extension Packages".into(), ..Default::default() }
            .filter("Extension Packages (*.fext)", &[store::PACKAGE]);
        tx.open_files(options, |s: &mut App, files| s.apply(Msg::PackagesPicked(files)));
    }

    /// Queues local extension packages.
    pub fn install_files(&mut self, files: &[PathBuf]) {
        self.drop_over = false;
        let was_idle = self.importing == 0;
        for file in files {
            let accepted = file.extension().is_some_and(|e| store::PACKAGE_EXTENSIONS.iter().any(|ext| e.eq_ignore_ascii_case(ext)));
            if !accepted {
                self.reject_files(std::slice::from_ref(file));
                continue;
            }
            self.importing += 1;
            self.info = None;
            self.pending_imports.push_back(file.clone());
        }
        if self.loaded && was_idle {
            self.start_import();
        }
    }

    /// Installs one package at a time so two drops cannot race to replace the same folder.
    pub(super) fn start_import(&mut self) {
        let Some(file) = self.pending_imports.pop_front() else { return };
        let mut in_use = self.removing.clone();
        in_use.extend(self.catalog.active_extension().map(str::to_owned));
        in_use.extend(self.jobs.iter().filter(|j| j.is_running()).map(|j| j.extension.manifest.id.clone()));
        // No check starts while packages install, so these are all that can hold files.
        let checks = self.status_commands.clone();
        let paths = self.paths.clone();
        self.background(move || {
            let can_replace = |id: &str| !in_use.contains(id) && checks.get(id).is_none_or(StatusCommand::stop);
            let result = store::install_file(&paths, &file, can_replace).map(Box::new);
            Msg::Imported(file, result)
        });
    }

    pub fn wait_for_import(&mut self) -> bool {
        if self.queue_error.is_some() {
            self.warn("Recover the saved queue before starting new work.");
            return true;
        }
        if self.importing == 0 {
            return false;
        }
        self.warn("Wait for the extension packages to finish installing.");
        true
    }

    pub fn reject_files(&mut self, files: &[PathBuf]) {
        self.drop_over = false;
        let names: Vec<String> = files.iter().filter_map(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
        self.warn(format!("{} is not an extension. Drop a .{} file to install one.", names.join(", "), store::PACKAGE));
    }

    /// Whether work still needs the files of an extension.
    pub fn needed_extension(&self, id: &str) -> bool {
        self.catalog.running_extension(id)
            || self.jobs.iter().any(|j| j.extension.manifest.id == id && j.needs_extension())
    }

    pub fn running_extension(&self, id: &str) -> bool {
        self.catalog.running_extension(id)
            || self.jobs.iter().any(|j| j.extension.manifest.id == id && !j.is_finished())
    }

    // ------------------------------------------------------------ library

    pub fn entry_selection_key(entry: &Entry) -> (u64, String) {
        (entry.date, entry.main_file().unwrap_or(&entry.url).to_owned())
    }

    pub fn entry_is_missing(&self, entry: &Entry) -> bool {
        entry
            .main_file()
            .and_then(|file| self.library_files.get(file))
            .is_some_and(|info| !info.exists)
    }

    pub fn entry_has_lyrics(&self, entry: &Entry) -> bool {
        entry
            .main_file()
            .and_then(|file| self.library_files.get(file))
            .is_some_and(|info| {
                info.embedded_lyrics
                    || info.sidecars.iter().any(|(label, _)| matches!(label.as_str(), "LRC" | "TTML" | "SRT" | "TXT"))
            })
    }

    pub fn toggle_library_select_mode(&mut self) {
        self.library_select_mode = !self.library_select_mode;
        if !self.library_select_mode {
            self.library_selected.clear();
            self.library_batch_lookup_open = false;
        }
    }

    pub fn toggle_library_entry_selected(&mut self, index: usize) {
        let Some(entry) = self.history.get(index) else { return };
        let key = Self::entry_selection_key(entry);
        if !self.library_selected.remove(&key) {
            self.library_selected.insert(key);
        }
        if self.library_selected.is_empty() {
            self.library_batch_lookup_open = false;
        }
    }

    pub fn select_visible_library(&mut self) {
        let keys: Vec<_> = self
            .filtered_history()
            .into_iter()
            .map(|(_, entry)| Self::entry_selection_key(entry))
            .collect();
        self.library_selected.extend(keys);
    }

    pub fn clear_library_selection(&mut self) {
        self.library_selected.clear();
        self.library_batch_lookup_open = false;
    }

    pub fn remove_selected_entries(&mut self) {
        if self.library_selected.is_empty() {
            return;
        }
        let selected = std::mem::take(&mut self.library_selected);
        let mut kept = Vec::with_capacity(self.history.len());
        let mut removed = Vec::new();
        for entry in self.history.drain(..) {
            if selected.contains(&Self::entry_selection_key(&entry)) {
                removed.push(entry);
            } else {
                kept.push(entry);
            }
        }
        self.history = kept;
        self.library_batch_lookup_open = false;
        if self.history.is_empty() {
            self.library_select_mode = false;
        }
        if !removed.is_empty() {
            let count = removed.len();
            self.lookup_picker = None;
            self.track_inspector = None;
            self.save_history();
            self.refresh_library_files();
            self.success_undo(
                format!("Removed {count} selected item{}", if count == 1 { "" } else { "s" }),
                UndoAction::History(removed),
            );
        }
    }

    pub fn export_library(&mut self, tx: &mut Tx) {
        if self.history.is_empty() {
            return;
        }
        let options = FileDialogOptions {
            title: "Export Library".into(),
            directory: Some(self.settings.output.clone()),
            file_name: Some("flacora-library.csv".into()),
            ..Default::default()
        }
        .filter("CSV Spreadsheet (*.csv)", &["csv"])
        .filter("Playlist (*.m3u8)", &["m3u8"])
        .filter("JSON (*.json)", &["json"]);
        tx.save_file(options, |s: &mut App, result, _| match result {
            Ok(Some(path)) => s.write_library_export(path),
            Ok(None) => {}
            Err(error) => s.error(format!("Export dialog: {error}")),
        });
    }

    fn write_library_export(&mut self, path: PathBuf) {
        let entries: Vec<Entry> = if !self.library_selected.is_empty() {
            let mut selected = self.library_selected.clone();
            let mut result: Vec<_> = self.filtered_history().into_iter()
                .filter(|(_,entry)|selected.remove(&Self::entry_selection_key(entry)))
                .map(|(_,entry)|entry.clone())
                .collect();
            // Keep selected tracks that are hidden by a later filter.
            result.extend(self.history.iter().filter(|entry|selected.contains(&Self::entry_selection_key(entry))).cloned());
            result
        } else {
            self.filtered_history()
                .into_iter()
                .map(|(_, entry)| entry.clone())
                .collect()
        };
        if self.link.is_some() {
            self.background(move || {
                let res = library::export_entries(&path, &entries).map(|count| (path, count));
                Msg::LibraryExported(res)
            });
        } else {
            let res = library::export_entries(&path, &entries).map(|count| (path, count));
            self.apply(Msg::LibraryExported(res));
        }
    }

    pub fn remove_entry(&mut self, index: usize) {
        if index < self.history.len() {
            let removed = self.history.remove(index);
            let title = removed.title.clone();
            self.library_selected.remove(&Self::entry_selection_key(&removed));
            if self.library_selected.is_empty() {
                self.library_batch_lookup_open = false;
            }
            self.lookup_picker = None;
            self.track_inspector = None;
            self.save_history();
            self.refresh_library_files();
            self.success_undo(format!("Removed \"{title}\" from Library"), UndoAction::History(vec![removed]));
        }
    }

    pub fn clear_history(&mut self) {
        if self.history.is_empty() {
            return;
        }
        let saved = std::mem::take(&mut self.history);
        let count = saved.len();
        self.library_select_mode = false;
        self.library_selected.clear();
        self.library_batch_lookup_open = false;
        self.lookup_picker = None;
        self.track_inspector = None;
        self.cover_loading.clear();
        self.save_history();
        self.refresh_library_files();
        self.success_undo(
            format!("Cleared {count} library item{}", if count == 1 { "" } else { "s" }),
            UndoAction::History(saved),
        );
    }

    pub fn remove_missing_entries(&mut self) {
        let mut kept = Vec::with_capacity(self.history.len());
        let mut removed = Vec::new();
        for entry in self.history.drain(..) {
            let missing = entry
                .main_file()
                .and_then(|path| self.library_files.get(path))
                .is_some_and(|info| !info.exists);
            if missing {
                self.library_selected.remove(&Self::entry_selection_key(&entry));
                removed.push(entry);
            } else {
                kept.push(entry);
            }
        }
        self.history = kept;
        if self.library_selected.is_empty() {
            self.library_batch_lookup_open = false;
        }
        if !removed.is_empty() {
            let count = removed.len();
            self.lookup_picker = None;
            self.track_inspector = None;
            self.save_history();
            self.refresh_library_files();
            self.success_undo(
                format!("Removed {count} missing item{}", if count == 1 { "" } else { "s" }),
                UndoAction::History(removed),
            );
        }
    }

    pub fn toggle_track_inspector(&mut self, date: u64, file: String) {
        let target = (date, file.clone());
        if self.track_inspector.as_ref() == Some(&target) {
            self.track_inspector = None;
            return;
        }
        self.lookup_picker = None;
        self.track_inspector = Some(target);
        if !self.track_specs.contains_key(&file) {
            if self.link.is_some() {
                let path = PathBuf::from(&file);
                self.background(move || Msg::TrackSpecs(file, library::read_track_specs(&path)));
            } else {
                let specs = library::read_track_specs(std::path::Path::new(&file));
                self.track_specs.insert(file, specs);
            }
        }
    }

    pub(crate) fn refresh_track_specs(&mut self, file: String) {
        self.track_specs.remove(&file);
        if self.track_inspector.as_ref().is_some_and(|(_, path)| path == &file) {
            let path = PathBuf::from(&file);
            self.background(move || Msg::TrackSpecs(file, library::read_track_specs(&path)));
        }
    }

    pub fn embed_local_lyrics(&mut self, file: &str, sidecar: &str) {
        let Ok(path) = std::path::absolute(file) else {
            self.error("Could not resolve the track's file path.");
            return;
        };
        if self.jobs.iter().any(|j| j.is_running() && j.lookup_file.as_ref() == Some(&path))
            || !self.pending_writes.insert(path.clone())
        {
            self.warn("This track is being updated. Try again when it finishes.");
            return;
        }
        let file = file.to_owned();
        let lyrics = PathBuf::from(sidecar);
        self.background(move || Msg::LocalLyrics(file, crate::lyrics::embed(&path, &lyrics, None).map_err(|e| e.to_string())));
    }

    pub fn redownload_entry(&mut self, index: usize) {
        let Some(url) = self.history.get(index).map(|e| e.url.clone()).filter(|u| !u.trim().is_empty()) else {
            return;
        };
        self.url = crate::compat::TextEdit::new(&url);
        self.batch_destination = None;
        self.page = super::Page::Downloads;
        self.enqueue();
    }

    /// URLs of library entries whose main file is not known missing, for O(1) duplicate checks.
    pub fn library_url_set(&self) -> std::collections::HashSet<String> {
        self.history
            .iter()
            .filter(|entry| {
                entry
                        .main_file()
                        .and_then(|f| self.library_files.get(f))
                        .is_none_or(|info| info.exists)
            })
            .flat_map(|entry| [entry.url.as_str(),entry.source_url.as_str()])
            .filter(|url|!url.is_empty())
            .map(crate::destination::canonical)
            .collect()
    }

    pub fn save_history(&mut self) {
        if self.link.is_none() {
            return;
        }
        let Some(db) = self.library_db.clone() else { return };
        if !self.history_save.request() {
            return;
        }
        self.library_revision += 1;
        let (revision, history) = (self.library_revision, self.history.clone());
        self.background(move || Msg::HistorySaved(db.save(revision, &history)));
    }

    pub fn active_library_service(&self) -> Option<&str> {
        self.library_service.as_deref().filter(|service| {
            self.history.iter().any(|entry| entry.service.eq_ignore_ascii_case(service))
        })
    }

    pub fn active_library_status_filter(&self) -> LibraryStatusFilter {
        match self.library_status_filter {
            LibraryStatusFilter::All => LibraryStatusFilter::All,
            LibraryStatusFilter::Missing => {
                if self.history.iter().any(|e| self.entry_is_missing(e)) {
                    LibraryStatusFilter::Missing
                } else {
                    LibraryStatusFilter::All
                }
            }
            LibraryStatusFilter::HasLyrics => {
                if self.history.iter().any(|e| self.entry_has_lyrics(e)) {
                    LibraryStatusFilter::HasLyrics
                } else {
                    LibraryStatusFilter::All
                }
            }
        }
    }

    /// History entries matching the service filter, status filter, and search box, sorted by `library_sort`.
    pub fn filtered_history(&self) -> Vec<(usize, &Entry)> {
        use crate::library::browse::Group;
        let duplicates = self.browse.duplicates.then(||self.duplicates());
        let query = self.search.text.trim();
        let service_filter = self.active_library_service();
        let status_filter = self.active_library_status_filter();
        let ascii = query.is_ascii();
        let lower = (!query.is_empty() && !ascii).then(|| query.to_lowercase());
        let mut entries: Vec<(usize, &Entry)> = self
            .history
            .iter()
            .enumerate()
            .filter(|(index, e)| {
                if self.browse.bits.is_some_and(|bits| bits != e.audio.bits)
                    || self.browse.rate.is_some_and(|rate| rate != e.audio.sample_rate)
                    || (self.browse.favorites && !e.favorite)
                    || duplicates.as_ref().is_some_and(|set| !set.contains(index))
                {return false;}
                if let Some(svc) = service_filter
                    && !e.service.eq_ignore_ascii_case(svc)
                {
                    return false;
                }
                match status_filter {
                    LibraryStatusFilter::All => {}
                    LibraryStatusFilter::Missing if !self.entry_is_missing(e) => return false,
                    LibraryStatusFilter::HasLyrics if !self.entry_has_lyrics(e) => return false,
                    _ => {}
                }
                if query.is_empty() {
                    return true;
                }
                [&e.title, &e.artist, &e.album, &e.service, &e.extension, &e.quality, &e.audio.isrc, &e.audio.album_artist].iter().any(|field| {
                    if ascii {
                        contains_ignore_ascii_case(field, query)
                    } else {
                        field.to_lowercase().contains(lower.as_deref().unwrap_or(""))
                    }
                })
            })
            .collect();
        match self.library_sort {
            LibrarySort::Newest => {}
            LibrarySort::Title => entries.sort_by_cached_key(|(_, e)| (e.title.to_lowercase(), e.artist.to_lowercase())),
            LibrarySort::Artist => entries.sort_by_cached_key(|(_, e)| (e.artist.to_lowercase(), e.title.to_lowercase())),
        }
        match self.browse.group {
            Group::Tracks => {}
            Group::Albums => entries.sort_by_cached_key(|(_,e)| (e.album_key(),e.audio.disc,e.audio.track)),
            Group::Artists => entries.sort_by_cached_key(|(_,e)| e.artist.to_lowercase()),
        }
        entries
    }

    /// Looks up the free space on the download folder's drive. The folder itself may not exist yet.
    pub fn refresh_free_space(&self) {
        if self.link.is_none() {
            return;
        }
        let output = self.settings.output.clone();
        self.background(move || Msg::FreeSpace(output.ancestors().find(|path| path.exists()).and_then(|path| fs2::available_space(path).ok())));
    }

    pub fn refresh_library_files(&mut self) {
        self.refresh_free_space();
        self.library_scan_serial = self.library_scan_serial.wrapping_add(1);
        if self.history.is_empty() {
            self.library_files.clear();
            return;
        }
        if self.link.is_none() {
            return;
        }
        let serial = self.library_scan_serial;
        self.index_audio();
        let paths: Vec<String> = self.history.iter().filter_map(|e| e.main_file().map(str::to_owned)).collect();
        self.background(move || Msg::LibraryFiles(serial, library::inspect_files(&paths)));
    }

    pub fn open(&self, path: &str) {
        let path = PathBuf::from(path);
        self.background_opt(move || runner::open_path(&path).err().map(Msg::Error));
    }

    pub fn reveal(&self, path: &str) {
        let path = PathBuf::from(path);
        self.background_opt(move || runner::reveal(&path).err().map(Msg::Error));
    }

    pub fn open_output(&self) {
        let output = self.settings.output.clone();
        self.background_opt(move || {
            if let Err(error) = std::fs::create_dir_all(&output) {
                return Some(Msg::Error(format!("Could not prepare download folder: {error}")));
            }
            runner::open_path(&output).err().map(Msg::Error)
        });
    }
}

impl SaveState {
    pub(super) fn request(&mut self) -> bool {
        match self {
            SaveState::Idle => {
                *self = SaveState::Saving;
                true
            }
            SaveState::Saving | SaveState::Dirty => {
                *self = SaveState::Dirty;
                false
            }
        }
    }

    pub(super) fn finish(&mut self) -> bool {
        let needs_rerun = matches!(self, SaveState::Dirty);
        *self = SaveState::Idle;
        needs_rerun
    }
}

fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    let n = needle.as_bytes();
    if n.is_empty() {
        return true;
    }
    haystack.as_bytes().windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

/// Removes an extension once its status command, already told to stop, has ended.
fn remove_stopped(paths: &store::Paths, id: &str, command: Option<StatusCommand>) -> Result<(), String> {
    if command.is_some_and(|command| !command.wait()) {
        return Err(format!("Could not remove {id}: its status check did not stop."));
    }
    store::remove(paths, id)
}
