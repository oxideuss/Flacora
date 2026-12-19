//! Fixed data for headless scenes and tests: extension manifests, a queue and a library.

use crate::{
    app::{App, Page},
    extensions::{self, Manifest},
    jobs::{Job, Status},
    library::Entry,
    runner::JobHandle,
    services,
    store::{ExtensionStatus, Installed, Paths, Theme, ThemePreset, Tools},
};
use rune::TextEdit;
use serde_json::Value;
use std::{path::PathBuf, sync::LazyLock};

pub static MANIFESTS: LazyLock<Vec<Value>> =
    LazyLock::new(|| serde_json::from_str(include_str!("fixtures/manifests.json")).expect("fixture manifest JSON"));

pub fn manifest_json(id: &str) -> &'static Value {
    MANIFESTS
        .iter()
        .find(|json| json["id"].as_str() == Some(id))
        .expect("known extension id")
}

pub fn manifest(id: &str) -> Manifest {
    extensions::parse_manifest(&manifest_json(id).to_string()).expect("valid fixture manifest")
}

pub fn installed(id: &str) -> Installed {
    Installed { manifest: manifest(id), dir: PathBuf::from(format!("C:/Flacora/extensions/{id}")) }
}

/// A loaded app with four installed extensions, helpers, and a small library.
pub fn app() -> App {
    let installed = ["hermes", "apollo", "odesli", "nereus"].map(installed).into();
    let mut app = App::default();
    app.paths = Paths { root: PathBuf::from("C:/Users/you/AppData/Local/Flacora") };
    app.loaded = true;
    app.installed = installed;
    app.tools = Some(Tools { ffmpeg: Some("9.0".into()), ffmpeg_managed: Some("9.0".into()), browser: Some("145.0.7632.159.7".into()) });
    app.history = history();
    app.settings.output = PathBuf::from("C:\\Users\\you\\Music\\Flacora");
    app
}

fn history() -> Vec<Entry> {
    let entry = |title: &str, artist: &str, album: &str, service: &str, extension: &str, quality: &str, ago: u64| Entry {
        source_url: String::new(),
        verification: None,
        audio: Default::default(),
        favorite: false,
        title: title.into(),
        artist: artist.into(),
        album: album.into(),
        service: service.into(),
        extension: extension.into(),
        quality: quality.into(),
        url: "https://example.com/track".into(),
        files: vec![format!("C:\\Users\\you\\Music\\Flacora\\{artist} - {title}.flac")],
        cover: None,
        date: crate::jobs::now().saturating_sub(ago),
    };
    vec![
        entry("Golden", "HUNTR/X", "KPop Demon Hunters", "Tidal", "Nereus", "FLAC 24-bit / 48 kHz", 600),
        entry("Golden", "HUNTR/X", "KPop Demon Hunters", "Amazon Music", "Zeus", "FLAC", 7_200),
        entry("Golden", "HUNTR/X", "KPop Demon Hunters", "Qobuz", "Apollo", "FLAC CD", 90_000),
        entry("Golden", "HUNTR/X", "KPop Demon Hunters", "Deezer", "Apollo", "FLAC", 3_000_000),
    ]
}

pub fn job(app: &mut App, extension: &str, url: &str, status: Status) -> u64 {
    let id = app.next_job;
    app.next_job += 1;
    let host = extensions::url_host(url).unwrap_or_default();
    let extension = app.installed.iter().find(|i| i.manifest.id == extension).cloned().unwrap_or_else(|| installed(extension));
    app.jobs.push(Job {
        id,
        original_url: url.into(),
        batch_id: id,
        url: url.into(),
        lookup_file: None,
        service: app.detect_service(&host),
        picks: extension.manifest.options.iter().map(|o| o.default_index()).collect(),
        option_values: extension.manifest.options.iter().filter_map(|option| option.choices.get(option.default_index()).map(|choice| (option.key.clone(), choice.value.clone()))).collect(),
        options_need_review: false,
        control: crate::workflow::Control::default(),
        extension,
        output: app.settings.output.clone(),
        layout: app.settings.layout.clone(),
        auto_tag: app.settings.auto_tag,
        lyrics: app.settings.lyrics.clone(),
        lyrics_outcome: None,
        staging: None,
        handle: (status == Status::Running).then(JobHandle::detached),
        cancelling: false,
        status,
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
        finished: None,
        links: Vec::new(),
        choices: Vec::new(),
        batch_service: None,
        resolved: None,
    });
    id
}

fn describe(app: &mut App, id: u64, title: &str, artist: &str, album: &str, quality: &str) {
    if let Some(job) = app.jobs.iter_mut().find(|j| j.id == id) {
        job.title = Some(title.into());
        job.artist = Some(artist.into());
        job.album = Some(album.into());
        job.quality = Some(quality.into());
    }
}

// ------------------------------------------------------------------ scenes

pub fn home(s: &mut App) {
    *s = app();
}

pub fn qobuz_downloaders(s: &mut App) {
    home(s);
    s.installed = ["apollo", "artemis", "athena", "demeter", "hera", "zeus"].map(installed).into();
    s.url = TextEdit::new("https://open.qobuz.com/track/1");
    s.settings.preferred.insert("qobuz".into(), "demeter".into());
}

