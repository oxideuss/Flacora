//! Durable work list. Runtime process handles and extension credentials stay out of snapshots.

use crate::{app::{App, Msg}, extensions::Manifest, jobs::{self, Job, Status}, services,
    store::{self, Installed, Paths}};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs::{self, File}, hash::{Hash, Hasher}, path::PathBuf};

const VERSION: u32 = 1;
const MAX_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Default, Serialize, Deserialize)]
pub struct Snapshot {
    version: u32,
    revision: u64,
    paused: bool,
    #[serde(default)]
    start: Option<u64>,
    #[serde(default)]
    after: crate::automation::After,
    next_id: u64,
    jobs: Vec<StoredJob>,
    #[serde(default)]
    cooldowns: BTreeMap<String, u64>,
}

#[derive(Serialize, Deserialize)]
struct StoredChoice {
    service: String,
    url: String,
    downloader: String,
    downloader_name: String,
}

#[derive(Serialize, Deserialize)]
struct StoredJob {
    id: u64,
    original_url: String,
    batch_id: u64,
    url: String,
    lookup_file: Option<PathBuf>,
    manifest: Manifest,
    options: BTreeMap<String, String>,
    options_need_review: bool,
    #[serde(default)]
    control: crate::workflow::Control,
    output: PathBuf,
    layout: crate::output::Layout,
    auto_tag: bool,
    #[serde(default)]
    lyrics: crate::lyrics::Preferences,
    #[serde(default)]
    lyrics_outcome: Option<crate::lyrics::Outcome>,
    #[serde(default)]
    finishing: crate::finishing::Preferences,
    status: Status,
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    quality: Option<String>,
    cover: Option<String>,
    log: Vec<String>,
    saved: Vec<String>,
    #[serde(default)]
    staging_path: Option<PathBuf>,
    finished: Option<u64>,
    links: Vec<(String, String)>,
    choices: Vec<StoredChoice>,
    service: Option<String>,
    batch_service: Option<String>,
    resolved: Option<(String, Option<String>)>,
}

pub struct Loaded {
    pub snapshot: Snapshot,
    pub lease: File,
    pub recovered_backup: bool,
}

fn decode(bytes: &[u8]) -> Result<Snapshot, String> {
    let snapshot: Snapshot = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    if snapshot.version != VERSION {
        return Err("This queue format is not supported by this app version".into());
    }
    Ok(snapshot)
}

fn read(path: &std::path::Path) -> Result<Snapshot, String> {
    if fs::metadata(path).map_err(|error| error.to_string())?.len() > MAX_BYTES {
        return Err("The queue file exceeds the recovery size limit".into());
    }
    decode(&fs::read(path).map_err(|error| error.to_string())?)
}

pub fn load(paths: &Paths) -> Result<Loaded, String> {
    fs::create_dir_all(&paths.root).map_err(|error| error.to_string())?;
    let lease = fs::OpenOptions::new().create(true).truncate(false).read(true).write(true)
        .open(paths.root.join(".queue.lock")).map_err(|error| error.to_string())?;
    lease.try_lock().map_err(|error| format!("Could not lock the queue; another window may be using it: {error}"))?;
    let path = paths.queue();
    if !path.exists() {
        return Ok(Loaded { snapshot: Snapshot { version: VERSION, next_id: 1, ..Snapshot::default() }, lease, recovered_backup: false });
    }
    match read(&path) {
        Ok(snapshot) => Ok(Loaded { snapshot, lease, recovered_backup: false }),
        Err(error) => {
            let snapshot = read(&paths.root.join("queue.json.bak")).map_err(|_| error)?;
            store::backup_corrupt(&path);
            Ok(Loaded { snapshot, lease, recovered_backup: true })
        }
    }
}

