//! The download queue. Jobs run one at a time, in the order they were added,
//! so extensions never fight over the shared browser.

use crate::{
    app::{App, Msg},
    extensions::{self, Fill, Kind},
    library::{self, Entry},
    output::Layout,
    protocol::{self, Event},
    runner::{self, JobEvent, JobHandle},
    services::{self, Service},
    store::{Installed, Settings},
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

/// Log lines kept per job.
const LOG_LIMIT: usize = 400;

/// Tag and lyrics lookups that run at once beside the downloads, unless more downloads may.
pub const MAX_LOOKUPS: usize = 2;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Status {
    Queued,
    Running,
    /// A resolver found the track; waiting for the user to pick one of `Job::choices`.
    Choosing,
    Done,
    Failed(String),
    Cancelled,
    Interrupted,
    WaitingRetry,
}

/// A service a resolver found the track on, with the downloader that would take it.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub service: &'static Service,
    pub url: String,
    pub downloader: String,
    pub downloader_name: String,
}

/// Another way to get a track whose job failed.
#[derive(Clone, Debug, PartialEq)]
pub enum Alternative {
    /// Another downloader for the same service, or the track on another service.
    Download(Choice),
    /// A resolver (id and name) that can look for the track on other services.
    Find(String, String),
}

pub struct Job {
    pub id: u64,
    pub original_url: String,
    pub batch_id: u64,
    pub url: String,
    /// A downloaded FLAC passed to a lyrics or metadata extension.
    pub lookup_file: Option<PathBuf>,
    pub service: Option<&'static Service>,
    pub extension: Installed,
    /// Option choice per option of `extension`, fixed when the job was added.
    pub picks: Vec<usize>,
    pub option_values: BTreeMap<String, String>,
    pub options_need_review: bool,
    pub control: crate::workflow::Control,
    pub output: PathBuf,
    pub layout: Layout,
    pub auto_tag: bool,
    pub lyrics: crate::lyrics::Preferences,
    pub finishing: crate::finishing::Preferences,
    pub lyrics_outcome: Option<crate::lyrics::Outcome>,
    pub staging: Option<tempfile::TempDir>,
    pub status: Status,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub quality: Option<String>,
    pub stage: Option<String>,
    /// 0..=1 while the extension reports progress.
    pub progress: Option<f32>,
    pub cover: Option<String>,
    pub log: Vec<String>,
    pub saved: Vec<String>,
    /// Fallback paths scraped from plain `Saved ...` lines; used only when no structured `saved` event arrived.
    pub fallback_saved: Vec<String>,
    pub show_log: bool,
    pub handle: Option<JobHandle>,
    pub cancelling: bool,
    /// Unix seconds when it finished, matching its history entry.
    pub finished: Option<u64>,
    /// A resolver's result: the track on other services.
    pub links: Vec<(String, String)>,
    /// The services from `links` an installed downloader takes, best first.
    pub choices: Vec<Choice>,
    /// The destination explicitly chosen for this resolver's batch.
    pub batch_service: Option<&'static Service>,
    /// Set once a resolver handed the job to a downloader: the resolver's name and the
    /// service of the link that was pasted.
    pub resolved: Option<(String, Option<&'static Service>)>,
}

impl Drop for Job {
    fn drop(&mut self) {
        // Kill the running process tree before `staging` (TempDir) is dropped.
        if let Some(handle) = self.handle.take() {
            handle.cancel();
        }
    }
}

impl Job {
    pub(crate) fn queued(id: u64, url: String, service: Option<&'static Service>, extension: Installed, picks: Vec<usize>, settings: &Settings) -> Self {
        let option_values = option_values(&extension.manifest, &picks);
        let (quality, allow_lower_quality) = extension.manifest.requested_audio_quality(&picks, service.map(|service| service.name));
        Self {
            id,
            original_url: url.clone(),
            batch_id: id,
            url,
            service,
            extension,
            picks,
            option_values,
            options_need_review: false,
            control: crate::workflow::Control { destinations: settings.destination_services.clone(), quality, allow_lower_quality, ..crate::workflow::Control::default() },
            output: settings.output.clone(),
            layout: settings.layout.clone(),
            auto_tag: settings.auto_tag,
            lyrics: settings.lyrics.clone(),
            finishing: settings.finishing.clone(),
            lyrics_outcome: None,
            staging: None,
            lookup_file: None,
            status: Status::Queued,
            title: None,
            artist: None,
            album: None,
            quality: None,
            stage: None,
            progress: None,
            cover: None,
            log: Vec::new(),
            saved: Vec::new(),
            fallback_saved: Vec::new(),
            show_log: false,
            handle: None,
            cancelling: false,
            finished: None,
            links: Vec::new(),
            choices: Vec::new(),
            batch_service: None,
            resolved: None,
        }
    }

    pub fn is_running(&self) -> bool {
        self.status == Status::Running
    }

    /// Whether it fetches tags or lyrics for a Library track instead of downloading one.
    pub fn is_lookup(&self) -> bool {
        self.lookup_file.is_some()
    }

    pub fn is_finished(&self) -> bool {
        matches!(self.status, Status::Done | Status::Failed(_) | Status::Cancelled | Status::Interrupted)
    }

    /// Whether its extension still has work to do. A resolver whose links wait for a choice has
    /// done its part.
    pub fn needs_extension(&self) -> bool {
        !self.is_finished() && self.status != Status::Choosing
    }