pub fn required_extension_updates(s: &mut App) {
    home(s);
    s.installed = ["apollo", "odesli", "betterlyrics", "spotify-web"].map(installed).into();
    for extension in &mut s.installed {
        extension.manifest.package_format = 0;
    }
    s.url = TextEdit::new("https://tidal.com/track/441821360");
}

pub fn required_extension_updates_list(s: &mut App) {
    required_extension_updates(s);
    s.page = Page::Extensions;
}

pub fn downloads_batch_input(s: &mut App) {
    home(s);
    s.url = TextEdit::new("https://open.spotify.com/track/1CPZ5BxNNd0n0nF4Orb9JS https://open.spotify.com/track/3CPFHaVEHkkH26hAEPgMMp");
    s.set_batch_service(services::by_name("Tidal"));
}

pub fn queue_schedule(s:&mut App){
    queue(s);
    s.automation.start=Some(crate::jobs::now()+3600);
    s.automation.after=crate::automation::After::Notify;
    s.toggle_queue_tools();
    s.settings.speed_limit=1024;
}

pub fn queue(s: &mut App) {
    *s = app();
    let running = job(s, "nereus", "https://tidal.com/track/441821360", Status::Running);
    describe(s, running, "Golden", "HUNTR/X", "KPop Demon Hunters", "FLAC 24-bit / 48 kHz");
    if let Some(job) = s.jobs.iter_mut().find(|j| j.id == running) {
        job.stage = Some("Downloading audio".into());
        job.progress = Some(0.62);
        job.control.transfer=Some(crate::protocol::Transfer {bytes:16_000_000,total:Some(25_800_000),speed:Some(2_200_000),eta:Some(4)});
    }
    job(s, "hermes", "https://music.amazon.com/tracks/B0FD256Q8F", Status::Queued);
    // A Spotify link Odesli found on Tidal, waiting for Apollo.
    let resolved = job(s, "apollo", "https://listen.tidal.com/track/532554866", Status::Queued);
    describe(s, resolved, "Golden", "HUNTR/X, EJAE, AUDREY NUNA, REI AMI", "", "");
    if let Some(job) = s.jobs.iter_mut().find(|j| j.id == resolved) {
        job.quality = None;
        job.album = None;
        job.resolved = Some(("Odesli".into(), services::detect("open.spotify.com")));
    }
    let done = job(s, "apollo", "https://open.qobuz.com/track/341032040", Status::Done);
    describe(s, done, "Golden", "HUNTR/X", "KPop Demon Hunters", "FLAC CD");
    if let Some(job) = s.jobs.iter_mut().find(|j| j.id == done) {
        job.saved = vec!["C:\\Users\\you\\Music\\Flacora\\HUNTR_X - Golden.flac".into()];
        job.log = vec!["Tags written with cover art".into(), "Saved C:\\Users\\you\\Music\\Flacora\\HUNTR_X - Golden.flac (25579798 bytes)".into()];
    }
    let failed = job(s, "apollo", "https://www.deezer.com/track/1", Status::Failed("FLAC is not available for this track".into()));
    if let Some(job) = s.jobs.iter_mut().find(|j| j.id == failed) {
        job.log = vec!["Deezer track: Unknown".into(), "Error: FLAC is not available for this track".into()];
        job.show_log = true;
    }
    s.url = TextEdit::new("https://tidal.com/track/441821360");
}

/// A failed job whose log is long enough to be virtualized, with Details closed.
pub fn queue_long_log(s: &mut App) {
    queue(s);
    let job = s.jobs.iter_mut().find(|j| j.id == 5).unwrap();
    job.show_log = false;
    job.log = (1..=40).map(|i| format!("CloakBrowser: {}% of 526 MB", i * 2)).collect();
    job.log.push("Error: FLAC is not available for this track".into());
}

pub fn queue_actions(s: &mut App) {
    queue(s);
    s.queue_menu_open = true;
}

pub fn queue_cancel_confirmation(s: &mut App) {
    queue(s);
    s.confirm_action = Some(crate::app::ConfirmAction::CancelAll);
}

pub fn queue_indeterminate(s: &mut App) {
    queue(s);
    let job = &mut s.jobs[0];
    job.progress = None;
    job.stage = Some("Getting a download token".into());
}

pub fn downloader_names(s: &mut App) {
    *s = app();
    let id = job(s, "nereus", "https://music.amazon.com/tracks/example", Status::Running);
    describe(s, id, "ByB WOW", "KAROL G, Judeline & rusowsky", "ByB WOW", "");
    let job = s.jobs.iter_mut().find(|job| job.id == id).unwrap();
    job.extension.manifest.id = "hera".into();
    job.extension.manifest.name = "Hera".into();
    job.extension.manifest.description = "hera.example".into();
    job.quality = None;
    job.stage = Some("Verifying with Hera".into());
    job.resolved = Some(("Odesli".into(), services::detect("open.spotify.com")));
    job.log = vec!["Checking the stream".into()];
}

pub fn queue_recovered(s: &mut App) {
    queue(s);
    s.queue_paused = true;
    s.jobs[0].handle = None;
    s.jobs[0].status = Status::Interrupted;
    s.jobs[0].progress = None;
    s.jobs[0].stage = None;
}

pub fn queue_recovery_error(s: &mut App) {
    home(s);
    s.queue_error = Some("Another window is using the saved queue. Close it and retry recovery.".into());
}

