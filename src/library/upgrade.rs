//! Confirmed replacement using a verified higher-resolution local copy.
use super::{Entry, Paths, collection::inspect};
use crate::app::{App, Msg};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone)]
pub struct Upgrade {
    pub target: String,
    pub source: String,
}
impl Upgrade {
    pub fn backup(&self) -> PathBuf {
        PathBuf::from(format!("{}.bak", self.target))
    }
}

fn copy(original: &Path, folder: &Path) -> io::Result<tempfile::NamedTempFile> {
    let mut temp = tempfile::NamedTempFile::new_in(folder)?;
    io::copy(&mut fs::File::open(original)?, &mut temp)?;
    temp.as_file().sync_all()?;
    Ok(temp)
}

fn run(paths: &Paths, plan: &Upgrade) -> Result<Box<Entry>, String> {
    let target = Path::new(&plan.target);
    let source = Path::new(&plan.source);
    let folder = target.parent().ok_or("Missing parent folder")?;
    let metadata = fs::symlink_metadata(target).map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.permissions().readonly() {
        return Err("Choose a writable, regular FLAC file.".into());
    }
    let current = inspect(paths, target)?;
    let mut updated = inspect(paths, source)?;
    if current.audio.bits != 16 || updated.audio.bits < 24 || !current.same_recording(&updated) {
        return Err("The files no longer match the selected upgrade.".into());
    }
    let prepared = copy(source, folder).map_err(|e| e.to_string())?;
    updated.verification = Some(crate::flac_checker::verify_complete(prepared.path())?.summary());
    let backup = copy(target, folder).map_err(|e| e.to_string())?;
    let after = fs::symlink_metadata(target).map_err(|e| e.to_string())?;
    if !after.is_file()
        || after.len() != metadata.len()
        || after.modified().ok() != metadata.modified().ok()
    {
        return Err("The original file changed during verification.".into());
    }
    backup
        .persist_noclobber(plan.backup())
        .map_err(|e| format!("Cannot save the original .bak file: {}", e.error))?;
    prepared
        .as_file()
        .set_permissions(metadata.permissions())
        .map_err(|e| e.to_string())?;
    prepared.persist(target).map_err(|e| e.error.to_string())?;
    updated.files = vec![plan.target.clone()];
    Ok(Box::new(updated))
}

impl App {
    pub fn upgrade_picks(
        &self,
        item: &crate::store::Installed,
        service: Option<&str>,
    ) -> Option<Vec<usize>> {
        use crate::extensions::AudioQuality;
        let manifest = &item.manifest;
        let mut picks = Vec::new();
        for option in &manifest.options {
            let pick = if option.choices.iter().any(|c| c.audio_quality.is_some()) {
                option.choices.iter().position(|c| {
                    c.audio_quality == Some(AudioQuality::Hires) && !c.allow_lower_quality
                })?
            } else if option.choices.iter().any(|c| c.allow_lower_quality) {
                option.choices.iter().position(|c| !c.allow_lower_quality)?
            } else {
                self.pick_index(&manifest.id, option)
            };
            picks.push(pick);
        }
        (manifest.requested_audio_quality(&picks, service) == (Some(AudioQuality::Hires), false))
            .then_some(picks)
    }

    pub fn request_upgrade(&mut self, index: usize, id: &str) {
        if self.wait_for_import() {
            return;
        }
        let Some(entry) = self.history.get(index).filter(|e| e.audio.bits == 16) else {
            return;
        };
        let Some(host) = crate::extensions::url_host(&entry.url) else {
            return;
        };
        if self.active_download_duplicate(&entry.url) {
            self.warn("This track is already in the queue.");
            return;
        }
        let service = self.detect_service(&host);
        let Some(provider) = self
            .candidates_for(&host)
            .into_iter()
            .find(|i| i.manifest.id == id)
        else {
            return;
        };
        let Some(picks) = self.upgrade_picks(provider, service.map(|s| s.name)) else {
            return;
        };
        let mut job = crate::jobs::Job::queued(
            self.next_job,
            entry.url.clone(),
            service,
            provider.clone(),
            picks,
            &self.settings,
        );
        job.title = Some(entry.title.clone());
        job.artist = Some(entry.artist.clone());
        job.control.recording.isrc =
            (!entry.audio.isrc.is_empty()).then(|| entry.audio.isrc.clone());
        job.control.recording.duration_ms =
            (entry.audio.duration_ms > 0).then_some(entry.audio.duration_ms);
        self.next_job += 1;
        self.jobs.push(job);
        self.page = crate::app::Page::Downloads;
        self.success("Requested a separate 24-bit copy. Compare it in Track Details before replacing the original.");
        self.pump();
    }

    pub fn confirm_upgrade(&mut self) {
        let Some(plan) = self.browse.upgrade.take() else {
            return;
        };
        if self
            .jobs
            .iter()
            .any(|j| j.is_running() && j.lookup_file.as_deref() == Some(Path::new(&plan.target)))
            || !self.pending_writes.insert(plan.target.clone().into())
        {
            self.warn("The file is busy. Wait for the current operation to finish.");
            return;
        }
        let paths = self.paths.clone();
        self.background(move || Msg::Upgraded(plan.target.clone(), run(&paths, &plan)));
    }

    pub fn finish_upgrade(&mut self, target: String, result: Result<Box<Entry>, String>) {
        self.pending_writes.remove(Path::new(&target));
        match result {
            Err(e) => self.error(format!("Could not upgrade: {e}")),
            Ok(updated) => {
                if let Some(e) = self
                    .history
                    .iter_mut()
                    .find(|e| e.flac_file() == Some(&target))
                {
                    let old = std::mem::replace(e, *updated);
                    e.date = old.date;
                    e.url = old.url;
                    e.source_url = old.source_url;
                    e.service = old.service;
                    e.favorite = old.favorite;
                    e.extension = old.extension;
                    e.files = old.files;
                }
                self.refresh_track_specs(target);
                self.save_history();
                self.refresh_library_files();
                self.success("Upgraded the FLAC. The original is saved alongside it as .flac.bak.");
            }
        }
        self.pump();
    }
}