fn snapshot(app: &App) -> Snapshot {
    let jobs = app.jobs.iter().map(|job| {
        let mut manifest = job.extension.manifest.clone();
        manifest.env.clear();
        for option in &mut manifest.options { option.args.clear(); }
        manifest.executable.clear();
        manifest.sha256=None;
        manifest.changelog.clear();
        manifest.status.clear();
        manifest.resume_args.clear();
        manifest.status_url = None;
        manifest.args = vec![if manifest.kind.is_lookup() { "{file}" } else { "{url}" }.into()];
        StoredJob {
            id: job.id, original_url: job.original_url.clone(), batch_id: job.batch_id,
            url: job.url.clone(), lookup_file: job.lookup_file.clone(), manifest,
            options: if job.option_values.is_empty() { jobs::option_values(&job.extension.manifest, &job.picks) } else { job.option_values.clone() },
            options_need_review: job.options_need_review,
            control: job.control.clone(),
            output: job.output.clone(), layout: job.layout.clone(), auto_tag: job.auto_tag,
            lyrics: job.lyrics.clone(), lyrics_outcome: job.lyrics_outcome,
            finishing: job.finishing.clone(),
            status: if job.cancelling { Status::Cancelled } else { job.status.clone() },
            title: job.title.clone(), artist: job.artist.clone(), album: job.album.clone(),
            quality: job.quality.clone(), cover: job.cover.clone(),
            log: job.log.iter().rev().take(100).collect::<Vec<_>>().into_iter().rev()
                .map(|line| line.chars().take(1024).collect()).collect(),
            saved: job.saved.clone(), finished: job.finished, links: job.links.clone(),
            staging_path: job.staging.as_ref().map(|directory| directory.path().to_owned())
                .or_else(|| job.control.recovery.as_ref().and_then(|recovery| recovery.directory.clone()))
                .or_else(|| job.control.checkpoint.as_ref().map(|point|point.directory.clone())),
            choices: job.choices.iter().map(|choice| StoredChoice { service: choice.service.key.into(), url: choice.url.clone(),
                downloader: choice.downloader.clone(), downloader_name: choice.downloader_name.clone() }).collect(),
            service: job.service.map(|service| service.key.into()),
            batch_service: job.batch_service.map(|service| service.key.into()),
            resolved: job.resolved.as_ref().map(|(name, service)| (name.clone(), service.map(|service| service.key.into()))),
        }
    }).collect();
    Snapshot { version: VERSION, revision: 0, paused: app.queue_paused, start:app.automation.start,after:app.automation.after,next_id: app.next_job, jobs, cooldowns: app.provider_cooldowns.clone() }
}

pub fn save(paths: &Paths, bytes: &[u8]) -> Result<(), String> {
    if bytes.len() as u64 > MAX_BYTES { return Err("The queue is too large to save".into()); }
    let incoming = decode(bytes)?;
    store::with_lock(paths, || {
        let path = paths.queue();
        if let Ok(current) = read(&path) {
            if current.revision > incoming.revision { return Ok(()); }
            let old = fs::read(&path).map_err(|error| error.to_string())?;
            store::write_atomic(&paths.root.join("queue.json.bak"), &old)?;
        }
        store::write_atomic(&path, bytes)
    })
}