pub fn queue_retrying(s: &mut App) {
    queue(s);
    let job = &mut s.jobs[0];
    job.handle = None;
    job.status = Status::WaitingRetry;
    job.control.retry_at = Some(crate::jobs::now()+45);
    job.control.auto_attempts = 1;
    job.control.failure = Some(crate::protocol::Failure { code: "rate_limited".into(), message: "The service asked to retry later".into(), retryable: true, retry_after: Some(45) });
}

pub fn queue_save_recovery(s: &mut App) {
    queue(s);
    s.jobs.truncate(1);
    let job = &mut s.jobs[0];
    job.handle = None;
    job.status = Status::Failed("The destination folder is not writable".into());
    job.output=PathBuf::from("C:/Music");
    job.control.failure = Some(crate::protocol::Failure::new("storage", "The destination folder is not writable"));
    job.control.recovery = Some(crate::recovery::SavedOutput {
        directory: Some(PathBuf::from("C:/Music/.flacora-recovery")), source_output: PathBuf::from("C:/Music"), files: vec!["C:/Music/.flacora-recovery/Golden.flac".into()],
    });
}

/// Odesli found a Spotify link on Tidal, Deezer, and Amazon Music; the user picks.
pub fn choose(s: &mut App) {
    *s = app();
    let id = job(s, "odesli", "https://open.spotify.com/track/1CPZ5BxNNd0n0nF4Orb9JS", Status::Running);
    describe(s, id, "Golden", "HUNTR/X, EJAE, AUDREY NUNA, REI AMI", "", "");
    if let Some(job) = s.jobs.iter_mut().find(|j| j.id == id) {
        job.quality = None;
        job.album = None;
        job.handle = Some(JobHandle::detached());
    }
    let links = r#"@flacora {"event":"links","links":{"Tidal":"https://listen.tidal.com/track/532554866","Deezer":"https://www.deezer.com/track/3412534581","Amazon Music":"https://music.amazon.com/tracks/B0FGGSTFL2","Pandora":"https://www.pandora.com/TR:1","Spotify":"https://open.spotify.com/track/1CPZ5BxNNd0n0nF4Orb9JS"}}"#;
    s.apply(crate::app::Msg::Job(id, crate::runner::JobEvent::Line(links.into())));
    s.apply(crate::app::Msg::Job(id, crate::runner::JobEvent::Exit(Ok(0))));
}

pub fn light(s: &mut App) {
    queue(s);
    s.settings.theme = Theme::Light;
}

/// A Spotify link without Odesli installed: Flacora offers to install it.
pub fn missing(s: &mut App) {
    *s = app();
    s.installed.retain(|i| i.manifest.id != "odesli");
    s.url = TextEdit::new("https://open.spotify.com/track/1CPZ5BxNNd0n0nF4Orb9JS");
}

/// A Spotify link with Odesli installed.
pub fn spotify(s: &mut App) {
    *s = app();
    s.url = TextEdit::new("https://open.spotify.com/track/1CPZ5BxNNd0n0nF4Orb9JS");
}

/// A Spotify link with both Odesli and Squigly installed: the user picks the resolver.
pub fn resolvers(s: &mut App) {
    spotify(s);
    s.installed.push(installed("squigly"));
    s.installed.sort_by_key(|i| i.manifest.name.to_lowercase());
}

pub fn fresh(s: &mut App) {
    *s = app();
    s.installed.clear();
    s.history.clear();
}

pub fn library(s: &mut App) {
    *s = app();
    s.page = Page::Library;
}

pub fn library_search(s: &mut App) {
    library(s);
    s.search = TextEdit::new("Deezer");
}

pub fn library_single(s: &mut App) {
    library(s);
    s.history.truncate(1);
}

pub fn library_overflow(s: &mut App) {
    library(s);
    s.history = s.history.iter().cycle().take(16).cloned().collect();
}

pub fn library_lookups(s: &mut App) {
    library(s);
    s.history[0].url = "https://tidal.com/track/441821360".into();
    s.installed.extend([
        "betterlyrics", "lrclib", "lrc-red", "lyricsplus", "musixmatch", "musicbrainz",
        "spotify-web", "tidal-web", "deezer-web", "qobuz-web", "amazon-web",
    ].map(installed));
}

pub fn library_outdated_metadata(s: &mut App) {
    library_lookups(s);
    let web = s.installed.iter_mut().find(|i| i.manifest.id == "tidal-web").unwrap();
    web.manifest.version = "1.0.0".into();
    web.manifest.writes_tags = false;
}

pub fn library_sources(s: &mut App) {
    library_lookups(s);
    let legacy = &mut s.history[3];
    legacy.service.clear();
    legacy.url = "https://open.spotify.com/track/1CPZ5BxNNd0n0nF4Orb9JS".into();
}

pub fn library_albums(s:&mut App) {
    library(s);
    s.browse.open=true;
    s.browse.group=crate::library::browse::Group::Albums;
    for (i,e) in s.history.iter_mut().enumerate(){
        e.title=["Golden","How It's Done","Takedown","Golden"][i].into();
        e.files=vec![format!("C:/Music/{i}.flac")];
        e.audio.bits=if i==0 {24}else{16};
        e.audio.sample_rate=if i==0 {96000}else{44100};
        e.audio.track=1+(i%3) as u32;
        e.audio.tracks=14;
        e.audio.duration_ms=180000;
        e.quality=e.audio.quality();
    }
}

