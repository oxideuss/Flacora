//! Explicit destination policies and active-source identities.
use crate::{app::App, jobs::Status, store::Installed};

impl App {
    pub(crate) fn route_download(&self, host: &str) -> Option<&Installed> {
        let forced = self.settings.force_destination && self.settings.destination_services.first()
            .and_then(|key| crate::services::by_name(key)).is_some_and(|service| self.detect_service(host) != Some(service));
        if forced {
            let candidates = self.resolvers_for(host);
            candidates.iter().find(|item| self.settings.preferred.get(crate::app::RESOLVER_KEY) == Some(&item.manifest.id))
                .copied().or_else(|| candidates.first().copied())
        } else { self.selected_for(host).or_else(|| self.resolver_for(host)) }
    }

    pub(crate) fn active_download_duplicate(&self, url: &str) -> bool {
        let key = canonical(url);
        self.jobs.iter().any(|job| job.lookup_file.is_none()
            && matches!(job.status, Status::Queued | Status::Running | Status::Choosing | Status::WaitingRetry | Status::Interrupted)
            && (canonical(&job.original_url) == key || canonical(&job.url) == key))
    }

    pub fn set_destination(&mut self, service: Option<&'static crate::services::Service>) {
        self.settings.destination_services = service.map(|service| vec![service.key.into()]).unwrap_or_default();
        if service.is_none() { self.settings.force_destination = false; }
        self.save_settings();
    }

    pub fn toggle_destination_fallback(&mut self, service: &'static crate::services::Service) {
        if let Some(index) = self.settings.destination_services.iter().position(|key| key == service.key) {
            if index > 0 { self.settings.destination_services.remove(index); }
        } else if !self.settings.destination_services.is_empty() { self.settings.destination_services.push(service.key.into()); }
        self.save_settings();
    }

    pub fn toggle_force_destination(&mut self) {
        if !self.settings.destination_services.is_empty() { self.settings.force_destination = !self.settings.force_destination; self.save_settings(); }
    }

    pub fn toggle_downloader_failover(&mut self) {
        self.settings.downloader_failover = !self.settings.downloader_failover;
        self.save_settings();
    }
}