    /// The main saved audio file.
    pub fn main_file(&self) -> Option<&str> {
        self.saved.iter().find(|f| library::is_audio_file(f)).or(self.saved.first()).map(String::as_str)
    }
}

pub(crate) fn option_values(manifest: &extensions::Manifest, picks: &[usize]) -> BTreeMap<String, String> {
    manifest.options.iter().enumerate().filter_map(|(index, option)| {
        let choice = option.choices.get(picks.get(index).copied().unwrap_or_else(|| option.default_index()))?;
        Some((option.key.clone(), choice.value.clone()))
    }).collect()
}

pub(crate) fn align_options(manifest: &extensions::Manifest, values: &BTreeMap<String, String>) -> Result<Vec<usize>, String> {
    for (key, value) in values {
        if !manifest.options.iter().any(|option| option.key == *key && option.choices.iter().any(|choice| choice.value == *value)) {
            return Err("The extension's options changed. Review its settings before retrying.".into());
        }
    }
    Ok(manifest.options.iter().map(|option| values.get(&option.key)
        .and_then(|value| option.choices.iter().position(|choice| choice.value == *value))
        .unwrap_or_else(|| option.default_index())).collect())
}

/// Validates saved file paths reported by an extension. When `enforce_containment` is true
/// (live runs), each file must exist as a regular file inside `base_dir`.
pub fn validate_saved_files(
    base_dir: Option<&std::path::Path>,
    files: &[String],
    enforce_containment: bool,
) -> Result<Vec<String>, String> {
    let base = if enforce_containment {
        let Some(dir) = base_dir.and_then(|dir| dir.canonicalize().ok()) else {
            return Err("The output folder could not be resolved".into());
        };
        Some(dir)
    } else {
        None
    };
    let mut validated = Vec::with_capacity(files.len());
    for file in files {
        let trimmed = file.trim();
        if trimmed.is_empty() || trimmed.contains('\0') {
            continue;
        }
        let path = std::path::Path::new(trimmed);
        if !runner::is_safe_open_file(path) {
            return Err("The extension reported an unsupported file type".into());
        }
        if let Some(base) = &base {
            let resolved = if path.is_absolute() {
                path.canonicalize()
            } else {
                base.join(path).canonicalize()
            }
            .map_err(|_| "The extension reported a missing saved file".to_string())?;
            if !resolved.is_file() || !resolved.starts_with(base) {
                return Err("The extension reported a file outside its output folder".into());
            }
            if !runner::is_safe_open_file(&resolved) {
                return Err("The extension reported an unsupported file type".into());
            }
            let cleaned = runner::strip_win_verbatim(&resolved).to_string_lossy().into_owned();
            if !validated.contains(&cleaned) {
                validated.push(cleaned);
            }
        } else if !validated.iter().any(|existing| existing == trimmed) {
            validated.push(trimmed.to_owned());
        }
    }
    if validated.is_empty() {
        return Err("The extension did not report a saved file".into());
    }
    Ok(validated)
}

/// Applies one output line to a running job; returns a cover URL to fetch.
fn job_line(job: &mut Job, line: String) -> Option<String> {
    match protocol::parse(&line) {
        Some(Event::Track { title, artist, album, cover }) => {
            if !title.is_empty() {
                job.title = Some(title);
            }
            if !artist.is_empty() {
                job.artist = Some(artist);
            }
            if !album.is_empty() {
                job.album = Some(album);
            }
            return cover.filter(|_| job.cover.is_none());
        }
        Some(Event::Checkpoint(token)) => crate::resume::accept(job,token),
        Some(Event::Recording(recording)) if job.extension.manifest.kind == Kind::Resolver => {
            job.control.ambiguous |= recording.ambiguous || job.control.recording.isrc.as_ref().zip(recording.isrc.as_ref()).is_some_and(|(previous,new)| previous != new);
            if recording.isrc.is_some() { job.control.recording.isrc = recording.isrc; }
            if recording.duration_ms.is_some() { job.control.recording.duration_ms = recording.duration_ms; }
        }
        Some(Event::Recording(_)) => {}
        Some(Event::Transfer(transfer)) => {
            if transfer.speed.is_some(){job.control.last_speed=transfer.speed;}
            if let Some(total) = transfer.total { job.progress=Some((transfer.bytes as f64/total as f64).clamp(0.0,1.0) as f32); }
            job.control.transfer=Some(transfer);
        }
        Some(Event::Quality(text)) => job.quality = Some(text),
        Some(Event::Stage(text)) => {
            job.stage = Some(text);
            job.progress = None;
            job.control.transfer = None;
        }
        Some(Event::Progress(value)) => job.progress = Some(value),
        Some(Event::Saved(path)) => {
            if !job.saved.contains(&path) {
                job.saved.push(path);
            }
        }
        Some(Event::Links(links)) => job.links = links,
        Some(Event::Services(_)) => {}
        Some(Event::Error(failure)) => job.control.failure = Some(failure),
        None if line.starts_with(protocol::PREFIX) => {}
        None if job.extension.manifest.kind == Kind::Resolver
            && line.split_once(':').is_some_and(|(name, url)| {
                services::is_excluded_service(name)
                    || extensions::url_host(url.trim()).is_some_and(|host| services::is_excluded_host(&host))
            }) => {}
        None => {
            if let Some(path) = protocol::saved_line(&line)
                && !job.fallback_saved.contains(&path)
            {
                job.fallback_saved.push(path);
            }
            job.log.push(line);
            if job.log.len() > LOG_LIMIT {
                job.log.drain(..job.log.len() - LOG_LIMIT);
            }
        }
    }
    None
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl App {
    /// Queues every link in the box; links no installed extension accepts are reported.
    pub fn enqueue(&mut self) {
        if self.wait_for_import() {
            return;
        }
        let links: Vec<String> =
            self.url.text.split_whitespace().filter(|w| extensions::url_host(w).is_some()).map(str::to_owned).collect();
        if links.is_empty() {
            return;
        }
        if let [url] = links.as_slice() && crate::catalog::is_catalog_url(url) {
            self.url.clear();
            self.batch_destination = None;
            self.batch_manual = None;
            self.open_catalog(url.clone(), false);
            return;
        }
        let mut unsupported = Vec::new();
        let mut outdated = false;
        let mut duplicates = 0;
        let mut added = 0;
        let batch_id = self.next_job;
        let batch_service = (links.len() > 1).then(|| self.batch_service()).flatten();
        let batch_manual = links.len()>1 && self.batch_is_manual();
        for url in links {
            if self.active_download_duplicate(&url) { duplicates += 1; continue; }
            if crate::catalog::is_catalog_url(&url) {
                self.warn("Open a catalog link on its own to choose tracks from it.");
                continue;
            }
            let host = extensions::url_host(&url).unwrap_or_default();
            // A downloader takes the link; otherwise a resolver finds it elsewhere first.
            let Some(extension) = self.route_download(&host).cloned() else {
                if self.route_needs_update(&host) {
                    outdated = true;
                } else {
                    unsupported.push(host);
                }
                continue;
            };
            let picks = extension.manifest.options.iter().map(|o| self.pick_index(&extension.manifest.id, o)).collect();
            let id = self.next_job;
            self.next_job += 1;
            let mut job = Job::queued(id, url, self.detect_service(&host), extension, picks, &self.settings);
            job.batch_id = batch_id;
            if job.extension.manifest.kind == Kind::Resolver {
                job.batch_service = batch_service;
                if batch_manual {job.control.destinations.clear();}
            }
            self.forget_later(&job.original_url);
            self.jobs.push(job);
            added += 1;
        }
        if added > 0 {
            if let Some(first)=self.jobs.iter_mut().find(|j|j.id==batch_id) {
                first.control.skipped=duplicates + unsupported.len();
            }
            self.url.clear();
            self.batch_destination = None;
            self.batch_manual = None;
        }
        if duplicates > 0 { self.warn(format!("Skipped {duplicates} track link(s) already in the queue.")); }
        if !unsupported.is_empty() {
            unsupported.dedup();
            self.warn(format!("No installed extension handles {}.", unsupported.join(", ")));
        }
        if outdated {
            self.warn(extensions::PACKAGE_UPDATE_REQUIRED);
        }
        self.pump();
    }

    pub fn enqueue_lookup(&mut self, index: usize, extension_id: &str) {
        if self.wait_for_import() {
            return;
        }
        let Some(entry) = self.history.get(index).cloned() else { return };
        let Some(extension) = self.enabled_extensions().find(|i| i.manifest.id == extension_id && i.manifest.supports_lookup()).cloned() else {
            return;
        };
        if self.removing.contains(extension_id) {
            return;
        }
        if let Some(message) = extension.manifest.tag_writer_update() {
            self.warn(message);
            return;
        }
        let Some(job) = self.lookup_job(&entry, extension, true) else { return };
        self.watched_lookups.push(job.id);
        self.jobs.push(job);
        self.lookup_picker = None;
        self.pump();
    }

    /// Queues a lookup extension for all selected, non-missing Library tracks.
    pub fn enqueue_batch_lookup(&mut self, extension_id: &str) {
        if self.wait_for_import() || self.library_selected.is_empty() {
            return;
        }
        let Some(extension) = self.enabled_extensions().find(|i| i.manifest.id == extension_id && i.manifest.supports_lookup()).cloned() else {
            return;
        };
        if self.removing.contains(extension_id) {
            return;
        }
        if let Some(message) = extension.manifest.tag_writer_update() {
            self.warn(message);
            return;
        }
        let selected_entries: Vec<Entry> = self
            .history
            .iter()
            .filter(|entry| {
                self.library_selected.contains(&App::entry_selection_key(entry))
                    && !self.entry_is_missing(entry)
            })
            .cloned()
            .collect();
        let mut added = 0usize;
        for entry in selected_entries {
            if let Some(job) = self.lookup_job(&entry, extension.clone(), false) {
                self.watched_lookups.push(job.id);
                self.jobs.push(job);
                added += 1;
            }
        }
        self.library_batch_lookup_open = false;
        self.library_selected.clear();
        self.library_select_mode = false;
        if added > 0 {
            self.success(format!(
                "Queued {added} track{} for {}",
                if added == 1 { "" } else { "s" },
                extension.manifest.name
            ));
            self.pump();
        } else {
            self.warn("No eligible FLAC tracks were queued.");
        }
    }

    /// Quickly queues a single track from Catalog without leaving the Catalog page.
    pub fn quick_queue_catalog_track(&mut self, url: String, title: String) {
        if self.active_download_duplicate(&url) { self.warn("This track is already in the queue."); return; }
        if self.wait_for_import() {
            return;
        }
        let Some(host) = extensions::url_host(&url) else {
            self.warn("Invalid track link.");
            return;
        };
        let Some(extension) = self.route_download(&host).cloned() else {
            self.warn(format!("No installed extension handles {host}."));
            return;
        };
        let picks = extension
            .manifest
            .options
            .iter()
            .map(|o| self.pick_index(&extension.manifest.id, o))
            .collect();
        let id = self.next_job;
        self.next_job += 1;
        let mut job = Job::queued(id, url, self.detect_service(&host), extension, picks, &self.settings);
        let label = if title.trim().is_empty() {
            "track".to_owned()
        } else {
            job.title = Some(title.clone());
            format!("\"{title}\"")
        };
        self.forget_later(&job.original_url);
        self.jobs.push(job);
        self.success(format!("Queued {label} for download"));
        self.pump();
    }

    fn lookup_job(&mut self, entry: &Entry, extension: Installed, warn_duplicate: bool) -> Option<Job> {
        let file = entry.flac_file()?;
        let Ok(file) = std::path::absolute(file) else {
            if warn_duplicate {
                self.error("Could not resolve the track's file path.");
            }
            return None;
        };
        let id = &extension.manifest.id;
        if self.jobs.iter().any(|j| !j.is_finished() && &j.extension.manifest.id == id && j.lookup_file.as_ref() == Some(&file)) {
            if warn_duplicate {
                self.warn("This lookup is already in the queue.");
            }
            return None;
        }
        let picks = extension.manifest.options.iter().map(|o| self.pick_index(id, o)).collect();
        let mut job = Job::queued(self.next_job, entry.url.clone(), None, extension, picks, &self.settings);
        job.lookup_file = Some(file);
        job.title = Some(entry.title.clone());
        job.artist = Some(entry.artist.clone()).filter(|s| !s.is_empty());
        job.album = Some(entry.album.clone()).filter(|s| !s.is_empty());
        job.cover = entry.cover.clone();
        self.next_job += 1;
        Some(job)
    }

    // A tag writer replaces the FLAC. Let it finish before another lookup reads the same track.
    pub(crate) fn lookup_blocked(&self, index: usize) -> bool {
        let Some(file) = &self.jobs[index].lookup_file else { return false };
        self.pending_writes.contains(file) || self.jobs.iter().enumerate().any(|(other, job)| {
            job.lookup_file.as_ref() == Some(file)
                && (job.is_running() || (other < index && !job.is_finished()))
        })
    }

    /// The unfinished or failed lookup to show on a Library row: the newest that is still going,
    /// else a failure no later lookup of the same kind has replaced.
    pub fn entry_lookup(&self, entry: &Entry) -> Option<&Job> {
        if !self.jobs.iter().any(|job| job.is_lookup() && job.status != Status::Done) {
            return None;
        }
        let file = std::path::absolute(entry.flac_file()?).ok()?;
        let lookups = || self.jobs.iter().filter(|job| job.lookup_file.as_ref() == Some(&file));
        lookups().rfind(|job| !job.is_finished()).or_else(|| {
            lookups().rfind(|job| {
                let newest = lookups().filter(|other| other.extension.manifest.kind == job.extension.manifest.kind).map(|other| other.id).max();
                matches!(job.status, Status::Failed(_) | Status::Interrupted) && newest == Some(job.id)
            })
        })
    }

    /// Runs a lookup again from the Library and reports its result there.
    pub fn retry_lookup(&mut self, job_id: u64) {
        self.retry_job(job_id);
        if self.jobs.iter().any(|job| job.id == job_id && !job.is_finished()) && !self.watched_lookups.contains(&job_id) {
            self.watched_lookups.push(job_id);
        }
    }

    /// The jobs the Downloads page shows. Lookups stay with their track in the Library.
    pub fn downloads(&self) -> impl Iterator<Item = &Job> {
        self.jobs.iter().filter(|job| !job.is_lookup())
    }

    /// Drops lookups the Library no longer shows: saved and cancelled ones, and failures a
    /// newer lookup of the same kind has replaced.
    fn prune_lookups(&mut self) {
        let dropped: Vec<u64> = self.jobs.iter()
            .filter(|job| job.is_lookup() && job.is_finished() && job.control.recovery.is_none() && !self.watched_lookups.contains(&job.id))
            .filter(|job| matches!(job.status, Status::Done | Status::Cancelled) || self.jobs.iter().any(|other| {
                other.id > job.id && other.lookup_file == job.lookup_file && other.extension.manifest.kind == job.extension.manifest.kind
            }))
            .map(|job| job.id)
            .collect();
        if !dropped.is_empty() {
            self.jobs.retain(|job| !dropped.contains(&job.id));
            self.checkpoint_queue();
        }
    }

    /// Reports the lookups started from the Library once all of them have finished.
    pub(crate) fn poll_lookups(&mut self) {
        self.prune_lookups();
        let watched = |job: &&Job| self.watched_lookups.contains(&job.id);
        if self.watched_lookups.is_empty() || self.jobs.iter().filter(watched).any(|job| !job.is_finished()) {
            return;
        }
        let jobs: Vec<&Job> = self.jobs.iter().filter(watched).collect();
        let done = jobs.iter().filter(|job| job.status == Status::Done).count();
        let failed = jobs.iter().filter(|job| matches!(job.status, Status::Failed(_) | Status::Interrupted)).count();
        let single = match jobs.as_slice() {
            [job] => {
                let title = job.title.as_deref().unwrap_or("this track");
                let lyrics = job.extension.manifest.kind == Kind::Lyrics;
                match &job.status {
                    Status::Done if job.lyrics_outcome == Some(crate::lyrics::Outcome::Preserved) => {
                        Some(format!("Lyrics saved. Kept the ones already in \"{title}\""))
                    }
                    Status::Done if lyrics => Some(format!("Lyrics added to \"{title}\"")),
                    Status::Done => Some(format!("Tags updated for \"{title}\"")),
                    Status::Failed(error) => Some(format!("Could not get {} for \"{title}\": {error}", if lyrics { "lyrics" } else { "tags" })),
                    _ => None,
                }
            }
            _ => None,
        };
        self.watched_lookups.clear();
        if done + failed == 0 {
            return;
        }
        let message = single.unwrap_or_else(|| format!("Lookup finished. {done} done, {failed} failed"));
        if failed == 0 {
            self.success(message);
        } else if done == 0 {
            self.error(message);
        } else {
            self.warn(message);
        }
    }

    /// The first queued job with a free slot. One extension runs no more lookups at once than
    /// `max_concurrent_jobs`, so a batch does not flood its service.
    pub(crate) fn next_startable(&self) -> Option<usize> {
        let held = self.automation.start.is_some() || self.queue_paused;
        let limit = self.settings.max_concurrent_jobs.clamp(1, 4);
        let running = |lookup: bool| self.jobs.iter().filter(move |j| j.is_running() && j.is_lookup() == lookup);
        let downloads_full = held || running(false).count() >= limit;
        let lookups_full = running(true).count() >= limit.max(MAX_LOOKUPS);
        let browser_busy = self.jobs.iter().any(|j| j.is_running() && j.extension.manifest.browser)
            || self.installed.iter().any(|i| {
                i.manifest.browser && !i.manifest.status.is_empty() && self.checking.contains_key(&i.manifest.id)
            });
        self.jobs.iter().enumerate().position(|(index, job)| {
            let id = &job.extension.manifest.id;
            if job.status != Status::Queued || self.provider_cooling_down(id) || self.lookup_blocked(index) {
                return false;
            }
            let full = if job.is_lookup() {
                lookups_full || running(true).filter(|other| other.extension.manifest.id == *id).count() >= limit
            } else {
                downloads_full
            };
            let live = self.installed.iter().find(|i| i.manifest.id == *id);
            let needs_browser = live.map_or(job.extension.manifest.browser, |i| i.manifest.browser);
            !full && !(needs_browser && browser_busy)
        })
    }

    /// Starts queued jobs: downloads up to `max_concurrent_jobs`, and lookups in slots of their own
    /// that a paused or scheduled queue does not hold back. Keeps browser-backed extensions serialized
    /// against both running browser jobs and active browser status checks.
    pub fn pump(&mut self) {
        self.promote_due_retries(now());
        self.checkpoint_queue();
        if self.queue_error.is_some() || self.queue_saving || self.importing > 0 || self.link.is_none() {
            return;
        }
        loop {
            self.checkpoint_queue();
            if self.queue_saving { return; }
            let Some(index) = self.next_startable() else { return };
            let id = self.jobs[index].extension.manifest.id.clone();
            if self.settings.disabled.contains(&id) {
                self.jobs[index].status=Status::Failed(format!("Enable {} to run this job.",self.jobs[index].extension.manifest.name));
                continue;
            }
            let live = self.installed.iter().find(|i| i.manifest.id == id).cloned();
            if self.removing.contains(&id) || live.is_none() {
                let name = self.jobs[index].extension.manifest.name.clone();
                self.jobs[index].status = Status::Failed(format!("Install {name} to run this job."));
                continue;
            }
            let live = live.unwrap();
            if live.manifest.requires_update() {
                self.jobs[index].status = Status::Failed(extensions::PACKAGE_UPDATE_REQUIRED.into());
                continue;
            }
            let Some(program) = live.executable() else {
                let name = live.manifest.name.clone();
                self.jobs[index].status = Status::Failed(format!("{name} has no build for this computer"));
                continue;
            };
            if self.jobs[index].option_values.is_empty() {
                self.jobs[index].option_values = option_values(&self.jobs[index].extension.manifest, &self.jobs[index].picks);
            }
            let aligned_picks = match align_options(&live.manifest, &self.jobs[index].option_values) {
                Ok(picks) => picks,
                Err(error) => {
                    self.jobs[index].options_need_review = true;
                    self.jobs[index].status = Status::Failed(error);
                    continue;
                }
            };
            self.jobs[index].extension = live;
            self.jobs[index].picks = aligned_picks;
            if self.jobs[index].control.quality.is_none() {
                let (quality, lower) = self.jobs[index].extension.manifest.requested_audio_quality(&self.jobs[index].picks, self.jobs[index].service.map(|service| service.name));
                self.jobs[index].control.quality = quality;
                self.jobs[index].control.allow_lower_quality = lower;
            }

            let point=crate::resume::available(&self.jobs[index],&self.jobs[index].extension.manifest);
            if self.jobs[index].control.checkpoint.is_some() && point.is_none() {
                self.jobs[index].control.checkpoint=None;
                self.jobs[index].log.push("The previous checkpoint is unavailable or incompatible; this attempt restarts the transfer".into());
            }
            let job = &self.jobs[index];
            let manifest = job.extension.manifest.clone();
            let (data, browser) = (self.paths.data(&manifest.id), self.paths.browser());
            let paths = self.paths.clone();
            let helpers = self.settings.helpers.clone();
            let output_dir = job.output.clone();
            let limit = self.settings.speed_limit.saturating_mul(1024);
            let layout = job.layout.clone();
            let url = job.url.clone();
            let lookup_file = job.lookup_file.clone();
            let picks = job.picks.clone();
            let resolver_source = if manifest.kind == Kind::Resolver {
                services::by_name("poseidon")
                    .and_then(|service| self.source_downloader(service))
                    .filter(|source| source.manifest.hosts.first().is_some_and(|host| !self.candidates_for(host).is_empty()))
                    .map(|source| extensions::resolver_source_key(&source.manifest.id))
            } else {
                None
            };
            let job_id = job.id;
            let Some(link) = &self.link else { return };
            let msg_send = link.sender();
            let handle = JobHandle::detached();
            let job = &mut self.jobs[index];
            crate::workflow::begin_attempt(job);
            job.status = Status::Running;
            job.stage = Some("Starting".into());
            job.handle = Some(handle.clone());
            std::thread::spawn(move || {
                let staging = if manifest.kind == Kind::Downloader && point.is_none() {
                    match layout.staging(&output_dir) {
                        Ok(staging) => staging,
                        Err(error) => {
                            msg_send(Msg::Job(
                                job_id,
                                JobEvent::Exit(Err(format!("Could not prepare the download folder: {error}"))),
                            ));
                            return;
                        }
                    }
                } else {
                    None
                };
                let output_text = staging
                    .as_ref()
                    .map_or_else(|| point.as_ref().map_or(output_dir.as_path(), |point| point.directory.as_path()), |dir| dir.path())
                    .to_string_lossy()
                    .into_owned();
                if let Some(staging) = staging {
                    msg_send(Msg::JobStaging(job_id, staging));
                }
                let (data_text, browser_text) = (
                    data.to_string_lossy().into_owned(),
                    browser.to_string_lossy().into_owned(),
                );
                let file_text = lookup_file.as_deref().map(|p| p.to_string_lossy()).unwrap_or_default();
                let fill = Fill {
                    url: &url,
                    file: &file_text,
                    output: &output_text,
                    data: &data_text,
                    browser: &browser_text,
                };
                let mut env = helpers.command_env(&paths, &manifest, &fill);
                if manifest.kind==Kind::Downloader {
                    msg_send(Msg::Space(fs2::available_space(&output_dir).ok()));
                    if limit>0 && manifest.speed_limit {env.push(("FLACORA_RATE_LIMIT_BPS".into(),limit.to_string()));}
                }
                if let Some(key) = resolver_source {
                    env.push((key, "1".into()));
                }
                let mut args=extensions::command_args(&manifest,&fill,&picks);
                if let Some(point)=point { args.extend(crate::resume::args(&manifest,&point)); }
                let spec = runner::Spec {
                    program,
                    args,
                    env,
                    cwd: data,
                };
                let event_send = Arc::new(move |event| msg_send(Msg::Job(job_id, event)));
                if let Err(error) = runner::spawn_into(handle, spec, event_send.clone()) {
                    event_send(JobEvent::Exit(Err(error)));
                }
            });
        }
    }

    pub fn job_event(&mut self, job_id: u64, event: JobEvent) {
        let Some(index) = self.jobs.iter().position(|j| j.id == job_id && j.is_running()) else { return };
        match event {
            JobEvent::Line(line) => {
                if self.jobs[index].cancelling {
                    return;
                }
                if let Some(url) = job_line(&mut self.jobs[index], line) {
                    let paths = self.paths.clone();
                    self.background_opt(move || {
                        library::cover_from_url(&paths, &url).map(|(path, bytes)| Msg::JobCover(job_id, path, bytes))
                    });
                }
            }
            JobEvent::Exit(exit) => {
                let work=&self.jobs[index];
                if !work.cancelling && work.handle.is_some() {
                    let ok=matches!(exit,Ok(0)) && !work.control.timed_out;
                    self.log_attempt(work.extension.manifest.id.clone(),ok,work.control.last_speed);
                }
                let job = &mut self.jobs[index];
                let cancelled = job.cancelling || job.handle.take().is_none();
                job.handle = None;
                job.cancelling = false;
                job.progress = None;
                job.stage = None;
                job.status = match exit {
                    _ if cancelled => Status::Cancelled,
                    Ok(0) => Status::Done,
                    Ok(code) => Status::Failed(
                        job.log
                            .iter()
                            .rev()
                            .find_map(|l| protocol::error_line(l))
                            .unwrap_or(format!("The extension exited with code {code}")),
                    ),
                    Err(e) => Status::Failed(e),
                };
                if job.control.timed_out && !cancelled {
                    job.status = Status::Failed(job.control.failure.as_ref().map(|failure| failure.message.clone()).unwrap_or_else(|| "The extension timed out".into()));
                }
                if job.status == Status::Cancelled {
                    crate::workflow::finish_attempt(job, "cancelled", None);
                    job.control.retry_at = None;
                } else if job.status == Status::Done {
                    crate::workflow::finish_attempt(job, "succeeded", None);
                    job.control.failure = None;
                }
                let mut staging = job.staging.take();
                if job.control.checkpoint.is_some() && let Some(directory)=staging.take() { let _=directory.keep(); }
                let checkpoint_directory=job.control.checkpoint.as_ref().map(|point|point.directory.clone());
                if job.saved.is_empty() && !job.fallback_saved.is_empty() {
                    job.saved = std::mem::take(&mut job.fallback_saved);
                } else {
                    job.fallback_saved.clear();
                }
                let enforce_containment = self.link.is_some();
                if enforce_containment && job.extension.manifest.kind == Kind::Downloader && job.status != Status::Done && !job.saved.is_empty() {
                    job.control.recovery = Some(crate::recovery::SavedOutput {
                        directory: staging.take().map(tempfile::TempDir::keep).or_else(||checkpoint_directory.clone()), source_output: job.output.clone(), files: job.saved.clone(),
                    });
                }
                if job.status == Status::Done {
                    match (job.extension.manifest.kind, staging) {
                        (Kind::Resolver, _) => self.offer_choices(job_id),
                        _ if job.saved.is_empty() => {
                            job.status = Status::Failed("The extension did not report a saved file".into());
                        }
                        (Kind::Downloader, staging) => {
                            if enforce_containment {
                                job.control.recovery = Some(crate::recovery::SavedOutput {
                                    directory: staging.map(tempfile::TempDir::keep).or(checkpoint_directory), source_output: job.output.clone(), files: job.saved.clone(),
                                });
                                self.recover_completed_output(job_id);
                                return;
                            }
                            match validate_saved_files(Some(&job.output), &job.saved, false) {
                                Ok(valid) => { job.saved = valid; self.record(job_id); }
                                Err(error) => job.status = Status::Failed(error),
                            }
                        }
                        _ => {
                            let file = job.lookup_file.clone();
                            let parent = file.as_deref().and_then(Path::parent).map(PathBuf::from);
                            if enforce_containment {
                                let files = std::mem::take(&mut job.saved);
                                job.status = Status::Running;
                                job.stage = Some("Verifying Output".into());
                                if job.extension.manifest.can_write_tags() && let Some(file) = file {
                                    let paths = self.paths.clone();
                                    self.background(move || {
                                        let result = (|| {
                                            let mut validated = validate_saved_files(parent.as_deref(), &files, true)?;
                                            let expected = file.canonicalize().map_err(|_| "The FLAC file is missing")?;
                                            if validated.len() != 1 || Path::new(&validated[0]).canonicalize().ok().as_ref() != Some(&expected) {
                                                return Err("The extension did not report the original FLAC as tagged".into());
                                            }
                                            library::read_tagged_track(&paths, validated.remove(0))
                                        })();
                                        Msg::TagsWritten(job_id, result)
                                    });
                                } else if job.extension.manifest.kind == Kind::Lyrics && job.lyrics.embed && let Some(file) = file {
                                    let handle = JobHandle::detached();
                                    job.handle = Some(handle.clone());
                                    job.stage = Some("Embedding Lyrics".into());
                                    self.background(move || {
                                        let valid = match validate_saved_files(parent.as_deref(), &files, true) {
                                            Ok(files) => files,
                                            Err(e) => return Msg::JobValidated(job_id, Err(e)),
                                        };
                                        let result = match valid.as_slice() {
                                            [path] => crate::lyrics::embed(&file, Path::new(path), Some(&handle)).map_err(|e| e.to_string()),
                                            _ => Err("Expected one lyrics file".into()),
                                        };
                                        Msg::LyricsSaved(job_id, valid, result)
                                    });
                                } else {
                                    self.background(move || Msg::JobValidated(job_id, validate_saved_files(parent.as_deref(), &files, true)));
                                }
                                return;
                            }
                            match validate_saved_files(parent.as_deref(), &job.saved, false) {
                                Ok(valid) => {
                                    job.saved = valid;
                                    self.refresh_library_files();
                                }
                                Err(error) => job.status = Status::Failed(error),
                            }
                        }
                    }
                }
                if let Status::Failed(message) = &self.jobs[index].status {
                    let failure = self.jobs[index].control.failure.clone()
                        .unwrap_or_else(|| crate::protocol::Failure::new("unknown", message.clone()));
                    self.handle_job_failure(index, failure);
                }
                self.refresh_tools_if_missing();
                self.pump();
                self.pump_status_checks();
            }
        }
    }

    pub fn lyrics_saved(&mut self, id: u64, files: Vec<String>, result: Result<crate::lyrics::Outcome, String>) {
        let Some(job) = self.jobs.iter_mut().find(|job| job.id == id && job.is_running()) else { return };
        job.handle = None;
        if !job.cancelling {
            match result {
                Ok(outcome) => {
                    job.lyrics_outcome = Some(outcome);
                    if let Some(file) = job.lookup_file.as_ref().map(|path| path.to_string_lossy().into_owned()) {
                        self.refresh_track_specs(file);
                    }
                }
                Err(error) => {
                    // This warning says more than the lookup's own result would.
                    if self.watched_lookups == [id] {
                        self.watched_lookups.clear();
                    }
                    let message = format!("Lyrics saved separately. Could not embed them: {error}");
                    job.log.push(message.clone());
                    self.warn(message);
                }
            }
        }
        self.job_validated(id, Ok(files));
    }

    pub fn job_validated(&mut self, job_id: u64, result: Result<Vec<String>, String>) {
        let Some(job) = self.jobs.iter_mut().find(|j| j.id == job_id && j.is_running()) else { return };
        job.handle = None;
        let cancelled = job.cancelling;
        let is_downloader = job.extension.manifest.kind == Kind::Downloader;
        let lyrics_for = (job.extension.manifest.kind == Kind::Lyrics).then(|| job.lookup_file.clone()).flatten();
        job.cancelling = false;
        job.stage = None;
        if cancelled {
            job.status = Status::Cancelled;
            self.refresh_tools_if_missing();
            self.pump();
            self.pump_status_checks();
            return;
        }
        match result {
            Ok(valid) => {
                job.saved = valid;
                job.status = Status::Done;
                if is_downloader {
                    self.record(job_id);
                } else {
                    self.refresh_library_files();
                }
                if let Some(file) = lyrics_for {
                    self.reload_player_lyrics(&file);
                }
            }
            Err(error) => job.status = Status::Failed(error),
        }
        self.refresh_tools_if_missing();
        self.pump();
        self.pump_status_checks();
    }

    pub fn tags_written(&mut self, job_id: u64, result: Result<library::TaggedTrack, String>) {
        let Some(job) = self.jobs.iter_mut().find(|j| j.id == job_id && j.is_running()) else { return };
        if job.cancelling {
            return self.job_validated(job_id, Ok(Vec::new()));
        }
        let track = match result {
            Ok(track) => track,
            Err(error) => return self.job_validated(job_id, Err(error)),
        };
        let Some(file) = job.lookup_file.clone() else {
            return self.job_validated(job_id, Err("The job has no FLAC file to tag".into()));
        };
        let set = |field: &mut Option<String>, value: &String| {
            if !value.is_empty() {
                *field = Some(value.clone());
            }
        };
        set(&mut job.title, &track.title);
        set(&mut job.artist, &track.artist);
        set(&mut job.album, &track.album);
        let cover = track.cover.map(|(path, bytes)| {
            let path = path.to_string_lossy().into_owned();
            job.cover = Some(path.clone());
            (path, bytes)
        });
        let mut updated = false;
        for entry in &mut self.history {
            if entry.flac_file().and_then(|path| std::path::absolute(path).ok()).as_ref() != Some(&file) {
                continue;
            }
            for (field, value) in [(&mut entry.title, &track.title), (&mut entry.artist, &track.artist), (&mut entry.album, &track.album)] {
                if !value.is_empty() {
                    field.clone_from(value);
                }
            }
            if let Some((path, _)) = &cover {
                entry.cover = Some(path.clone());
            }
            updated = true;
        }
        if let Some((path, bytes)) = cover {
            self.load_image(path, bytes);
        }
        if updated {
            self.save_history();
        }
        self.job_validated(job_id, Ok(vec![track.file]));
    }

    pub fn download_placed(&mut self, job_id: u64, result: Result<Vec<String>, String>) {
        let Some(job) = self.jobs.iter_mut().find(|j| j.id == job_id && j.is_running()) else { return };
        let cancelled = job.cancelling;
        job.cancelling = false;
        job.stage = None;
        if cancelled {
            job.status = Status::Cancelled;
            if let Ok(files)=result && !files.is_empty() {
                job.saved=files.clone();
                job.control.checkpoint=None;
                job.control.recovery=Some(crate::recovery::SavedOutput{directory:None,source_output:job.output.clone(),files});
                job.log.push("Saving finished after cancellation; completed audio is retained without adding it to Library".into());
            }
            self.refresh_tools_if_missing();
            self.pump();
            self.pump_status_checks();
            return;
        }
        match result {
            Ok(files) => {
                job.saved = files;
                job.control.recovery = None;
                job.control.checkpoint = None;
                job.control.failure = None;
                job.status = Status::Done;
                self.record(job_id);
            }
            Err(error) => {
                if job.control.failure.as_ref().is_none_or(|failure| failure.message != error) {
                    job.control.failure = Some(crate::protocol::Failure::new("storage", error.clone()));
                }
                job.status = Status::Failed(error);
            },
        }
        self.refresh_tools_if_missing();
        self.pump();
        self.pump_status_checks();
    }

    /// Offers downloadable results, applying a service already chosen for the batch if available.
    pub(crate) fn download_choices(&self, links: &[(String, String)]) -> Vec<Choice> {
        let mut choices: Vec<(usize, usize, Choice)> = Vec::new();
        for (_, url) in links {
            let Some(host) = extensions::url_host(url) else { continue };
            let (Some(downloader), Some(service)) = (self.selected_for(&host), self.detect_service(&host)) else { continue };
            if choices.iter().any(|(_, _, c)| c.service.key == service.key) {
                continue;
            }
            let service_rank = services::SERVICES.iter().position(|s| s.key == service.key).unwrap_or(usize::MAX);
            let choice = Choice {
                service,
                url: url.clone(),
                downloader: downloader.manifest.id.clone(),
                downloader_name: downloader.manifest.name.clone(),
            };
            choices.push((extensions::rank(&downloader.manifest), service_rank, choice));
        }
        choices.sort_by_key(|(rank, service, _)| (*rank, *service));
        choices.into_iter().map(|(_, _, choice)| choice).collect()
    }

    fn offer_choices(&mut self, job_id: u64) {
        let Some(index) = self.jobs.iter().position(|j| j.id == job_id) else { return };
        let tried = self.jobs[index].control.services_tried.clone();
        if !tried.is_empty() {
            let links = std::mem::take(&mut self.jobs[index].links);
            self.jobs[index].links = links.into_iter().filter(|(_, url)| {
                let service = extensions::url_host(url).and_then(|host| self.detect_service(&host));
                service.is_none_or(|service| !tried.iter().any(|key| key == service.key))
            }).collect();
        }
        let choices = self.download_choices(&self.jobs[index].links);
        let has_downloader = self.enabled_extensions().any(|item| item.manifest.kind == Kind::Downloader && !item.manifest.requires_update());
        let resolver = self.jobs[index].extension.manifest.name.clone();
        let job = &mut self.jobs[index];
        if choices.is_empty() {
            let found: Vec<&str> = job.links.iter().map(|(service, _)| service.as_str()).collect();
            job.status = Status::Failed(if found.is_empty() {
                format!("{resolver} found this track on no other service")
            } else {
                format!("Found on {}, but no installed extension downloads from there", found.join(", "))
            });
            if let Status::Failed(message) = &job.status {
                job.control.failure = Some(crate::protocol::Failure::new(if has_downloader { "no_usable_links" } else { "missing_extension" }, message.clone()));
            }
            return;
        }
        job.choices = choices;
        job.status = Status::Choosing;
        if self.importing == 0 {
            self.apply_batch_service(index);
        }
    }

    /// The other ways to get the track of a failed download, for the user to pick from.
    pub fn alternatives(&self, job: &Job) -> Vec<Alternative> {
        if !matches!(job.status, Status::Failed(_)) || job.is_lookup() || job.control.recovery.is_some() {
            return Vec::new();
        }
        let current = &job.extension.manifest;
        let mut found = Vec::new();
        if current.kind == Kind::Downloader {
            let host = extensions::url_host(&job.url).unwrap_or_default();
            if let Some(service) = self.detect_service(&host) {
                found.extend(self.candidates_for(&host).into_iter().filter(|item| item.manifest.id != current.id).map(|item| {
                    Alternative::Download(Choice {
                        service,
                        url: job.url.clone(),
                        downloader: item.manifest.id.clone(),
                        downloader_name: item.manifest.name.clone(),
                    })
                }));
            }
            found.extend(self.download_choices(&job.links).into_iter().filter(|choice| Some(choice.service) != job.service).map(Alternative::Download));
            if !job.links.is_empty() {
                return found;
            }
        }
        let host = extensions::url_host(&job.original_url).unwrap_or_default();
        let preferred = self.settings.preferred.get(crate::app::RESOLVER_KEY);
        let mut resolvers = self.resolvers_for(&host);
        resolvers.retain(|item| item.manifest.id != current.id);
        resolvers.sort_by_key(|item| Some(&item.manifest.id) != preferred);
        // A failed resolver leaves each other one to try; a failed download needs just one.
        let limit = if current.kind == Kind::Resolver { resolvers.len() } else { 1 };
        found.extend(resolvers.into_iter().take(limit).map(|item| Alternative::Find(item.manifest.id.clone(), item.manifest.name.clone())));
        found
    }

    /// Runs a failed job again the way the user picked.
    pub fn try_alternative(&mut self, job_id: u64, alternative: &Alternative) {
        if self.wait_for_import() {
            return;
        }
        let Some(index) = self.jobs.iter().position(|job| job.id == job_id) else { return };
        if !self.alternatives(&self.jobs[index]).contains(alternative) {
            return;
        }
        let id = match alternative {
            Alternative::Download(choice) => &choice.downloader,
            Alternative::Find(id, _) => id,
        };
        let Some(extension) = self.enabled_extensions().find(|item| item.manifest.id == *id).cloned() else { return };
        let original = extensions::url_host(&self.jobs[index].original_url).and_then(|host| self.detect_service(&host));
        let picks: Vec<usize> = extension.manifest.options.iter().map(|option| self.pick_index(id, option)).collect();
        let job = &mut self.jobs[index];
        let failed = job.service.filter(|_| job.extension.manifest.kind == Kind::Downloader);
        reset_job_for_retry(job);
        job.control.checkpoint = None;
        job.options_need_review = false;
        job.option_values = option_values(&extension.manifest, &picks);
        match alternative {
            Alternative::Download(choice) => {
                job.log.push(format!("Trying {} with {}", choice.service.name, choice.downloader_name));
                job.service = Some(choice.service);
                job.url = choice.url.clone();
                (job.control.quality, job.control.allow_lower_quality) = extension.manifest.requested_audio_quality(&picks, Some(choice.service.name));
            }
            Alternative::Find(_, name) => {
                job.log.push(format!("Looking for the track on other services with {name}"));
                job.service = original;
                job.url = job.original_url.clone();
                job.resolved = None;
                (job.control.quality, job.control.allow_lower_quality) = (None, false);
                // The result waits for the user, without the service that just failed.
                job.batch_service = None;
                job.control.destinations.clear();
                job.control.services_tried.extend(failed.map(|service| service.key.to_owned()));
            }
        }
        job.picks = picks;
        job.extension = extension;
        self.pump();
    }

    /// Gives up on a failed job but keeps it in the list, where it can be started again.
    pub fn dismiss_failure(&mut self, job_id: u64) {
        if let Some(job) = self.jobs.iter_mut().find(|job| job.id == job_id && matches!(job.status, Status::Failed(_))) {
            job.status = Status::Cancelled;
            self.checkpoint_queue();
        }
    }

    pub(crate) fn apply_waiting_batch_services(&mut self) {
        let waiting: Vec<_> = self.jobs.iter()
            .filter(|job| job.status == Status::Choosing && (job.batch_service.is_some() || !job.control.destinations.is_empty()))
            .map(|job| job.id).collect();
        if waiting.is_empty() {
            return;
        }
        for id in waiting {
            self.offer_choices(id);
        }
        self.pump();
    }

    fn apply_batch_service(&mut self, index: usize) {
        let job = &self.jobs[index];
        if job.control.ambiguous { return; }
        let services: Vec<_> = job.batch_service.into_iter().chain(job.control.destinations.iter().filter_map(|key| crate::services::by_name(key))).collect();
        for service in services {
            let Some(choice) = job.choices.iter().find(|choice| choice.service == service) else { continue };
            let Some(downloader) = extensions::url_host(&choice.url).and_then(|host| self.selected_for(&host)).cloned() else { continue };
            self.queue_resolved_job(index, service, choice.url.clone(), downloader);
            return;
        }
    }

    /// Hands a job waiting for a choice to the downloader of `choice` and queues it.
    pub fn choose(&mut self, job_id: u64, choice: usize) {
        if self.wait_for_import() {
            return;
        }
        let Some(index) = self.jobs.iter().position(|j| j.id == job_id && j.status == Status::Choosing) else { return };
        let Some(picked) = self.jobs[index].choices.get(choice).cloned() else { return };
        let Some(downloader) = self.installed.iter().find(|i| !self.settings.disabled.contains(&i.manifest.id) && i.manifest.id == picked.downloader
            && !self.removing.contains(&i.manifest.id)).cloned() else {
            self.jobs[index].status = Status::Failed(format!("{} is no longer installed", picked.downloader_name));
            return;
        };
        self.queue_resolved_job(index, picked.service, picked.url, downloader);
        self.pump();
    }

    fn queue_resolved_job(&mut self, index: usize, service: &'static Service, url: String, downloader: Installed) {
        let picks: Vec<usize> = downloader.manifest.options.iter().map(|o| self.pick_index(&downloader.manifest.id, o)).collect();
        let job = &mut self.jobs[index];
        let resolver = job.extension.manifest.name.clone();
        job.log.push(format!("{resolver}: chose {}, downloading with {}", service.name, downloader.manifest.name));
        job.resolved = Some((resolver, job.service));
        job.service = Some(service);
        job.url = url;
        crate::workflow::reset_budget(job);
        job.option_values = option_values(&downloader.manifest, &picks);
        job.picks = picks;
        job.extension = downloader;
        if job.control.quality.is_none() {
            let (quality, lower) = job.extension.manifest.requested_audio_quality(&job.picks, Some(service.name));
            job.control.quality = quality;
            job.control.allow_lower_quality = lower;
        }
        job.choices.clear();
        job.status = Status::Queued;
    }

    /// Adds a finished job to the history and finds its cover when it has none yet.
    fn record(&mut self, job_id: u64) {
        let Some(job) = self.jobs.iter_mut().find(|j| j.id == job_id) else { return };
        if let Some(entry) = self.history.iter().find(|entry| job.main_file().is_some_and(|file| entry.files.iter().any(|existing| existing == file))) {
            job.finished = Some(entry.date);
            return;
        }
        let date = now();
        job.finished = Some(date);
        let fallback_title = job.main_file().and_then(|f| PathBuf::from(f).file_stem().map(|s| s.to_string_lossy().into_owned()));
        let entry = Entry {
            source_url: job.original_url.clone(),
            verification: job.control.verification.clone(),
            audio: Default::default(),
            favorite: false,
            title: job.title.clone().or(fallback_title).unwrap_or_else(|| job.url.clone()),
            artist: job.artist.clone().unwrap_or_default(),
            album: job.album.clone().unwrap_or_default(),
            service: job.service.map(|s| s.name.to_owned()).unwrap_or_default(),
            extension: job.extension.manifest.name.clone(),
            quality: job.quality.clone().unwrap_or_default(),
            url: job.url.clone(),
            files: job.saved.clone(),
            cover: job.cover.clone(),
            date,
        };
        let flac = job.saved.iter().find(|f| f.to_lowercase().ends_with(".flac")).cloned();
        let needs_cover = job.cover.is_none();
        let auto_tag = job.auto_tag;
        let lyrics = job.lyrics.clone();
        let mut next = self.jobs.iter().position(|job| job.status == Status::Queued).unwrap_or(self.jobs.len());
        if auto_tag
            && let Some(tagger) = self.tag_writer_for(&entry.url).cloned()
            && let Some(tag_job) = self.lookup_job(&entry, tagger, false)
        {
            self.jobs.insert(next, tag_job);
            next += 1;
        }
        if let Some(id) = &lyrics.provider && flac.is_some() {
            let provider = self.lyrics_providers().find(|item| item.manifest.id == *id).cloned();
            if let Some(provider) = provider {
                if let Some(mut lookup) = self.lookup_job(&entry, provider, false) {
                    lookup.lyrics = lyrics;
                    self.jobs.insert(next, lookup);
                }
            } else {
                self.warn("The selected lyrics extension is unavailable. Choose another in Settings.");
            }
        }
        self.finish_download(job_id);
        self.history.insert(0, entry);
        self.save_history();
        self.refresh_library_files();
        // Extensions whose server tags the file may not report artwork; read it from the file.
        if let (true, Some(flac)) = (needs_cover, flac) {
            let paths = self.paths.clone();
            self.background_opt(move || {
                library::cover_from_flac(&paths, &PathBuf::from(flac)).map(|(path, bytes)| Msg::JobCover(job_id, path, bytes))
            });
        }
    }

    pub fn lyrics_providers(&self) -> impl Iterator<Item = &Installed> {
        self.enabled_extensions().filter(|item| item.manifest.kind == Kind::Lyrics
            && item.manifest.supports_lookup() && !self.removing.contains(&item.manifest.id)
            && item.executable().is_some())
    }

    pub fn download_tag_writers(&self) -> impl Iterator<Item = &Installed> {
        self.enabled_extensions().filter(|extension| {
            let manifest = &extension.manifest;
            manifest.can_write_tags() && !self.removing.contains(&manifest.id)
                && !manifest.hosts.is_empty()
                && extension.executable().is_some()
        })
    }

    fn tag_writer_for(&self, url: &str) -> Option<&Installed> {
        let host = extensions::url_host(url)?;
        let mut matches = self.download_tag_writers()
            .filter(|extension| extensions::host_matches(&extension.manifest.hosts, &host));
        let writer = matches.next()?;
        matches.next().is_none().then_some(writer)
    }

    pub fn job_cover(&mut self, job_id: u64, path: PathBuf, bytes: Vec<u8>) {
        let path = path.to_string_lossy().into_owned();
        self.load_image(path.clone(), bytes);
        let Some(job) = self.jobs.iter_mut().find(|j| j.id == job_id) else { return };
        job.cover = Some(path.clone());
        if let Some(date) = job.finished
            && let Some(entry) = self.history.iter_mut().find(|e| e.date == date && e.url == job.url)
            && entry.cover.is_none()
        {
            entry.cover = Some(path);
            self.save_history();
        }
    }

    pub fn cancel_job(&mut self, job_id: u64) {
        let Some(job) = self.jobs.iter_mut().find(|j| j.id == job_id) else { return };
        match job.status {
            Status::Running => {
                job.cancelling = true;
                if let Some(handle) = job.handle.take() {
                    handle.cancel();
                }
            }
            Status::Queued | Status::Choosing | Status::WaitingRetry => {
                job.control.retry_at = None;
                job.choices.clear();
                job.status = Status::Cancelled;
            }
            _ => {}
        }
        self.checkpoint_queue();
    }

    pub fn retry_job(&mut self, job_id: u64) {
        if self.wait_for_import() {
            return;
        }
        let Some(job) = self.jobs.iter_mut().find(|j| j.id == job_id && j.is_finished()) else { return };
        if job.options_need_review
            && let Some(live) = self.installed.iter().find(|item| item.manifest.id == job.extension.manifest.id) {
                job.picks = live.manifest.options.iter().map(|option| self.settings.options.get(&format!("{}/{}", live.manifest.id, option.key))
                    .and_then(|value| option.choices.iter().position(|choice| choice.value == *value)).unwrap_or_else(|| option.default_index())).collect();
                job.option_values = option_values(&live.manifest, &job.picks);
                let (quality, lower) = live.manifest.requested_audio_quality(&job.picks, job.service.map(|service| service.name));
                job.control.quality = quality;
                job.control.allow_lower_quality = lower;
                job.options_need_review = false;
        }
        if job.control.recovery.is_some() {
            self.recover_completed_output(job_id);
            return;
        }
        reset_job_for_retry(job);
        self.pump();
    }

    pub fn move_job_to_top(&mut self, job_id: u64) {
        let Some(pos) = self.jobs.iter().position(|j| j.id == job_id && j.status == Status::Queued) else { return };
        let first_queued = self.jobs.iter().position(|j| j.status == Status::Queued && !j.is_lookup()).unwrap_or(pos);
        if pos > first_queued {
            let job = self.jobs.remove(pos);
            self.jobs.insert(first_queued, job);
        }
        self.checkpoint_queue();
    }

    pub fn choose_all_with_service(&mut self, service: &'static Service) {
        if self.wait_for_import() {
            return;
        }
        let batches: Vec<u64> = self.jobs.iter().filter(|job| job.status == Status::Choosing).map(|job| job.batch_id).collect();
        for job in &mut self.jobs {
            if batches.contains(&job.batch_id) && job.extension.manifest.kind == Kind::Resolver
                && matches!(job.status, Status::Queued | Status::Running | Status::Choosing | Status::WaitingRetry | Status::Interrupted) {
                job.batch_service = Some(service);
                job.control.destinations.clear();
            }
        }
        let targets: Vec<(u64, usize)> = self
            .jobs
            .iter()
            .filter(|j| j.status == Status::Choosing)
            .filter_map(|j| {
                j.choices
                    .iter()
                    .position(|c| c.service == service)
                    .map(|idx| (j.id, idx))
            })
            .collect();
        for (job_id, choice_idx) in targets {
            let Some(index) = self.jobs.iter().position(|j| j.id == job_id && j.status == Status::Choosing) else { continue };
            let Some(picked) = self.jobs[index].choices.get(choice_idx).cloned() else { continue };
            let Some(downloader) = self.installed.iter().find(|i| {
                !self.settings.disabled.contains(&i.manifest.id) && i.manifest.id == picked.downloader && !self.removing.contains(&i.manifest.id)
            }).cloned() else { continue };
            self.queue_resolved_job(index, picked.service, picked.url, downloader);
        }
        self.pump();
    }

    pub fn remove_job(&mut self, job_id: u64) {
        let Some(index) = self.jobs.iter().position(|job| job.id == job_id && !job.is_running()) else { return };
        let job = self.jobs.remove(index);
        // Remove takes the place of Cancel in a row, so a second click can land on it.
        self.success_undo("Removed from the list", crate::app::UndoAction::FinishedJobs(vec![job]));
        self.checkpoint_queue();
    }

    pub fn clear_finished(&mut self) {
        let mut kept = Vec::with_capacity(self.jobs.len());
        let mut removed = Vec::new();
        for job in self.jobs.drain(..) {
            if job.status == Status::Done && !job.is_lookup() {
                removed.push(job);
            } else {
                kept.push(job);
            }
        }
        self.jobs = kept;
        if !removed.is_empty() {
            let count = removed.len();
            self.success_undo(
                format!("Cleared {count} completed job{}", if count == 1 { "" } else { "s" }),
                crate::app::UndoAction::FinishedJobs(removed),
            );
        }
        self.checkpoint_queue();
    }

    pub fn clear_unsuccessful(&mut self) {
        let mut kept = Vec::new();
        let mut removed = Vec::new();
        for job in self.jobs.drain(..) {
            if !job.is_lookup() && matches!(job.status, Status::Failed(_) | Status::Cancelled | Status::Interrupted) { removed.push(job); } else { kept.push(job); }
        }
        self.jobs = kept;
        if !removed.is_empty() { self.success_undo(format!("Removed {} unsuccessful jobs", removed.len()), crate::app::UndoAction::FinishedJobs(removed)); }
        self.checkpoint_queue();
    }

    pub fn cancel_all_jobs(&mut self) {
        let ids: Vec<u64> = self
            .downloads()
            .filter(|j| matches!(j.status, Status::Queued | Status::Running | Status::Choosing | Status::WaitingRetry))
            .map(|j| j.id)
            .collect();
        for id in ids {
            self.cancel_job(id);
        }
    }

    pub fn retry_failed_jobs(&mut self) {
        if self.wait_for_import() {
            return;
        }
        let ids: Vec<u64> = self.downloads().filter(|job| matches!(job.status, Status::Failed(_) | Status::Cancelled | Status::Interrupted)
            && !job.options_need_review).map(|job| job.id).collect();
        for id in ids { self.retry_job(id); }
    }

    pub fn toggle_log(&mut self, job_id: u64) {
        if let Some(job) = self.jobs.iter_mut().find(|j| j.id == job_id) {
            job.show_log = !job.show_log;
        }
    }

    pub fn toggle_queue_pause(&mut self) {
        self.automation.start=None;
        self.queue_paused = !self.queue_paused;
        if !self.queue_paused {
            for job in &mut self.jobs {
                if job.status == Status::Interrupted && job.control.recovery.is_none() { reset_job_for_retry(job); }
            }
            self.pump();
        }
        self.checkpoint_queue();
    }

    pub fn failed_urls(&self) -> Vec<String> {
        self.downloads()
            .filter(|j| matches!(j.status, Status::Failed(_)))
            .map(|j| j.original_url.clone())
            .collect()
    }

    pub fn active_jobs(&self) -> usize {
        self.jobs.iter().filter(|j| matches!(j.status, Status::Queued | Status::Running | Status::Choosing | Status::WaitingRetry)).count()
    }
}

pub(crate) fn reset_job_for_retry(job: &mut Job) {
    crate::workflow::reset_budget(job);
    job.status = Status::Queued;
    job.cancelling = false;
    job.log.push("Retry requested; starting a new attempt".into());
    job.saved.clear();
    job.fallback_saved.clear();
    // A downloader's retry keeps what the resolver found, as other ways to get the track.
    if job.extension.manifest.kind == Kind::Resolver {
        job.links.clear();
    }
    job.choices.clear();
    job.staging = None;
    job.progress = None;
    job.stage = None;
    job.finished = None;
    job.quality = None;
    job.lyrics_outcome = None;

}