pub fn library_hires(s:&mut App){
    library_single(s);
    s.history[0].url="https://tidal.com/track/441821360".into();
    s.history[0].audio.bits=16;
    s.history[0].quality="FLAC 16-bit".into();
    s.toggle_track_inspector(s.history[0].date,s.history[0].files[0].clone());
}

pub fn library_upgrade(s:&mut App) {
    library_albums(s);
    s.browse.open=false;
    s.history.swap(3,0);
    s.toggle_track_inspector(s.history[0].date,s.history[0].files[0].clone());
    s.browse.upgrade=Some(crate::library::upgrade::Upgrade{target:s.history[0].files[0].clone(),source:s.history[3].files[0].clone()});
}

pub fn tag_editor(s:&mut App){
    library_single(s);
    s.editor.files=s.history[0].files.clone();
    s.editor.original=["Golden","HUNTR/X","KPop Demon Hunters","Various Artists","2025","Pop","1","1","14",""].map(String::from).into();
    s.editor.draft=s.editor.original.iter().map(TextEdit::new).collect();
}

pub fn art_editor(s:&mut App){
    tag_editor(s);s.editor.tab=1;
}

pub fn gain_editor(s:&mut App){
    tag_editor(s);s.editor.tab=2;s.editor.album_gain=true;
}

pub fn mini_player(s:&mut App) {
    library_albums(s);
    s.browse.open=false;
    s.play_file(&s.history[0].files[0].clone());
    s.seek_audio(64.);
}

pub fn library_grid(s:&mut App){
    library_albums(s);
    s.browse.grid=true;
}

pub fn library_scanning(s: &mut App) {
    library(s);
    s.scanning = true;
}

pub fn library_local_lyrics(s: &mut App) {
    library(s);
    s.history[0].verification = Some("Audio checksum verified".into());
    let file = s.history[0].files[0].clone();
    s.history.truncate(1);
    s.library_files.insert(file.clone(), crate::library::SidecarInfo {
        exists: true,
        sidecars: vec![("LRC".into(), file.replace(".flac", ".lrc"))],
    });
    s.track_inspector = Some((s.history[0].date, file.clone()));
    s.track_specs.insert(file.clone(), Some(crate::library::TrackSpecs {
        path: file, size_bytes: 28_420_000, sample_rate: Some(48_000), bits_per_sample: Some(24),
        channels: Some(2), duration_secs: Some(194), ..Default::default()
    }));
}

pub fn library_batch(s: &mut App) {
    library_lookups(s);
    s.history[0].files = vec!["C:/Users/you/Music/Flacora/HUNTR_X - Golden (Tidal).flac".into()];
    s.history[1].files = vec!["C:/Users/you/Music/Flacora/HUNTR_X - Golden (Missing).flac".into()];
    s.library_files.insert(
        s.history[0].files[0].clone(),
        crate::library::SidecarInfo {
            exists: true,
            sidecars: vec![("LRC".into(), "C:/Users/you/Music/Flacora/HUNTR_X - Golden (Tidal).lrc".into())],
        },
    );
    s.library_files.insert(
        s.history[1].files[0].clone(),
        crate::library::SidecarInfo { exists: false, sidecars: Vec::new() },
    );
    s.library_select_mode = true;
    s.library_selected.insert(App::entry_selection_key(&s.history[0]));
    s.library_selected.insert(App::entry_selection_key(&s.history[2]));
}

pub fn lookup_picker(s: &mut App) {
    library_lookups(s);
    let track = &s.history[0];
    s.lookup_picker = track.flac_file().map(|file| (track.date, file.to_owned()));
}

pub fn catalog_results(s: &mut App) {
    *s = app();
    s.page = Page::Catalog;
    s.installed.extend(["deezer-web", "spotify-web", "tidal-web", "qobuz-web", "amazon-web"].map(installed));
    s.catalog.provider = Some("deezer-web".into());
    s.catalog.input = TextEdit::new("Golden");
    s.catalog.result = Some(crate::catalog::ResultPage {
        title: "Results for Golden".into(),
        note: String::new(),
        next: Some("50".into()),
        artwork: None,
        sections: Vec::new(),
        items: vec![
            crate::catalog::Item {
                kind: crate::catalog::Kind::Track,
                title: "Golden".into(),
                detail: "HUNTR/X".into(),
                url: "https://www.deezer.com/track/3412534581".into(),
                artwork: Some("https://example.com/track-art.jpg".into()),
            },
            crate::catalog::Item {
                kind: crate::catalog::Kind::Album,
                title: "KPop Demon Hunters".into(),
                detail: "Soundtrack from the Netflix Film".into(),
                url: "https://www.deezer.com/album/771853201".into(),
                artwork: Some("https://example.com/album-art.jpg".into()),
            },
            crate::catalog::Item {
                kind: crate::catalog::Kind::Artist,
                title: "KPop Demon Hunters Cast".into(),
                detail: String::new(),
                url: "https://www.deezer.com/artist/330311461".into(),
                artwork: None,
            },
        ],
    });
}

