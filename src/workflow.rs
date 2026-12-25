//! Provider-independent attempt budgets, retry deadlines, and resolver failover.

use crate::{app::App, extensions::Kind, jobs::{Job, Status, align_options, option_values, now}, protocol::Failure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Attempt {
    pub extension_id: String,
    pub extension_name: String,
    pub started_at: u64,
    pub finished_at: Option<u64>,
    pub result: String,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Control {
    pub verification:Option<String>,
    pub skipped:usize,
    pub saved_bytes:u64,
    pub generation: u64,
    pub destinations: Vec<String>,
    pub ambiguous: bool,
    pub recording: crate::protocol::Recording,
    pub services_tried: Vec<String>,
    #[serde(skip)]
    pub transfer: Option<crate::protocol::Transfer>,
    #[serde(skip)]
    pub last_speed: Option<u64>,
    pub recovery: Option<crate::recovery::SavedOutput>,
    pub checkpoint: Option<crate::resume::Checkpoint>,
    pub quality: Option<crate::extensions::AudioQuality>,
    pub allow_lower_quality: bool,
    pub attempts: Vec<Attempt>,
    pub auto_attempts: u8,
    pub tried: Vec<String>,
    pub started_at: Option<u64>,
    pub failure: Option<Failure>,
    pub retry_at: Option<u64>,
    pub timed_out: bool,
}

pub fn begin_attempt(job: &mut Job) {
    job.control.generation = job.control.generation.saturating_add(1);
    let time = now();
    job.control.auto_attempts = job.control.auto_attempts.saturating_add(1);
    job.control.started_at = Some(time);
    job.control.retry_at = None;
    job.control.timed_out = false;
    job.control.failure = None;
    job.control.transfer = None;
    job.control.verification=None;
    job.control.last_speed=None;
    if !job.control.tried.contains(&job.extension.manifest.id) {
        job.control.tried.push(job.extension.manifest.id.clone());
    }
    if job.control.attempts.len() >= 16 { job.control.attempts.remove(0); }
    job.control.attempts.push(Attempt {
        extension_id: job.extension.manifest.id.clone(), extension_name: job.extension.manifest.name.clone(),
        started_at: time, finished_at: None, result: "running".into(), error: None,
    });
    job.log.push(format!("Attempt {}: {}", job.control.auto_attempts, job.extension.manifest.name));
}

pub fn finish_attempt(job: &mut Job, result: &str, error: Option<&str>) {
    if let Some(attempt) = job.control.attempts.last_mut() {
        attempt.finished_at = Some(now());
        attempt.result = result.into();
        attempt.error = error.map(str::to_owned);
    }
    job.control.started_at = None;
}

pub fn reset_budget(job: &mut Job) {
    job.control.auto_attempts = 0;
    job.control.tried.clear();
    job.control.services_tried.clear();
    job.control.failure = None;
    job.control.retry_at = None;
    job.control.started_at = None;
    job.control.timed_out = false;
}

impl App {
    pub(crate) fn provider_cooling_down(&self, id: &str) -> bool {
        self.provider_cooldowns.get(id).is_some_and(|deadline| *deadline > now())
    }

    pub(crate) fn handle_job_failure(&mut self, index: usize, failure: Failure) {
        let time = now();
        let job = &mut self.jobs[index];
        finish_attempt(job, "failed", Some(&failure.message));
        job.control.failure = Some(failure.clone());
        job.status = Status::Failed(failure.message.clone());
        job.progress = None;
        job.stage = None;
        job.control.auto_attempts = job.control.auto_attempts.max(1);
        if job.control.recovery.is_some() { return; }
        if !job.control.tried.contains(&job.extension.manifest.id) { job.control.tried.push(job.extension.manifest.id.clone()); }
        if failure.code == "rate_limited" {
            self.provider_cooldowns.insert(job.extension.manifest.id.clone(), time.saturating_add(failure.retry_after.unwrap_or(60).max(1)));
        }
        if job.control.auto_attempts >= self.settings.retry_limit { return; }
        let kind = job.extension.manifest.kind;
        let can_failover = matches!(failure.code.as_str(), "unknown" | "network" | "timeout" | "service_unavailable" | "unsupported" | "not_found" | "no_usable_links");
        let host = crate::extensions::url_host(if kind == Kind::Resolver { &job.original_url } else { &job.url }).unwrap_or_default();
        let tried = job.control.tried.clone();
        let values = job.option_values.clone();
        let alternate = if kind == Kind::Resolver && self.settings.resolver_failover && can_failover {
            self.resolvers_for(&host).into_iter().find(|item| !tried.contains(&item.manifest.id) && !self.provider_cooling_down(&item.manifest.id)).cloned()
        } else if kind == Kind::Downloader && self.settings.downloader_failover && can_failover {
            self.candidates_for(&host).into_iter().find(|item| !tried.contains(&item.manifest.id)
                && !self.provider_cooling_down(&item.manifest.id) && self.compatible_downloader_picks(index, &item.manifest).is_some()).cloned()
        } else { None };
        let retryable = failure.retryable && matches!(failure.code.as_str(), "network" | "timeout" | "service_unavailable" | "rate_limited");
        if alternate.is_none() && kind == Kind::Downloader && can_failover && self.try_next_destination(index) { return; }
        if alternate.is_none() && !retryable { return; }
        let alternate_picks = alternate.as_ref().map(|extension| if kind == Kind::Downloader {
            self.compatible_downloader_picks(index, &extension.manifest).unwrap()
        } else { align_options(&extension.manifest, &values).unwrap_or_else(|_| extension.manifest.options.iter().map(|option| option.default_index()).collect()) });
        let job = &mut self.jobs[index];
        if let Some(extension) = alternate {
            let picks = alternate_picks.unwrap();
            job.log.push(format!("{} failed: {}. Trying {}.", job.extension.manifest.name, failure.message, extension.manifest.name));
            if kind == Kind::Resolver { job.url = job.original_url.clone(); job.links.clear(); job.choices.clear(); }
            job.option_values = option_values(&extension.manifest, &picks);
            job.picks = picks;
            job.extension = extension;
        } else {
            job.log.push(format!("Retry scheduled: {}", failure.message));
        }
        let delay = if failure.code == "rate_limited" { failure.retry_after.unwrap_or(60).max(1) }
            else if retryable { failure.retry_after.unwrap_or(5 * (1 << (job.control.auto_attempts - 1))).max(1) }
            else { 0 };
        job.saved.clear();
        job.fallback_saved.clear();
        job.control.retry_at = Some(time.saturating_add(delay));
        job.status = if delay == 0 { Status::Queued } else { Status::WaitingRetry };
    }

    pub(crate) fn compatible_downloader_picks(&self, index: usize, manifest: &crate::extensions::Manifest) -> Option<Vec<usize>> {
        self.compatible_downloader_picks_for(index,manifest,self.jobs[index].service)
    }

    fn compatible_downloader_picks_for(&self,index:usize,manifest:&crate::extensions::Manifest,service:Option<&'static crate::services::Service>) -> Option<Vec<usize>> {
        use crate::extensions::AudioQuality;
        let job = &self.jobs[index];
        let goal = job.control.quality?;
        let mut picks: Vec<usize> = manifest.options.iter().map(|option| self.pick_index(&manifest.id, option)).collect();
        for (key, value) in &job.option_values {
            let source = job.extension.manifest.options.iter().find(|option| option.key == *key)?;
            if source.choices.iter().any(|choice| choice.audio_quality.is_some() || choice.allow_lower_quality) { continue; }
            let index = manifest.options.iter().position(|option| option.key == *key)?;
            picks[index] = manifest.options[index].choices.iter().position(|choice| choice.value == *value)?;
        }
        let acceptable = |quality: AudioQuality| match goal {
            AudioQuality::Cd => quality == AudioQuality::Cd,
            AudioQuality::Hires => matches!(quality, AudioQuality::Hires | AudioQuality::Best) || job.control.allow_lower_quality,
            AudioQuality::Best => matches!(quality, AudioQuality::Best | AudioQuality::Hires),
        };
        let fixed = service.and_then(|service| manifest.quality_by_service.iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(service.name)).map(|(_, quality)| *quality)).or(manifest.audio_quality);
        if let Some(fixed) = fixed {
            if !acceptable(fixed) { return None; }
        } else {
            for (index, option) in manifest.options.iter().enumerate() {
                if option.choices.iter().any(|choice| choice.audio_quality.is_some()) {
                    picks[index] = option.choices.iter().position(|choice| choice.audio_quality == Some(goal))
                        .or_else(|| option.choices.iter().position(|choice| choice.audio_quality.is_some_and(acceptable)))?;
                }
                if option.choices.iter().any(|choice| choice.allow_lower_quality) {
                    let allowed = job.control.allow_lower_quality || goal == AudioQuality::Best;
                    picks[index] = option.choices.iter().position(|choice| choice.allow_lower_quality == allowed)?;
                }
            }
        }
        let (quality, _) = manifest.requested_audio_quality(&picks, service.map(|service| service.name));
        quality.filter(|quality| acceptable(*quality))?;
        Some(picks)
    }

    fn try_next_destination(&mut self,index:usize) -> bool {
        let job=&self.jobs[index];
        if job.control.ambiguous || job.control.recording.isrc.is_none() { return false; }
        let Some(current)=job.service else {return false};
        let Some(position)=job.control.destinations.iter().position(|key| key==current.key) else {return false};
        let choices=self.download_choices(&job.links);
        for key in &job.control.destinations[position+1..] {
            if job.control.services_tried.contains(key) {continue;}
            let Some(service)=crate::services::by_name(key) else {continue};
            let Some(choice)=choices.iter().find(|choice| choice.service==service) else {continue};
            let Some(host)=crate::extensions::url_host(&choice.url) else {continue};
            let Some(extension)=self.selected_for(&host).filter(|item| !self.provider_cooling_down(&item.manifest.id)).cloned() else {continue};
            let Some(picks)=self.compatible_downloader_picks_for(index,&extension.manifest,Some(service)) else {continue};
            let url=choice.url.clone();
            let job=&mut self.jobs[index];
            job.control.services_tried.push(current.key.into());
            job.control.recording.require_isrc=true;
            job.log.push(format!("{} failed; trying allowed destination {} with {} at the requested quality",current.name,service.name,extension.manifest.name));
            job.service=Some(service);job.url=url;job.option_values=option_values(&extension.manifest,&picks);job.picks=picks;job.extension=extension;
            job.control.checkpoint=None;job.saved.clear();job.fallback_saved.clear();job.status=Status::Queued;
            return true;
        }
        false
    }

    pub(crate) fn promote_due_retries(&mut self, time: u64) -> bool {
        let mut changed = false;
        for job in &mut self.jobs {
            if job.status == Status::WaitingRetry && job.control.retry_at.is_some_and(|deadline| deadline <= time) {
                job.status = Status::Queued;
                job.control.retry_at = None;
                changed = true;
            }
        }
        let count = self.provider_cooldowns.len();
        self.provider_cooldowns.retain(|_, deadline| *deadline > time);
        changed || count != self.provider_cooldowns.len()
    }

    pub(crate) fn poll_workflow(&mut self, clock: f64, tx: &mut crate::compat::Tx) -> bool {
        let time = now();
        let changed = self.promote_due_retries(time);
        for job in &mut self.jobs {
            if job.status == Status::WaitingRetry && job.control.retry_at.is_some() {
                tx.wake_at(clock + 1.0);
            }
            if job.is_running() && !job.cancelling && !job.control.timed_out
                && let (Some(start), Some(handle)) = (job.control.started_at, job.handle.as_ref()) {
                let deadline = start.saturating_add(self.settings.job_timeout_seconds);
                if deadline <= time {
                    let mut failure = Failure::new("timeout", "The extension exceeded its execution time limit");
                    failure.retryable = true;
                    job.control.failure = Some(failure);
                    job.control.timed_out = true;
                    handle.cancel();
                } else { tx.wake_at(clock + deadline.saturating_sub(time).min(60) as f64); }
            }
        }
        if let Some(deadline) = self.provider_cooldowns.values().min() {
            tx.wake_at(clock + deadline.saturating_sub(time).max(1) as f64);
        }
        if changed { self.pump(); }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backend_fallback_matches_declared_quality_instead_of_option_indexes() {
        let mut app = crate::fixtures::app();
        crate::fixtures::job(&mut app, "nereus", "https://tidal.com/track/1", Status::Running);
        app.jobs[0].control.quality = Some(crate::extensions::AudioQuality::Hires);
        let mut candidate = crate::fixtures::manifest("apollo");
        candidate.audio_quality = None;
        candidate.options = vec![app.jobs[0].extension.manifest.options[0].clone()];
        let picks = app.compatible_downloader_picks(0, &candidate).unwrap();
        assert_eq!(candidate.requested_audio_quality(&picks, Some("Tidal")).0, Some(crate::extensions::AudioQuality::Hires));
        for option in &mut candidate.options { option.choices.retain(|choice| choice.audio_quality == Some(crate::extensions::AudioQuality::Cd)); }
        assert!(app.compatible_downloader_picks(0, &candidate).is_none());
    }

    #[test]
    fn resolver_failure_tries_another_installed_resolver_without_losing_the_source() {
        let mut app = crate::fixtures::app(); app.installed.push(crate::fixtures::installed("squigly"));
        crate::fixtures::job(&mut app, "odesli", "https://open.spotify.com/track/1", Status::Running);
        begin_attempt(&mut app.jobs[0]);
        app.handle_job_failure(0, Failure::new("unknown", "Lookup failed"));
        assert_eq!(app.jobs[0].status, Status::Queued);
        assert_eq!(app.jobs[0].extension.manifest.id, "squigly");
        assert_eq!(app.jobs[0].url, app.jobs[0].original_url);
        begin_attempt(&mut app.jobs[0]);
        app.handle_job_failure(0, Failure::new("unknown", "Lookup failed again"));
        assert!(matches!(app.jobs[0].status, Status::Failed(_)));
        assert_eq!(app.jobs[0].control.attempts.len(), 2);
    }

    #[test]
    fn rate_limits_wait_and_cancellation_does_not_restart_a_scheduled_retry() {
        let mut app = crate::fixtures::app();
        let id = crate::fixtures::job(&mut app, "odesli", "https://open.spotify.com/track/1", Status::Running);
        begin_attempt(&mut app.jobs[0]);
        let failure = Failure { code:"rate_limited".into(),message:"Wait".into(),retryable:true,retry_after:Some(60) };
        app.handle_job_failure(0, failure);
        assert_eq!(app.jobs[0].status, Status::WaitingRetry);
        let deadline = app.jobs[0].control.retry_at.unwrap();
        assert!(deadline >= now()+59);
        app.cancel_job(id);
        app.promote_due_retries(deadline+1);
        assert_eq!(app.jobs[0].status, Status::Cancelled);
    }
    #[test]
    fn cross_platform_failover_requires_an_allowed_order_and_known_recording() {
        for known in [false,true] {
            let mut app=crate::fixtures::app();crate::fixtures::job(&mut app,"apollo","https://tidal.com/track/1",Status::Running);
            let job=&mut app.jobs[0];job.control.quality=Some(crate::extensions::AudioQuality::Cd);
            job.control.destinations=vec!["tidal".into(),"deezer".into()];
            if known { job.control.recording.isrc=Some("USAAA2500001".into()); }
            job.links=vec![("Deezer".into(),"https://www.deezer.com/track/2".into())];begin_attempt(job);
            app.handle_job_failure(0,Failure::new("unknown","Unavailable"));
            if known {assert_eq!(app.jobs[0].status,Status::Queued);assert_eq!(app.jobs[0].service.unwrap().key,"deezer");}
            else {assert!(matches!(app.jobs[0].status,Status::Failed(_)));assert_eq!(app.jobs[0].service.unwrap().key,"tidal");}
        }
    }
    #[test]
    fn authentication_failures_stop_and_transient_retries_exhaust_the_budget() {
        let mut app=crate::fixtures::app();crate::fixtures::job(&mut app,"odesli","https://open.spotify.com/track/1",Status::Running);
        let mut failure=Failure::new("network","Disconnected");failure.retryable=true;
        app.settings.resolver_failover=false;app.settings.retry_limit=2;
        begin_attempt(&mut app.jobs[0]);app.handle_job_failure(0,failure.clone());assert_eq!(app.jobs[0].status,Status::WaitingRetry);
        begin_attempt(&mut app.jobs[0]);app.handle_job_failure(0,failure);assert!(matches!(app.jobs[0].status,Status::Failed(_)));
        reset_budget(&mut app.jobs[0]);begin_attempt(&mut app.jobs[0]);app.handle_job_failure(0,Failure::new("authentication","Sign in required"));
        assert!(matches!(app.jobs[0].status,Status::Failed(_)));assert_eq!(app.jobs[0].control.auto_attempts,1);
    }

}