pub(crate) fn canonical(value: &str) -> String {
    let Ok(mut url) = reqwest::Url::parse(value) else { return value.trim().into() };
    let host = url.host_str().unwrap_or_default().trim_start_matches("www.").to_ascii_lowercase();
    let parts: Vec<_> = url.path_segments().into_iter().flatten().filter(|part| !part.is_empty()).collect();
    if let Some(service) = crate::services::detect(&host) {
        if service.key == "apple" && let Some((_, id)) = url.query_pairs().find(|(key, _)| key == "i") { return format!("apple:track:{id}"); }
        if service.key=="qobuz" && let Some(id)=url.fragment().filter(|id| !id.is_empty() && id.bytes().all(|byte|byte.is_ascii_digit())) {return format!("qobuz:track:{id}");}
        if service.key=="amazon" && let ["tracks",id]=parts.as_slice() {return format!("amazon:{}:track:{id}",host);}
        if service.key == "amazon" && let Some((_, id)) = url.query_pairs().find(|(key, _)| key == "trackAsin") { return format!("amazon:{}:track:{id}", host); }
        if matches!(service.key, "spotify" | "tidal" | "deezer" | "qobuz") && let Some(index) = parts.iter().position(|part| *part == "track")
            && let Some(id) = parts.get(index+1) { return format!("{}:track:{id}", service.key); }
    }
    let pairs: Vec<_> = url.query_pairs().filter(|(key, _)| !key.starts_with("utm_") && !matches!(key.as_ref(), "si" | "ref" | "ref_"))
        .map(|(key,value)| (key.into_owned(),value.into_owned())).collect();
    url.set_query(None);
    if !pairs.is_empty() { url.query_pairs_mut().extend_pairs(pairs); }
    url.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn equivalent_track_links_are_deduplicated_but_distinct_album_tracks_are_not() {
        assert_eq!(canonical("https://open.spotify.com/intl-id/track/abc?si=x"), canonical("https://open.spotify.com/track/abc"));
        assert_eq!(canonical("https://www.tidal.com/browse/track/123"), canonical("https://tidal.com/track/123?utm_source=x"));
        assert_eq!(canonical("https://www.qobuz.com/us-en/album/a/b#123"),canonical("https://open.qobuz.com/track/123"));
        assert_eq!(canonical("https://music.amazon.com/albums/A?trackAsin=B"),canonical("https://music.amazon.com/tracks/B"));
        assert_ne!(canonical("https://music.apple.com/us/album/a/1?i=2"), canonical("https://music.apple.com/us/album/a/1?i=3"));
        assert_ne!(canonical("https://music.amazon.com/albums/A?trackAsin=B"), canonical("https://music.amazon.com/albums/A?trackAsin=C"));
    }
    #[test]
    fn forced_destination_uses_a_resolver_even_for_direct_download_sources() {
        let mut app=crate::fixtures::app();
        app.settings.destination_services=vec!["deezer".into()]; app.settings.force_destination=true;
        assert_eq!(app.route_download("tidal.com").unwrap().manifest.kind, crate::extensions::Kind::Resolver);
        app.settings.force_destination=false;
        assert_eq!(app.route_download("tidal.com").unwrap().manifest.kind, crate::extensions::Kind::Downloader);
    }
    #[test]
    fn saved_policy_uses_only_the_allowed_order_and_missing_targets_wait() {
        use crate::{runner::{JobEvent,JobHandle},jobs::Status};
        for (destinations, expected) in [(vec!["deezer","tidal"], Some("deezer")), (vec!["qobuz"],None), (vec![],None)] {
            let mut app=crate::fixtures::app();
            app.settings.destination_services=destinations.into_iter().map(str::to_owned).collect();
            app.url=crate::compat::TextEdit::new("https://open.spotify.com/track/a"); app.enqueue();
            let id=app.jobs[0].id; app.jobs[0].status=Status::Running; app.jobs[0].handle=Some(JobHandle::detached());
            app.job_event(id, JobEvent::Line(r#"@flacora {"event":"links","links":{"Tidal":"https://tidal.com/track/1","Deezer":"https://www.deezer.com/track/2"}}"#.into()));
            app.job_event(id,JobEvent::Exit(Ok(0)));
            if let Some(service)=expected { assert_eq!(app.jobs[0].service.unwrap().key,service); assert_eq!(app.jobs[0].status,Status::Queued); }
            else { assert_eq!(app.jobs[0].status,Status::Choosing); }
        }
    }
    #[test]
    fn batch_decisions_include_resolvers_that_have_not_finished_yet() {
        let mut app=crate::fixtures::app(); crate::fixtures::choose(&mut app);
        let batch=app.jobs[0].batch_id;
        crate::fixtures::job(&mut app,"odesli","https://open.spotify.com/track/pending",Status::Queued);
        app.jobs[1].batch_id=batch;
        let tidal=crate::services::by_name("tidal").unwrap();
        app.choose_all_with_service(tidal);
        assert_eq!(app.jobs[0].status,Status::Queued);
        assert_eq!(app.jobs[1].batch_service,Some(tidal));
    }
    #[test]
    fn enqueue_blocks_active_duplicates_and_allows_completed_redownloads() {
        let mut app=crate::fixtures::app();
        app.url=crate::compat::TextEdit::new("https://tidal.com/track/1 https://tidal.com/browse/track/1?si=a");app.enqueue();assert_eq!(app.jobs.len(),1);
        app.quick_queue_catalog_track("https://tidal.com/track/1".into(),"Track".into()); assert_eq!(app.jobs.len(),1);
        app.jobs[0].status=Status::Done;
        app.quick_queue_catalog_track("https://tidal.com/track/1".into(),"Track".into()); assert_eq!(app.jobs.len(),2);
    }

    #[test]
    fn conflicting_resolver_identities_keep_automation_waiting_for_a_choice() {
        use crate::runner::JobEvent;
        let mut app=crate::fixtures::app();let id=crate::fixtures::job(&mut app,"odesli","https://open.spotify.com/track/a",Status::Running);
        app.jobs[0].control.destinations=vec!["tidal".into()];
        for line in [r#"@flacora {"event":"recording","isrc":"USAAA2500001"}"#,r#"@flacora {"event":"recording","isrc":"USAAA2500002"}"#,
            r#"@flacora {"event":"links","links":{"Tidal":"https://tidal.com/track/1"}}"#] {app.job_event(id,JobEvent::Line(line.into()));}
        app.job_event(id,JobEvent::Exit(Ok(0)));
        assert!(app.jobs[0].control.ambiguous);assert_eq!(app.jobs[0].status,Status::Choosing);
    }

    #[test]
    fn manual_batch_choice_overrides_the_saved_automation_policy() {
        let mut app=crate::fixtures::app();app.settings.destination_services=vec!["tidal".into()];
        app.url=crate::compat::TextEdit::new("https://open.spotify.com/track/a https://open.spotify.com/track/b");
        app.set_batch_service(None);app.enqueue();
        assert!(app.jobs.iter().all(|job|job.control.destinations.is_empty()));
    }

}