pub fn catalog_collection(s:&mut App) {
    catalog_results(s);
    s.catalog.fixture_collection("https://www.deezer.com/playlist/1234567");
    let result=s.catalog.result.as_mut().unwrap();
    result.title="Road Trip".into();
    result.items.truncate(1);
    result.next=None;
    for (i,title) in ["How It's Done","Takedown","Soda Pop"].iter().enumerate() {
        result.items.push(crate::catalog::Item {kind:crate::catalog::Kind::Track,title:title.to_string(),
            detail:"HUNTR/X".into(),url:format!("https://www.deezer.com/track/{}",i+100),artwork:None});
    }
    s.history[0].source_url=result.items[0].url.clone();
    s.history[1].url=result.items[2].url.clone();
    s.save_later(1);
}

pub fn catalog_saved(s:&mut App) {
    catalog_collection(s);
    s.collect_catalog(crate::catalog::shelf::Action::Save);
    s.remember_query("Golden");
    s.info=None;
    s.catalog.shelf.open=true;
    s.catalog.shelf.tab=1;
}

pub fn catalog_idle(s: &mut App) {
    *s = app();
    s.page = Page::Catalog;
    s.installed.extend(["deezer-web", "spotify-web", "tidal-web"].map(installed));
}

pub fn catalog_with_resolver_sources(s: &mut App) {
    catalog_idle(s);
    s.installed.extend(["apple-web", "ytmusic-web"].map(installed));
    s.catalog.select_provider("apple-web".into());
}

pub fn catalog_batch(s: &mut App) {
    catalog_results(s);
    s.installed.push(installed("squigly"));
    s.catalog.select_provider("spotify-web".into());
    let items: Vec<_> = (1..=50).map(|track| crate::catalog::Item {
        kind: crate::catalog::Kind::Track,
        title: format!("Sample Track {track}"),
        detail: "Sample Artist".into(),
        url: format!("https://open.spotify.com/track/{track:022}"),
        artwork: None,
    }).collect();
    s.catalog.selected = items.iter().map(|item| item.url.clone()).collect();
    s.catalog.result = Some(crate::catalog::ResultPage {
        title: "Sample Playlist".into(),
        note: String::new(),
        next: None,
        artwork: None,
        sections: Vec::new(),
        items,
    });
}

pub fn catalog_link(s: &mut App) {
    *s = app();
    s.installed.push(installed("deezer-web"));
    s.url = TextEdit::new("https://www.deezer.com/us/album/771853201");
}

pub fn catalog_feed(s: &mut App) {
    catalog_overflow(s);
    s.catalog.input = TextEdit::default();
    let page = s.catalog.result.as_mut().unwrap();
    page.title = "Deezer Charts".into();
    page.next = None;
    page.sections = [(crate::catalog::Kind::Track, "Top Tracks"), (crate::catalog::Kind::Album, "Top Albums"),
        (crate::catalog::Kind::Artist, "Top Artists")].into_iter().map(|(kind, title)| crate::catalog::FeedSection {
        title: title.into(),
        urls: page.items.iter().filter(|item| item.kind == kind).map(|item| item.url.clone()).collect(),
    }).collect();
}

pub fn catalog_spotify_feed(s: &mut App) {
    catalog_batch(s);
    s.installed.extend(["apple-web", "ytmusic-web"].map(installed));
    s.installed.sort_by_key(|extension| extension.manifest.name.to_lowercase());
    s.catalog.provider = None;
    s.catalog.input = TextEdit::default();
    s.catalog.selected.clear();
    let page = s.catalog.result.as_mut().unwrap();
    page.title = "Spotify Home".into();
    page.items.truncate(12);
    page.sections = vec![crate::catalog::FeedSection {
        title: "Featured Tracks".into(),
        urls: page.items.iter().map(|item| item.url.clone()).collect(),
    }];
}

pub fn catalog_overflow(s: &mut App) {
    catalog_results(s);
    let result = s.catalog.result.as_mut().unwrap();
    result.items.extend((4..=12).map(|number| crate::catalog::Item {
        kind: crate::catalog::Kind::Track,
        title: format!("Sample Track {number}"),
        detail: "Sample Artist".into(),
        url: format!("https://www.deezer.com/track/{number}"),
        artwork: None,
    }));
}

pub fn catalog_missing_extension(s: &mut App) {
    catalog_overflow(s);
    s.installed.retain(|extension| extension.manifest.id != "spotify-web");
    s.catalog.input = TextEdit::new("https://open.spotify.com/artist/06HL4z0CvFAxyc27GXpf02");
    s.submit_catalog();
}

pub fn lookup_queue(s: &mut App) {
    library_lookups(s);
    s.enqueue_lookup(0, "musixmatch");
    let job = &mut s.jobs[0];
    job.status = Status::Done;
    job.saved.push(job.lookup_file.as_ref().unwrap().with_extension("lrc").to_string_lossy().into_owned());
}

pub fn embedded_lyrics_queue(s: &mut App) {
    lookup_queue(s);
    s.jobs[0].lyrics.embed = true;
    s.jobs[0].lyrics_outcome = Some(crate::lyrics::Outcome::Embedded);
}

