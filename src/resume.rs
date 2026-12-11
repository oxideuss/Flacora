//! Checkpoints are opaque extension state, bound to one transfer and owned staging folder.
use crate::{extensions::Manifest, jobs::Job};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Checkpoint {
    pub token: String,
    pub directory: PathBuf,
    pub output: PathBuf,
    pub extension: String,
    pub version: String,
    pub url: String,
    pub options: BTreeMap<String, String>,
}

pub fn accept(job: &mut Job, token: String) {
    if !job.extension.manifest.resume_args.iter().any(|arg| arg == "{checkpoint}") { return; }
    let Some(directory) = job.staging.as_ref().map(|stage| stage.path().to_owned()).or_else(|| available(job,&job.extension.manifest).map(|point|point.directory)) else { return };
    job.control.checkpoint = Some(Checkpoint { token, directory, output:job.output.clone(), extension:job.extension.manifest.id.clone(),
        version:job.extension.manifest.version.clone(),url:job.url.clone(),options:job.option_values.clone() });
}

pub fn available(job: &Job, manifest: &Manifest) -> Option<Checkpoint> {
    let point = job.control.checkpoint.as_ref()?;
    if !manifest.resume_args.iter().any(|arg| arg == "{checkpoint}") || point.extension != manifest.id || point.version != manifest.version
        || point.url != job.url || point.options != job.option_values || point.output != job.output { return None; }
    let directory=point.directory.canonicalize().ok()?;
    let output=point.output.canonicalize().ok()?;
    (directory.is_dir() && directory.parent()==Some(output.as_path())
        && directory.file_name()?.to_str()?.starts_with(".flacora-")).then(|| point.clone())
}

pub fn args(manifest: &Manifest, point: &Checkpoint) -> Vec<String> {
    manifest.resume_args.iter().map(|arg| if arg=="{checkpoint}" {point.token.clone()} else {arg.clone()}).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_declared_matching_transfers_can_reuse_an_owned_checkpoint() {
        let temp=tempfile::tempdir().unwrap();
        let mut app=crate::fixtures::app();crate::fixtures::job(&mut app,"nereus","https://tidal.com/track/1",crate::jobs::Status::Running);
        let job=&mut app.jobs[0];job.output=temp.path().into();
        job.staging=job.layout.staging(&job.output).unwrap();
        accept(job,"opaque {url}".into());assert!(job.control.checkpoint.is_none());
        job.extension.manifest.resume_args=vec!["--resume".into(),"{checkpoint}".into()];
        accept(job,"opaque {url}".into());
        let point=available(job,&job.extension.manifest).unwrap();
        assert_eq!(args(&job.extension.manifest,&point),["--resume","opaque {url}"]);
        let mut updated=job.extension.manifest.clone();updated.version.push_str(".1");assert!(available(job,&updated).is_none());
        job.url="https://tidal.com/track/2".into();assert!(available(job,&job.extension.manifest).is_none());
        job.url=point.url;job.control.checkpoint.as_mut().unwrap().directory=temp.path().to_owned();assert!(available(job,&job.extension.manifest).is_none());
        let id=job.id;job.status=crate::jobs::Status::Failed("Expired checkpoint".into());app.restart_transfer(id);
        assert!(app.jobs[0].control.checkpoint.is_none());assert_eq!(app.jobs[0].status,crate::jobs::Status::Queued);
    }
}
