//! Manifest-owned identity changes preserve local state without provider tables in the GUI.
use crate::{app::App, extensions::Manifest, jobs::Job, store::{Installed,Paths}};
use std::{collections::BTreeSet,fs,path::PathBuf};

pub struct InstallMigration {
    moved: Vec<(PathBuf,PathBuf)>,
    archives: Vec<PathBuf>,
    committed: bool,
}

impl InstallMigration {
    pub fn stage(paths:&Paths,manifest:&Manifest) -> Result<Self,String> {
        let mut migration=Self{moved:Vec::new(),archives:Vec::new(),committed:false};
        let mut aliases=BTreeSet::new();
        let root=paths.root.canonicalize().map_err(|error|error.to_string())?;
        for base in [paths.extensions(),paths.root.join("data")] {
            if base.exists() && (fs::symlink_metadata(&base).map_err(|error|error.to_string())?.file_type().is_symlink()
                || base.canonicalize().map_err(|error|error.to_string())?.parent()!=Some(root.as_path())) {return Err("Extension migration requires local installation and data folders.".into());}
            for entry in fs::read_dir(&base).into_iter().flatten().flatten() {
                let id=entry.file_name().to_string_lossy().into_owned();
                if manifest.replaces(&id) && crate::extensions::valid_id(&id).is_ok() {aliases.insert(id);}
            }
        }
        let stamp=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|error|error.to_string())?.as_nanos();
        for (index,id) in aliases.iter().enumerate() {
            let source=paths.extension(id);
            if source.exists() {
                if source.join("extension.json").is_file() {
                    let target=paths.extensions().join(format!(".superseded-{}-{stamp}-{index}",manifest.id));
                    migration.move_directory(source,target,paths.extensions())?;
                    migration.archives.push(migration.moved.last().unwrap().1.clone());
                } else { return Err("A previous extension folder has no manifest; move it aside before installing.".into()); }
            }
            let source=paths.data(id);
            if source.exists() {
                let destination=paths.data(&manifest.id);
                let target=if destination.exists() {destination.join(format!("recovered-{stamp}-{index}"))} else {destination};
                migration.move_directory(source,target,paths.root.join("data"))?;
            }
        }
        Ok(migration)
    }

    fn move_directory(&mut self,source:PathBuf,target:PathBuf,base:PathBuf) -> Result<(),String> {
        let base=base.canonicalize().map_err(|error|error.to_string())?;
        let metadata=fs::symlink_metadata(&source).map_err(|error|error.to_string())?;
        let resolved=source.canonicalize().map_err(|error|error.to_string())?;
        let parent=target.parent().ok_or("Invalid migration destination")?.canonicalize().map_err(|error|error.to_string())?;
        if !metadata.file_type().is_dir() || metadata.file_type().is_symlink() || resolved.parent()!=Some(base.as_path())
            || !parent.starts_with(&base) || target.exists() {return Err("The previous extension data cannot be safely migrated.".into());}
        fs::rename(&source,&target).map_err(|error|format!("Could not migrate extension data: {error}"))?;
        self.moved.push((source,target));
        Ok(())
    }

    pub fn commit(mut self) {
        self.committed=true;
        for archive in &self.archives {let _=fs::remove_dir_all(archive);}
    }
}

impl Drop for InstallMigration {
    fn drop(&mut self) {
        if !self.committed {for (source,target) in self.moved.iter().rev() {let _=fs::rename(target,source);}}
    }
}

fn replace_identity(message:&str,old:&str,current:&str) -> String {
    if old.is_empty() {return message.into();}
    let mut result=String::new();let mut rest=message;let needle=old.to_ascii_lowercase();
    while let Some(index)=rest.to_ascii_lowercase().find(&needle) {
        result.push_str(&rest[..index]);result.push_str(current);rest=&rest[index+old.len()..];
    }
    result.push_str(rest);result
}

pub fn job(job:&mut Job,installed:&Installed) {
    let manifest=&installed.manifest;
    if manifest.replaces(&job.extension.manifest.id) {
        let old=job.extension.manifest.id.clone();
        let old_name=job.extension.manifest.name.clone();
        let rename=|value:&str|replace_identity(&replace_identity(value,&old,&manifest.name),&old_name,&manifest.name);
        job.log=job.log.iter().map(|line|rename(line)).collect();
        if let crate::jobs::Status::Failed(message)=&mut job.status {*message=rename(message);}
        if let Some(failure)=&mut job.control.failure {failure.message=rename(&failure.message);}
        job.extension=installed.clone();
        job.control.checkpoint=None;
    }
    for id in &mut job.control.tried {if manifest.replaces(id) {*id=manifest.id.clone();}}
    for attempt in &mut job.control.attempts {
        if manifest.replaces(&attempt.extension_id) {
            if let Some(error)=&mut attempt.error {*error=replace_identity(&replace_identity(error,&attempt.extension_id,&manifest.name),&attempt.extension_name,&manifest.name);}
            attempt.extension_id=manifest.id.clone();attempt.extension_name=manifest.name.clone();
        }
    }
    for choice in &mut job.choices {
        if manifest.replaces(&choice.downloader) {choice.downloader=manifest.id.clone();choice.downloader_name=manifest.name.clone();}
    }
    for (service,_) in &mut job.links {if manifest.replaces(service) {*service=manifest.name.clone();}}
}