/// Installed extensions across all categories, including Athena's live services.
pub fn extensions_page(s: &mut App) {
    *s = app();
    s.page = Page::Extensions;
    s.installed.extend(["athena", "poseidon", "squigly", "betterlyrics", "lrclib", "lyricsplus", "musixmatch", "musicbrainz"].map(installed));
    let legacy_status = r#"@flacora {"event":"services","services":["Qobuz","Amazon Music","Yandex Music"]}"#;
    let Some(crate::protocol::Event::Services(services)) = crate::protocol::parse(legacy_status) else {
        unreachable!("valid status fixture");
    };
    s.extension_status.insert("athena".into(), ExtensionStatus::Services(services));
}

/// Newer versions are fixture data; the public Gist is never modified.
pub fn extension_details(s:&mut App) {
    extension_updates_available(s);
    s.extension_details=Some("apollo".into());
    s.extension_versions.notes.insert("apollo".into(),"Improved progress reporting and reliability on interrupted transfers.".into());
    s.settings.stats.insert("apollo".into(),crate::management::Stats{passed:19,failed:1,speed_sum:40*1024*1024,transfers:10});
    s.settings.disabled.insert("hermes".into());
    s.installed.iter_mut().find(|i|i.manifest.id=="apollo").unwrap().manifest.sha256=Some(Default::default());
}