impl App {
    pub(crate) fn restore_queue(&mut self, loaded: Loaded) {
        let snapshot = loaded.snapshot;
        self.queue_revision = snapshot.revision;
        self.provider_cooldowns = snapshot.cooldowns;
        self.queue_lease = Some(loaded.lease);
        self.queue_error = None;
        let mut seen = std::collections::BTreeSet::new();
        for stored in snapshot.jobs {
            let id = stored.manifest.id.clone();
            let previous_name=stored.manifest.name.clone();
            if stored.id == 0 || !seen.insert(stored.id) || id.is_empty() || id.len() > 48
                || !id.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')) { continue; }
            let extension = self.installed.iter().find(|item| item.manifest.id == id || item.manifest.replaces(&id)).cloned()
                .unwrap_or_else(|| Installed { dir: self.paths.extension(&id), manifest: stored.manifest });
            let picks = jobs::align_options(&extension.manifest, &stored.options).unwrap_or_default();
            let service = stored.service.as_deref().and_then(services::by_name);
            let mut job = Job::queued(stored.id, stored.url, service, extension, picks, &self.settings);
            job.original_url = stored.original_url;
            job.batch_id = stored.batch_id;
            job.option_values = stored.options;
            job.options_need_review = stored.options_need_review;
            job.control = stored.control;
            job.lookup_file = stored.lookup_file;
            job.output = stored.output;
            job.layout = stored.layout;
            job.auto_tag = stored.auto_tag;
            job.lyrics = stored.lyrics;
            job.lyrics_outcome = stored.lyrics_outcome;
            job.finishing = stored.finishing;
            job.status = if stored.status == Status::Running { Status::Interrupted } else { stored.status };
            if job.status == Status::Interrupted { crate::workflow::finish_attempt(&mut job, "interrupted", None); }
            job.title = stored.title; job.artist = stored.artist; job.album = stored.album;
            job.quality = stored.quality; job.cover = stored.cover; job.log = stored.log;
            job.saved = stored.saved; job.finished = stored.finished; job.links = stored.links;
            if job.extension.manifest.kind == crate::extensions::Kind::Downloader && job.status != Status::Cancelled {
                let already_recorded = self.history.iter().any(|entry| job.main_file().is_some_and(|file| entry.files.iter().any(|existing| existing == file)));
                if (job.status == Status::Interrupted || job.status == Status::Done && !already_recorded
                    || matches!(job.status, Status::Failed(_)) && job.control.failure.as_ref().is_some_and(|failure| failure.code == "storage"))
                    && let Some(files) = crate::recovery::read_receipt(&self.paths, job.id, job.control.generation, &job.original_url) {
                    job.control.recovery = Some(crate::recovery::SavedOutput { directory: None, source_output: job.output.clone(), files });
                } else if job.status == Status::Interrupted && job.control.recovery.is_none() && !job.saved.is_empty() {
                    job.control.recovery = Some(crate::recovery::SavedOutput { directory: stored.staging_path, source_output: job.output.clone(), files: job.saved.clone() });
                }
            }
            job.batch_service = stored.batch_service.as_deref().and_then(services::by_name);
            job.resolved = stored.resolved.map(|(name, service)| (name, service.as_deref().and_then(services::by_name)));
            job.links.retain(|(service, url)| !services::is_excluded_service(service) && crate::protocol::https_url(url).is_some());
            let live=job.extension.clone();
            if live.manifest.replaces(&id) {
                job.extension.manifest.id=id;
                job.extension.manifest.name=previous_name;
            }
            for installed in &self.installed {crate::migration::job(&mut job,installed);}
            job.choices = self.download_choices(&job.links);
            self.jobs.push(job);
        }
        self.next_job = snapshot.next_id.max(self.jobs.iter().map(|job| job.id.saturating_add(1)).max().unwrap_or(1)).max(1);
        let unfinished = self.jobs.iter().any(|job| !job.is_lookup() && !matches!(job.status, Status::Done | Status::Cancelled | Status::Failed(_)));
        self.automation.start=snapshot.start;
        self.automation.after=snapshot.after;
        let auto=self.settings.resume_queue_on_start || snapshot.start.is_some();
        self.queue_paused = snapshot.paused || (unfinished && !auto);
        for job in &mut self.jobs {
            if auto && (!snapshot.paused || job.is_lookup()) {
                if job.status == Status::Interrupted && job.control.recovery.is_none() { job.status = Status::Queued; }
            } else if job.is_lookup() && matches!(job.status, Status::Queued | Status::WaitingRetry) {
                // The pause does not hold lookups back, so these wait for a retry instead.
                job.status = Status::Interrupted;
            }
        }
        // A failed lookup is shown on its track, so one whose track is gone has nowhere to appear.
        if !self.history.is_empty() && self.jobs.iter().any(Job::is_lookup) {
            let tracks: std::collections::HashSet<PathBuf> = self.history.iter()
                .filter_map(|entry| std::path::absolute(entry.flac_file()?).ok()).collect();
            self.jobs.retain(|job| job.control.recovery.is_some() || job.lookup_file.as_ref().is_none_or(|file| tracks.contains(file)));
        }
        self.restore_finishing();
        if loaded.recovered_backup { self.warn("Recovered the queue from its last-good backup."); }
        let recover: Vec<u64> = self.jobs.iter().filter(|job| job.status != Status::Cancelled && job.control.recovery.is_some()
            && (job.status == Status::Interrupted || job.status == Status::Done
                || job.control.failure.as_ref().is_some_and(|failure| failure.code == "storage")))
            .map(|job| job.id).collect();
        for id in recover { self.recover_completed_output(id); }
        self.checkpoint_queue();
    }