impl App {
    pub(crate) fn migrate_extension_references(&mut self,installed:&Installed) {
        let manifest=&installed.manifest;
        if manifest.legacy_fingerprints.is_empty() && manifest.legacy_name_fingerprints.is_empty() {return;}
        let before=self.settings.clone();
        if self.settings.disabled.iter().any(|id|manifest.replaces(id)) {
            self.settings.disabled.retain(|id|!manifest.replaces(id));
            self.settings.disabled.insert(manifest.id.clone());
        }
        if self.settings.lyrics.provider.as_deref().is_some_and(|id|manifest.replaces(id)) {
            self.settings.lyrics.provider=Some(manifest.id.clone());
        }
        for id in self.settings.preferred.values_mut() {if manifest.replaces(id) {*id=manifest.id.clone();}}
        let previous=std::mem::take(&mut self.settings.options);
        for (key,value) in &previous {
            if let Some((id,option))=key.split_once('/') && manifest.replaces(id) {
                self.settings.options.entry(format!("{}/{option}",manifest.id)).or_insert_with(||value.clone());
            }
        }
        for (key,value) in previous {
            if key.split_once('/').is_none_or(|(id,_)|!manifest.replaces(id)) {self.settings.options.insert(key,value);}
        }
        let old:Vec<_>=self.provider_cooldowns.keys().filter(|id|manifest.replaces(id)).cloned().collect();
        for id in old {if let Some(deadline)=self.provider_cooldowns.remove(&id) {
            self.provider_cooldowns.entry(manifest.id.clone()).and_modify(|value|*value=(*value).max(deadline)).or_insert(deadline);
        }}
        for work in &mut self.jobs {job(work,installed);}
        let mut history_changed=false;
        for entry in &mut self.history {if manifest.renames_label(&entry.extension) {entry.extension=manifest.name.clone();history_changed=true;}}
        if before!=self.settings {self.save_settings();}
        if history_changed {self.save_history();}
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn identity_changes_keep_preferences_attempts_queue_choices_and_history() {
        let mut app=crate::fixtures::app();let mut replacement=crate::fixtures::installed("hera");
        replacement.manifest.legacy_fingerprints=vec![crate::extensions::identity_fingerprint("previous-downloader"),crate::extensions::identity_fingerprint("Previous Downloader")];
        crate::fixtures::job(&mut app,"hera","https://tidal.com/track/1",crate::jobs::Status::Interrupted);
        let work=&mut app.jobs[0];work.extension.manifest.id="previous-downloader".into();work.extension.manifest.name="Previous Downloader".into();
        crate::workflow::begin_attempt(work);let budget=work.control.auto_attempts;work.control.started_at=None;
        work.log.push("Previous Downloader: saved state".into());
        app.settings.preferred.insert("tidal".into(),"previous-downloader".into());
        app.settings.options.insert("previous-downloader/quality".into(),"hires".into());
        app.provider_cooldowns.insert("previous-downloader".into(),crate::jobs::now()+60);
        app.history[0].extension="Previous Downloader".into();
        app.migrate_extension_references(&replacement);
        assert_eq!(app.jobs[0].extension.manifest.id,"hera");assert_eq!(app.jobs[0].status,crate::jobs::Status::Interrupted);
        assert_eq!(app.jobs[0].control.auto_attempts,budget);assert_eq!(app.jobs[0].control.attempts[0].extension_id,"hera");
        assert_eq!(app.settings.preferred["tidal"],"hera");assert_eq!(app.settings.options["hera/quality"],"hires");
        assert!(!app.settings.options.contains_key("previous-downloader/quality"));assert!(!app.provider_cooldowns.contains_key("previous-downloader"));
        assert!(app.provider_cooldowns.contains_key("hera"));assert_eq!(app.history[0].extension,"Hera");
        assert!(app.jobs[0].log.iter().all(|line|!line.contains("Previous Downloader")));
    }
}