pub fn extension_updates_available(s: &mut App) {
    extensions_page(s);
    let versions = crate::extension_updates::parse(br#"{"schema_version":1,"extensions":{"hermes":{"version":"1.0.3"},"apollo":{"version":"1.1.0"},"nereus":{"version":"1.0.2"}}}"#).unwrap();
    s.apply(crate::app::Msg::ExtensionVersionsChecked(Ok(versions)));
}

pub fn extension_updates_light(s: &mut App) {
    extension_updates_available(s);
    s.settings.theme = Theme::Light;
}

pub fn extension_updates_current(s: &mut App) {
    extensions_page(s);
    let versions = s.installed.iter().map(|item| {
        (item.manifest.id.clone(), semver::Version::parse(&item.manifest.version).expect("valid fixture version"))
    }).collect::<crate::extension_updates::Versions>();
    s.apply(crate::app::Msg::ExtensionVersionsChecked(Ok(versions)));
}

pub fn extension_updates_failed(s: &mut App) {
    extension_updates_available(s);
    s.apply(crate::app::Msg::ExtensionVersionsChecked(Err("offline fixture".into())));
}

pub fn extension_updates_checking(s: &mut App) {
    extensions_page(s);
    s.check_extension_updates();
}

pub fn extensions_empty(s: &mut App) {
    fresh(s);
    s.page = Page::Extensions;
}

pub fn extensions_remove_confirmation(s: &mut App) {
    extensions_page(s);
    s.confirm_action = Some(crate::app::ConfirmAction::RemoveAllExtensions);
}

pub fn extensions_dropping(s: &mut App) {
    extensions_page(s);
    s.drop_over = true;
}

pub fn extensions_installing(s: &mut App) {
    extensions_page(s);
    s.importing = 1;
}

pub fn extension_badges(s: &mut App) {
    *s = app();
    s.page = Page::Extensions;
    s.installed = [
        "betterlyrics", "lrc-red", "lrclib", "lyricsplus", "musixmatch",
        "apollo", "poseidon", "musicbrainz", "spotify-web", "odesli",
    ].map(installed).into();
}

pub fn extension_lyrics(s: &mut App) {
    extension_badges(s);
    s.extension_filter = Some(extensions::Kind::Lyrics);
}

pub fn extension_metadata_badges(s: &mut App) {
    extension_badges(s);
    s.extension_filter = Some(extensions::Kind::Metadata);
}

pub fn extension_status(s: &mut App) {
    *s = app();
    s.page = Page::Extensions;
    s.installed = ["hermes", "athena", "odesli", "musicbrainz", "betterlyrics", "musixmatch"].map(installed).into();
    s.extension_status.extend([
        ("hermes".into(), ExtensionStatus::Online),
        ("athena".into(), ExtensionStatus::Services(Vec::new())),
        ("odesli".into(), ExtensionStatus::Unknown("The status endpoint returned HTTP 403.".into())),
        ("musicbrainz".into(), ExtensionStatus::Online),
        ("betterlyrics".into(), ExtensionStatus::Degraded),
        ("musixmatch".into(), ExtensionStatus::Services(vec!["Musixmatch".into()])),
    ]);
}

pub fn extension_offline_order(s: &mut App) {
    *s = app();
    s.page = Page::Extensions;
    s.installed = ["apollo", "athena", "poseidon", "zeus", "odesli"].map(installed).into();
    s.extension_status.extend([
        ("apollo".into(), ExtensionStatus::Offline("The status endpoint returned HTTP 502.".into())),
        ("athena".into(), ExtensionStatus::Services(Vec::new())),
        ("poseidon".into(), ExtensionStatus::Online),
        ("zeus".into(), ExtensionStatus::Services(vec!["Tidal".into()])),
    ]);
}

pub fn extension_offline_details(s: &mut App) {
    extension_offline_order(s);
    s.extension_status_details = Some("apollo".into());
}

pub fn extension_options(s: &mut App) {
    *s = app();
    s.page = Page::Extensions;
    s.installed = ["hermes", "zeus", "nereus", "odesli"].map(installed).into();
    s.extension_settings = Some("nereus".into());
    s.url = TextEdit::new("https://tidal.com/track/441821360");
}

pub fn cover_art_size(s: &mut App) {
    *s = app();
    s.page = Page::Extensions;
    s.installed = ["qobuz-web", "tidal-web"].map(installed).into();
    s.extension_settings = Some("qobuz-web".into());
}

pub fn settings(s: &mut App) {
    *s = app();
    s.page = Page::Settings;
    s.installed.extend(["athena", "zeus", "squigly"].map(installed));
}

pub fn settings_default_dropdown(s: &mut App) {
    settings(s);
    s.settings.preferred.insert("tidal".into(), "nereus".into());
    s.settings_picker_open = Some("tidal");
}

pub fn settings_live_defaults(s: &mut App) {
    settings(s);
    s.extension_status.insert("athena".into(), ExtensionStatus::Services(vec!["Tidal".into()]));
    s.settings_picker_open = Some("tidal");
}

pub fn settings_customized(s: &mut App) {
    auto_tag_settings(s);
    s.settings.layout = crate::output::Layout {
        filename: crate::output::Filename::TitleArtist,
        folders: crate::output::Folders::ArtistAlbum,
        template: String::new(),
    };
    s.settings.theme = Theme::Dark;
    s.settings.theme_preset = ThemePreset::Stone;
    s.settings.max_concurrent_jobs = 3;
    s.settings.preferred.extend([
        ("qobuz".into(), "zeus".into()),
        ("tidal".into(), "apollo".into()),
        (crate::app::RESOLVER_KEY.into(), "odesli".into()),
    ]);
}

pub fn settings_reset_downloads(s: &mut App) {
    settings_customized(s);
    s.confirm_action = Some(crate::app::ConfirmAction::ResetDownloadSettings);
}

pub fn settings_matcha(s: &mut App) {
    settings(s);
    s.settings.theme = Theme::Light;
    s.settings.theme_preset = ThemePreset::Matcha;
}

pub fn settings_update_available(s: &mut App) {
    settings(s);
    let current = semver::Version::parse(crate::updates::CURRENT_VERSION).unwrap();
    let release = semver::Version::new(current.major, current.minor + 1, 0);
    s.available_update = crate::updates::from_tag(&format!("v{release}")).unwrap();
}

pub fn output_settings(s: &mut App) {
    settings(s);
    s.settings.layout = crate::output::Layout { filename: crate::output::Filename::TitleArtist, folders: crate::output::Folders::ArtistAlbum, template: String::new() };
}

pub fn template_settings(s: &mut App) {
    settings(s);
    s.set_output_layout(crate::output::Layout {filename: crate::output::Filename::Custom, ..Default::default()});
}

pub fn numbered_output_settings(s: &mut App) {
    settings(s);
    s.settings.layout = crate::output::Layout {
        filename: crate::output::Filename::NumberedArtistTitle,
        folders: crate::output::Folders::TrackArtistAlbum,
        template: String::new(),
    };
}

pub fn auto_tag_available_settings(s: &mut App) {
    settings(s);
    s.installed.push(installed("tidal-web"));
}

pub fn lyrics_settings(s: &mut App) {
    auto_tag_settings(s);
    s.installed.extend(["lrclib", "musixmatch"].map(installed));
    s.settings.lyrics.provider = Some("lrclib".into());
    s.settings.lyrics.embed = true;
}

pub fn auto_tag_settings(s: &mut App) {
    auto_tag_available_settings(s);
    s.settings.auto_tag = true;
}

pub fn settings_without_ffmpeg(s: &mut App) {
    settings(s);
    if let Some(tools) = &mut s.tools {
        tools.ffmpeg = None;
    }
}

pub fn settings_without_browser(s: &mut App) {
    settings(s);
    if let Some(tools) = &mut s.tools {
        tools.browser = None;
    }
}

pub fn settings_helper_overrides(s: &mut App) {
    settings(s);
    s.settings.helpers.ffmpeg_dir = Some(PathBuf::from("C:/Tools/FFmpeg/bin"));
    s.settings.helpers.browser_executable = Some(PathBuf::from("C:/Tools/CloakBrowser/chrome.exe"));
    s.tools = Some(Tools { ffmpeg: Some("9.0".into()), ffmpeg_managed: None, browser: Some("Custom".into()) });
}

fn helper_build(version: &str, names: &[&str]) -> crate::helpers::Build {
    crate::helpers::Build {
        version: version.into(),
        assets: names.iter().map(|name| crate::helpers::Asset {
            name: (*name).into(),
            url: format!("https://example.com/{name}"),
            size: 1,
            sha256: "0".repeat(64),
        }).collect(),
    }
}

/// Newer FFmpeg and CloakBrowser builds than the ones in `settings`.
pub fn settings_helper_updates_latest() -> crate::helpers::Latest {
    crate::helpers::Latest {
        ffmpeg: Some(helper_build("9.1", &["ffmpeg-windows.zip", "ffprobe-windows.zip"])),
        browser: Some(helper_build("159.0.8154.58.1", &["cloakbrowser-159.0.8154.58.1-windows-x64.zip"])),
    }
}

pub fn settings_helper_updates(s: &mut App) {
    settings(s);
    s.helper_latest = Some(settings_helper_updates_latest());
}

pub fn settings_helper_updating(s: &mut App) {
    settings_helper_updates(s);
    s.helper_installs.insert(crate::helpers::Helper::Browser, 0.42);
}

pub fn flac_checker_empty(s: &mut App) {
    *s = app();
    s.page = Page::FlacChecker;
}

pub fn flac_checker_dragging(s: &mut App) {
    flac_checker_empty(s);
    s.flac_drop_over = true;
}

pub fn flac_checker_results(s: &mut App) {
    use crate::flac_checker::{Entry, Report, SPECTROGRAM_BANDS, Spectrogram};
    flac_checker_empty(s);
    let spectrum = |limit| {
        let columns = (0..240).map(|time| std::array::from_fn(|band| {
            if band >= limit { return 0; }
            let mix = ((time * 73 + band * 127 + time * band * 11) % 97) as f32;
            let bass = 218.0 - 141.0 * band as f32 / SPECTROGRAM_BANDS as f32;
            let beat = if time % 12 < 2 { 18.0 } else { 0.0 };
            (bass + beat - 0.60 * mix).clamp(0.0, 255.0) as u8
        })).collect();
        std::sync::Arc::new(Spectrogram::new(198.0, columns))
    };
    let cd = Report {
        sample_rate: 44_100, bits: 16, channels: 2, md5_verified: true, padded_from: None, cutoff_hz: None,
        spectrogram: Some(spectrum(SPECTROGRAM_BANDS)),
    };
    s.flac_checker.entries = vec![
        Entry { path: "01 - Golden.flac".into(), result: Some(Ok(cd.clone())) },
        Entry { path: "02 - How It's Done.flac".into(), result: Some(Ok(Report {
            cutoff_hz: Some(16_000), spectrogram: Some(spectrum(SPECTROGRAM_BANDS * 16_000 / 22_050)), ..cd.clone()
        })) },
        Entry { path: "03 - Takedown.flac".into(), result: Some(Ok(Report { bits: 24, padded_from: Some(16), ..cd })) },
        Entry { path: "04 - Soda Pop.flac".into(), result: Some(Err("The decoded audio does not match the FLAC MD5 checksum.".into())) },
    ];
}

pub fn flac_checker_single_spectrum(s: &mut App) {
    flac_checker_results(s);
    s.flac_checker.entries.truncate(1);
}

pub fn flac_checker_detail(s: &mut App) {
    flac_checker_results(s);
    s.flac_checker.open_detail(1, None);
}

pub fn dropping(s: &mut App) {
    queue(s);
    s.drop_over = true;
}

pub fn imported(s: &mut App) {
    extensions_page(s);
    let extension = installed("zeus");
    let manifest = &extension.manifest;
    let message = format!("Installed {} {} from {}-{}-windows-x64.fext",
        manifest.name, manifest.version, manifest.id, manifest.version);
    s.installed.push(extension);
    s.installed.sort_by_key(|i| i.manifest.name.to_lowercase());
    s.extension_status.insert("zeus".into(), ExtensionStatus::Services(vec!["Amazon Music".into()]));
    s.success(message);
}

pub fn catalog_empty(s: &mut App) {
    *s = app();
    s.page = Page::Catalog;
}

pub fn notifications(s: &mut App) {
    imported(s);
    s.error("broken.fext: This is not a Flacora extension package");
}

pub fn loading(s: &mut App) {
    let mut app = App::default();
    app.paths = Paths { root: PathBuf::from("C:/Users/you/AppData/Local/Flacora") };
    *s = app;
}

pub fn queue_close(s: &mut App) { queue(s); s.confirm_action=Some(crate::app::ConfirmAction::Exit); }
pub fn queue_cleanup(s: &mut App) { queue(s); s.confirm_action=Some(crate::app::ConfirmAction::ClearUnsuccessful); }
pub fn settings_automation(s: &mut App) { settings(s); s.settings.destination_services=vec!["qobuz".into(),"tidal".into(),"deezer".into()]; s.settings.force_destination=true; s.settings.downloader_failover=true; }

pub fn choose_ambiguous(s: &mut App) { choose(s); s.jobs[0].control.ambiguous=true; }
pub fn downloads_batch_policy(s: &mut App) { downloads_batch_input(s); s.settings.destination_services=vec!["qobuz".into(),"tidal".into()]; s.use_saved_batch_policy(); }

pub fn extension_identity_migration(s:&mut App) {
    *s=app();s.page=Page::Extensions;
    let mut previous=installed("hera");previous.manifest.id="previous-downloader".into();previous.manifest.name="Previous Downloader".into();
    s.installed=vec![previous.clone()];
    s.settings.preferred.insert("tidal".into(),"previous-downloader".into());
    s.settings.options.insert("previous-downloader/quality".into(),"hires".into());
    job(s,"hera","https://tidal.com/track/1",Status::Failed("Previous Downloader was interrupted".into()));
    s.jobs[0].extension=previous;s.jobs[0].option_values.insert("quality".into(),"hires".into());
    let mut updated=installed("hera");updated.manifest.legacy_fingerprints=vec![extensions::identity_fingerprint("previous-downloader"),extensions::identity_fingerprint("Previous Downloader")];
    s.apply(crate::app::Msg::Imported(PathBuf::from("hera.fext"),Ok(Box::new(updated))));
}
