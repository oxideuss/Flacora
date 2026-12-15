//! Recover completed audio and retry final placement without another transfer.

use crate::{app::{App, Msg}, jobs::{Status, validate_saved_files}, output::{Layout, TrackNames}, store::{self, Paths}};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedOutput {
    pub directory: Option<PathBuf>,
    pub source_output: PathBuf,
    pub files: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct Receipt { id: u64, generation: u64, original_url: String, files: Vec<String> }

pub fn write_receipt(paths: &Paths, id: u64, generation: u64, original_url: &str, files: &[String]) -> Result<(), String> {
    let receipt = Receipt { id, generation, original_url: original_url.into(), files: files.to_vec() };
    store::write_atomic(&paths.root.join("queue-receipts").join(format!("{id}.json")), &serde_json::to_vec(&receipt).map_err(|error| error.to_string())?)
}

pub fn read_receipt(paths: &Paths, id: u64, generation: u64, original_url: &str) -> Option<Vec<String>> {
    let path = paths.root.join("queue-receipts").join(format!("{id}.json"));
    if fs::metadata(&path).ok()?.len() > 1024 * 1024 { return None; }
    let receipt: Receipt = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    (receipt.id == id && receipt.generation == generation && receipt.original_url == original_url).then_some(receipt.files)
}

#[cfg(test)]
fn finalize(layout: Layout, output: &std::path::Path, recovery: &SavedOutput, names: TrackNames) -> Result<Vec<String>, crate::protocol::Failure> {
    finalize_checked(layout, output, recovery, names, None, &crate::protocol::Recording::default()).map(|(files,_)|files)
}

fn finalize_checked(layout: Layout, output: &std::path::Path, recovery: &SavedOutput, names: TrackNames,
    quality: Option<(crate::extensions::AudioQuality, bool)>, recording: &crate::protocol::Recording) -> Result<(Vec<String>,String), crate::protocol::Failure> {
    let base = recovery.directory.as_deref().unwrap_or(output);
    let invalid = |message| crate::protocol::Failure::new("invalid_output", message);
    let files = validate_saved_files(Some(base), &recovery.files, true).map_err(invalid)?;
    let audio = files.iter().find(|file| file.to_ascii_lowercase().ends_with(".flac")).ok_or_else(|| invalid("No completed FLAC is available to recover".into()))?;
    if let Some((quality, lower)) = quality {
        let tags = metaflac::Tag::read_from_path(audio).map_err(|error| invalid(error.to_string()))?;
        let bits = tags.get_streaminfo().ok_or_else(|| invalid("Missing FLAC stream information".into()))?.bits_per_sample;
        let allowed = match quality {
            crate::extensions::AudioQuality::Cd => bits == 16,
            crate::extensions::AudioQuality::Hires if !lower => bits >= 24,
            _ => bits >= 16,
        };
        if !allowed {
            return Err(crate::protocol::Failure::new("quality_unavailable", format!("The completed audio is {bits}-bit and does not meet the requested quality. Review quality settings before saving.")));
        }
    }
    if recording.isrc.is_some() || recording.duration_ms.is_some() {
        let tags = metaflac::Tag::read_from_path(audio).map_err(|error| invalid(error.to_string()))?;
        let actual = tags.get_vorbis("ISRC").and_then(|mut values| values.next()).map(|value| value.replace('-', "").to_ascii_uppercase());
        if let Some(expected) = &recording.isrc && (actual.as_ref().is_some_and(|actual| actual != expected) || recording.require_isrc && actual.is_none()) {
            return Err(crate::protocol::Failure::new("recording_mismatch", "The completed audio ISRC does not verify the resolved recording. The file is retained for review."));
        }
        if let Some(expected) = recording.duration_ms && let Some(info) = tags.get_streaminfo() && info.sample_rate > 0 {
            let duration = info.total_samples.saturating_mul(1000) / u64::from(info.sample_rate);
            if duration.abs_diff(expected) > 5000 { return Err(crate::protocol::Failure::new("recording_mismatch", "The completed audio duration differs from the resolved recording. The file is retained for review.")); }
        }
    }
    let report=crate::flac_checker::verify_complete(std::path::Path::new(audio)).map_err(invalid)?;
    let placed=if let Some(directory) = &recovery.directory {
        layout.recover_place(directory, &recovery.source_output, output, &files, names).map_err(|error| crate::protocol::Failure::new("storage", error))
    } else { Ok(files) }?;
    Ok((placed,report.summary()))
}

impl App {
    pub(crate) fn recover_completed_output(&mut self, id: u64) -> bool {
        if self.link.is_none() { return false; }
        let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) else { return false };
        let Some(recovery) = job.control.recovery.clone() else { return false };
        job.status = Status::Running;
        job.handle = None;
        job.cancelling = false;
        job.control.failure = None;
        job.stage = Some("Verifying and saving completed audio".into());
        job.log.push("Recovering completed audio; no new download requested".into());
        let (layout, output, generation, original) = (job.layout.clone(), job.output.clone(), job.control.generation, job.original_url.clone());
        let names = TrackNames { title: job.title.clone(), artist: job.artist.clone(), album: job.album.clone() };
        let quality = job.control.quality.map(|quality| (quality, job.control.allow_lower_quality));
        let recording = job.control.recording.clone();
        let paths = self.paths.clone();
        self.background(move || {
            let result = finalize_checked(layout, &output, &recovery, names, quality, &recording).inspect(|(files,_)| {
                let _ = write_receipt(&paths, id, generation, &original, files);
            });
            Msg::RecoveryFinished(id, result.map(|(files,summary)|{
                let bytes=files.iter().filter_map(|file|std::fs::metadata(file).ok()).map(|m|m.len()).sum();
                (files,summary,bytes)
            }))
        });
        self.checkpoint_queue();
        true
    }

    pub fn restart_transfer(&mut self, id: u64) {
        let Some(job) = self.jobs.iter_mut().find(|job| job.id == id && job.is_finished()) else { return };
        job.control.recovery = None;
        job.control.checkpoint = None;
        crate::jobs::reset_job_for_retry(job);
        self.pump();
    }

    pub fn retry_saving_to_current_folder(&mut self, id: u64) {
        if let Some(job) = self.jobs.iter_mut().find(|job| job.id == id && job.control.recovery.is_some() && job.is_finished()) {
            job.output = self.settings.output.clone();
            self.recover_completed_output(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completed_audio_can_be_saved_after_the_output_folder_is_fixed() {
        let temp = tempfile::tempdir().unwrap();
        let original = temp.path().join("original"); fs::create_dir_all(&original).unwrap();
        let layout = Layout::default();
        let stage = layout.staging(&original).unwrap().unwrap();
        let audio = stage.path().join("Track.flac");
        fs::write(&audio, include_bytes!("fixtures/flac-checker-test.flac")).unwrap();
        let recovery = SavedOutput { directory: Some(stage.keep()), source_output: original.clone(), files:vec![audio.to_string_lossy().into_owned()] };
        let blocked = temp.path().join("blocked"); fs::write(&blocked,b"file").unwrap();
        assert!(finalize(layout.clone(),&blocked,&recovery,TrackNames::default()).is_err());
        assert!(audio.exists());
        let output = temp.path().join("fixed"); fs::create_dir_all(&output).unwrap();
        let files = finalize(layout,&output,&recovery,TrackNames::default()).unwrap();
        assert_eq!(files.len(),1);
        assert_eq!(fs::read(&files[0]).unwrap(),include_bytes!("fixtures/flac-checker-test.flac"));
        assert!(!recovery.directory.unwrap().exists());
    }

    #[test]
    fn receipts_cannot_reconcile_another_source_or_a_later_attempt() {
        let temp = tempfile::tempdir().unwrap(); let paths=Paths{root:temp.path().into()};
        write_receipt(&paths,1,2,"https://example.com/track/1",&["file.flac".into()]).unwrap();
        assert!(read_receipt(&paths,1,2,"https://example.com/track/1").is_some());
        assert!(read_receipt(&paths,1,3,"https://example.com/track/1").is_none());
        assert!(read_receipt(&paths,1,2,"https://example.com/track/2").is_none());
    }
    #[test]
    fn wrong_quality_or_recording_preserves_completed_audio_for_review() {
        let temp=tempfile::tempdir().unwrap(); let audio=temp.path().join("track.flac");
        fs::write(&audio,include_bytes!("fixtures/flac-checker-test.flac")).unwrap();
        let recovery=SavedOutput{directory:None,source_output:temp.path().into(),files:vec![audio.to_string_lossy().into_owned()]};
        let bits=metaflac::Tag::read_from_path(&audio).unwrap().get_streaminfo().unwrap().bits_per_sample;
        let goal=if bits==16 {crate::extensions::AudioQuality::Hires} else {crate::extensions::AudioQuality::Cd};
        let error=finalize_checked(Layout::default(),temp.path(),&recovery,TrackNames::default(),Some((goal,false)),&crate::protocol::Recording::default()).unwrap_err();
        assert_eq!(error.code,"quality_unavailable"); assert!(audio.exists());
        let recording=crate::protocol::Recording{duration_ms:Some(80_000_000),..Default::default()};
        let error=finalize_checked(Layout::default(),temp.path(),&recovery,TrackNames::default(),None,&recording).unwrap_err();
        assert_eq!(error.code,"recording_mismatch");assert!(audio.exists());
        let recording=crate::protocol::Recording{isrc:Some("USAAA2500001".into()),require_isrc:true,..Default::default()};
        let error=finalize_checked(Layout::default(),temp.path(),&recovery,TrackNames::default(),None,&recording).unwrap_err();
        assert_eq!(error.code,"recording_mismatch");assert!(audio.exists());
    }

    #[test]
    fn cancellation_during_final_placement_keeps_audio_without_reviving_the_job() {
        let temp=tempfile::tempdir().unwrap();let file=temp.path().join("track.flac");fs::write(&file,include_bytes!("fixtures/flac-checker-test.flac")).unwrap();
        let mut app=crate::fixtures::app();let history=app.history.len();let id=crate::fixtures::job(&mut app,"nereus","https://tidal.com/track/1",Status::Running);
        app.jobs[0].cancelling=true;app.jobs[0].output=temp.path().into();
        app.download_placed(id,Ok(vec![file.to_string_lossy().into_owned()]));
        assert_eq!(app.jobs[0].status,Status::Cancelled);assert_eq!(app.history.len(),history);assert!(file.exists());
        let recovery=app.jobs[0].control.recovery.as_ref().unwrap();assert!(recovery.directory.is_none());assert_eq!(recovery.files.len(),1);
    }

}