    pub(crate) fn checkpoint_queue(&mut self) {
        if self.link.is_none() || self.queue_lease.is_none() || self.queue_saving || self.queue_error.is_some() { return; }
        let mut snapshot = snapshot(self);
        let Ok(bytes) = serde_json::to_vec(&snapshot) else { return };
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut hasher);
        let fingerprint = hasher.finish();
        if self.queue_fingerprint == Some(fingerprint) { return; }
        self.queue_revision = self.queue_revision.saturating_add(1);
        snapshot.revision = self.queue_revision;
        let Ok(bytes) = serde_json::to_vec(&snapshot) else { return };
        self.queue_saving = true;
        let paths = self.paths.clone();
        self.background(move || Msg::QueueSaved(fingerprint, save(&paths, &bytes)));
    }

    pub(crate) fn flush_queue(&mut self) { let _ = self.save_queue_before_exit(); }

    pub(crate) fn save_queue_before_exit(&mut self) -> Result<(), String> {
        if self.queue_lease.is_none() { return if self.jobs.is_empty() { Ok(()) } else { Err("The queue storage is unavailable. Restore storage before saving and exiting.".into()) }; }
        for job in &mut self.jobs {
            if !job.cancelling && !job.saved.is_empty() && job.extension.manifest.kind == crate::extensions::Kind::Downloader {
                let directory=job.staging.take().map(tempfile::TempDir::keep)
                    .or_else(||job.control.checkpoint.as_ref().map(|point|point.directory.clone()));
                if let Some(directory)=directory {
                    job.control.recovery=Some(crate::recovery::SavedOutput{directory:Some(directory),source_output:job.output.clone(),files:job.saved.clone()});
                }
            } else if job.control.checkpoint.is_some() && let Some(directory)=job.staging.take() {let _=directory.keep();}
        }
        let mut snapshot = snapshot(self);
        self.queue_revision = self.queue_revision.saturating_add(1);
        snapshot.revision = self.queue_revision;
        let bytes = serde_json::to_vec(&snapshot).map_err(|error| error.to_string())?;
        save(&self.paths, &bytes)
    }

    pub fn retry_queue_recovery(&mut self) {
        if self.link.is_none() || self.queue_loading { return; }
        if self.queue_lease.is_some() {
            self.queue_error = None;
            self.queue_fingerprint = None;
            self.checkpoint_queue();
            return;
        }
        self.queue_loading = true;
        let paths = self.paths.clone();
        self.background(move || Msg::QueueLoaded(load(&paths)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn option_order_changes_preserve_values_and_removed_values_need_a_decision() {
        let mut manifest = crate::fixtures::manifest("nereus");
        let values = jobs::option_values(&manifest, &[1, 0]);
        manifest.options[0].choices.reverse();
        let aligned = jobs::align_options(&manifest, &values).unwrap();
        assert_eq!(manifest.options[0].choices[aligned[0]].value, values[&manifest.options[0].key]);
        manifest.options[0].choices.clear();
        assert!(jobs::align_options(&manifest, &values).is_err());
    }

    #[test]
    fn snapshots_exclude_execution_paths_and_environment_credentials() {
        let mut app = crate::fixtures::app();
        crate::fixtures::job(&mut app, "nereus", "https://tidal.com/track/1", Status::Queued);
        app.jobs[0].extension.manifest.env.insert("SECRET".into(), "private-test-value".into());
        let data = serde_json::to_string(&snapshot(&app)).unwrap();
        assert!(!data.contains("private-test-value"));
        assert!(snapshot(&app).jobs[0].manifest.executable.is_empty());
    }

    #[test]
    fn scheduled_work_keeps_its_explicit_start_and_completion_action() {
        let temp = tempfile::tempdir().unwrap();
        let paths = Paths {root: temp.path().to_owned()};
        let mut app = crate::fixtures::app();
        let start = jobs::now() + 3600;
        app.automation.start = Some(start);
        app.automation.after = crate::automation::After::Notify;
        crate::fixtures::job(&mut app,"nereus","https://tidal.com/track/1",Status::Queued);
        save(&paths,&serde_json::to_vec(&snapshot(&app)).unwrap()).unwrap();
        let mut restored = crate::fixtures::app();
        restored.paths = paths.clone();
        restored.restore_queue(load(&paths).unwrap());
        assert_eq!(restored.automation.start,Some(start));
        assert_eq!(restored.automation.after,crate::automation::After::Notify);
        assert!(!restored.queue_paused);
        assert_eq!(restored.jobs[0].status,Status::Queued);
    }

    #[test]
    fn only_one_window_can_own_the_work_list() {
        let temp = tempfile::tempdir().unwrap(); let paths = Paths { root: temp.path().into() };
        let first = load(&paths).unwrap();
        assert!(load(&paths).is_err());
        drop(first);
        assert!(load(&paths).is_ok());
    }

    #[test]
    fn startup_opt_in_restarts_interrupted_work_but_keeps_cancellation() {
        let temp = tempfile::tempdir().unwrap(); let paths = Paths { root: temp.path().into() };
        let mut app = crate::fixtures::app();
        crate::fixtures::job(&mut app, "nereus", "https://tidal.com/track/1", Status::Running);
        crate::fixtures::job(&mut app, "nereus", "https://tidal.com/track/2", Status::Cancelled);
        let bytes = serde_json::to_vec(&snapshot(&app)).unwrap();
        save(&paths, &bytes).unwrap();
        let mut restored = crate::fixtures::app(); restored.paths = paths.clone();
        restored.settings.resume_queue_on_start = true;
        restored.restore_queue(load(&paths).unwrap());
        assert_eq!(restored.jobs[0].status, Status::Queued);
        assert_eq!(restored.jobs[1].status, Status::Cancelled);
        assert!(!restored.queue_paused);
    }

    #[test]
    fn restored_lookups_wait_for_a_retry_without_pausing_downloads() {
        for resume in [false, true] {
            let temp = tempfile::tempdir().unwrap(); let paths = Paths { root: temp.path().into() };
            let mut app = crate::fixtures::app();
            crate::fixtures::job(&mut app, "lrclib", "https://tidal.com/track/1", Status::Queued);
            app.jobs[0].lookup_file = Some("C:/Music/Golden.flac".into());
            save(&paths, &serde_json::to_vec(&snapshot(&app)).unwrap()).unwrap();
            let mut restored = crate::fixtures::app(); restored.paths = paths.clone();
            restored.history[0].files = vec!["C:/Music/Golden.flac".into()];
            restored.settings.resume_queue_on_start = resume;
            restored.restore_queue(load(&paths).unwrap());
            assert_eq!(restored.jobs[0].status, if resume { Status::Queued } else { Status::Interrupted });
            assert!(!restored.queue_paused);

            drop(restored);
            let mut without_track = crate::fixtures::app(); without_track.paths = paths.clone();
            without_track.history[0].files = vec!["C:/Music/Other.flac".into()];
            without_track.restore_queue(load(&paths).unwrap());
            assert!(without_track.jobs.is_empty(), "a lookup whose track left the Library is dropped");
        }
    }

    #[test]
    fn recovery_keeps_failed_choices_sources_and_stable_quality_values() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = crate::fixtures::app();
        app.paths = Paths { root: temp.path().into() };
        let first = crate::fixtures::job(&mut app, "nereus", "https://tidal.com/track/1", Status::Running);
        app.jobs[0].original_url = "https://open.spotify.com/track/original".into();
        app.jobs[0].lyrics = crate::lyrics::Preferences { provider: Some("lrclib".into()), embed: true };
        crate::fixtures::job(&mut app, "apollo", "https://open.qobuz.com/track/2", Status::Failed("Service unavailable".into()));
        crate::fixtures::job(&mut app, "odesli", "https://open.spotify.com/track/3", Status::Choosing);
        let mut stored = snapshot(&app); stored.revision = 4;
        save(&app.paths, &serde_json::to_vec(&stored).unwrap()).unwrap();
        let loaded = load(&app.paths).unwrap();
        let mut restored = crate::fixtures::app(); restored.paths = app.paths.clone();
        restored.restore_queue(loaded);
        assert!(restored.queue_paused);
        assert_eq!(restored.jobs[0].id, first);
        assert_eq!(restored.jobs[0].status, Status::Interrupted);
        assert_eq!(restored.jobs[0].original_url, "https://open.spotify.com/track/original");
        assert_eq!(restored.jobs[0].lyrics, app.jobs[0].lyrics);
        assert!(matches!(restored.jobs[1].status, Status::Failed(_)));
        assert_eq!(restored.jobs[2].status, Status::Choosing);
        assert!(restored.jobs.iter().all(|job| job.handle.is_none()));
        assert!(restored.next_job > restored.jobs.last().unwrap().id);
    }

    #[test]
    fn backup_recovers_corruption_and_older_writers_cannot_overwrite_new_state() {
        let temp = tempfile::tempdir().unwrap(); let paths = Paths { root: temp.path().into() };
        let mut snapshot = snapshot(&crate::fixtures::app()); snapshot.revision = 1;
        save(&paths, &serde_json::to_vec(&snapshot).unwrap()).unwrap();
        snapshot.revision = 3; snapshot.paused = true;
        save(&paths, &serde_json::to_vec(&snapshot).unwrap()).unwrap();
        snapshot.revision = 2; snapshot.paused = false;
        save(&paths, &serde_json::to_vec(&snapshot).unwrap()).unwrap();
        assert_eq!(read(&paths.queue()).unwrap().revision, 3);
        fs::write(paths.queue(), b"broken").unwrap();
        let loaded = load(&paths).unwrap();
        assert!(loaded.recovered_backup);
        assert_eq!(loaded.snapshot.revision, 1);
    }
    #[test]
    fn exiting_keeps_a_checkpoint_and_completed_audio_in_owned_staging() {
        let temp=tempfile::tempdir().unwrap();let paths=Paths{root:temp.path().join("home")};
        let mut app=crate::fixtures::app();app.paths=paths.clone();app.queue_lease=Some(load(&paths).unwrap().lease);
        crate::fixtures::job(&mut app,"nereus","https://tidal.com/track/1",Status::Running);
        let job=&mut app.jobs[0];job.output=temp.path().join("output");fs::create_dir_all(&job.output).unwrap();
        job.staging=job.layout.staging(&job.output).unwrap();job.extension.manifest.resume_args=vec!["--resume".into(),"{checkpoint}".into()];
        let audio=job.staging.as_ref().unwrap().path().join("track.flac");fs::write(&audio,include_bytes!("fixtures/flac-checker-test.flac")).unwrap();
        crate::resume::accept(job,"durable-token".into());job.saved=vec![audio.to_string_lossy().into_owned()];
        app.save_queue_before_exit().unwrap();
        let stored=read(&paths.queue()).unwrap();
        assert_eq!(stored.jobs[0].control.checkpoint.as_ref().unwrap().token,"durable-token");
        assert!(stored.jobs[0].control.recovery.as_ref().unwrap().directory.is_some());
        assert_eq!(stored.jobs[0].staging_path.as_deref(),audio.parent());assert!(audio.exists());
    }

    #[test]
    fn startup_migrates_saved_jobs_and_settings_to_the_installed_canonical_identity() {
        let temp=tempfile::tempdir().unwrap();let paths=Paths{root:temp.path().into()};
        let mut old=crate::fixtures::app();old.paths=paths.clone();
        crate::fixtures::job(&mut old,"hera","https://tidal.com/track/1",Status::Failed("Previous Downloader is offline".into()));
        old.jobs[0].extension.manifest.id="previous-downloader".into();old.jobs[0].extension.manifest.name="Previous Downloader".into();
        crate::workflow::begin_attempt(&mut old.jobs[0]);crate::workflow::finish_attempt(&mut old.jobs[0],"failed",Some("previous-downloader is offline"));
        old.settings.preferred.insert("tidal".into(),"previous-downloader".into());old.settings.options.insert("previous-downloader/quality".into(),"hires".into());
        old.provider_cooldowns.insert("previous-downloader".into(),jobs::now()+60);old.history[0].extension="Previous Downloader".into();
        save(&paths,&serde_json::to_vec(&snapshot(&old)).unwrap()).unwrap();
        let mut installed=crate::fixtures::installed("hera");installed.manifest.legacy_fingerprints=vec![crate::extensions::identity_fingerprint("previous-downloader"),crate::extensions::identity_fingerprint("Previous Downloader")];
        let mut restored=crate::fixtures::app();restored.paths=paths.clone();
        let db = crate::library::load(&paths).unwrap().0;
        restored.apply(Msg::Loaded{installed:vec![installed],settings:Box::new(old.settings.clone()),history:Ok((db,old.history.clone())),queue:load(&paths)});
        assert_eq!(restored.jobs[0].extension.manifest.id,"hera");assert!(matches!(restored.jobs[0].status,Status::Failed(_)));
        assert_eq!(restored.jobs[0].control.attempts[0].extension_id,"hera");assert_eq!(restored.settings.preferred["tidal"],"hera");
        assert_eq!(restored.settings.options["hera/quality"],"hires");assert_eq!(restored.history[0].extension,"Hera");
        assert!(restored.provider_cooldowns.contains_key("hera"));
        assert!(!serde_json::to_string(&snapshot(&restored)).unwrap().contains("previous-downloader"));
    }

}
