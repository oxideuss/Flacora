//! The Extensions page.

use super::support::*;
use crate::app::{App, ConfirmAction, Link, Msg, Page, SaveState};
use crate::compat::{Effect, Tx};
use crate::extension_updates::{self, CheckState};
use crate::extensions::{self, Kind};
use crate::fixtures;
use crate::jobs::Status;
use crate::store::{self, ExtensionStatus, Settings};
use crate::ui::theme::{ISLAND_GAP, MIN_WINDOW, SIDEBAR};
use cpui::{Key, Rect};
use cpui_test::{Harness, Role};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const RENTRY: &str = "https://rentry.org/flacora";

/// Presses the filter of `kind` above the list.
fn open_kind(harness: &mut Harness<App>, kind: Kind) {
    harness.frame();
    let filter = format!("{} (", kind.label());
    let labels = harness.all(Role::Label);
    let at = labels.iter().find(|label| label.name().is_some_and(|name| name.starts_with(&filter)));
    harness.click_at(at.unwrap_or_else(|| panic!("no filter for {}", kind.label())).center());
    harness.advance(Duration::from_millis(500));
}

/// The ids of the listed extensions, from top to bottom.
fn listed(harness: &mut Harness<App>) -> Vec<String> {
    let mut tiles: Vec<(f32, String)> =
        keys(harness).iter().filter_map(|(key, rect)| Some((rect.y, key.strip_prefix("kind-")?.to_owned()))).collect();
    tiles.sort_by(|a, b| a.0.total_cmp(&b.0));
    tiles.into_iter().map(|(_, id)| id).collect()
}

/// Whether the last frame has a text that reads exactly `text`.
fn reads(harness: &Harness<App>, text: &str) -> bool {
    harness.all(Role::Label).iter().any(|label| label.name() == Some(text))
}

/// The texts beside the kind tile of `id`: its name, version, services and status.
fn row_labels(harness: &mut Harness<App>, id: &str) -> Vec<(String, Rect)> {
    let tile = key_rect(harness, &format!("kind-{id}"));
    let labels = harness.all(Role::Label);
    let beside = |rect: &Rect| {
        let middle = rect.y + rect.h / 2.0;
        rect.x > tile.x && middle > tile.y - 7.0 && middle < tile.y + tile.h + 7.0
    };
    labels.iter().filter(|label| beside(&label.rect())).map(|label| (label.name().unwrap_or_default().to_owned(), label.rect())).collect()
}

fn row_texts(harness: &mut Harness<App>, id: &str) -> Vec<String> {
    row_labels(harness, id).into_iter().map(|(text, _)| text).collect()
}

/// The colour of the pixel at `at`.
fn color(harness: &Harness<App>, at: (f32, f32)) -> u32 {
    let shot = harness.snapshot();
    shot.pixels[at.1 as usize * shot.width as usize + at.0 as usize] & 0xFF_FFFF
}

/// Lets the app work in the background, with its data in `root`.
fn connect(harness: &mut Harness<App>, root: &Path) {
    harness.app.paths.root = root.to_path_buf();
    harness.app.link = Some(Link::new(Arc::new(|| {})));
}

/// Leaves the installed extensions nothing to check online, so a check ends without the network.
fn without_endpoints(app: &mut App) {
    for item in &mut app.installed {
        item.manifest.status.clear();
        item.manifest.description.clear();
        item.manifest.status_url = None;
    }
}

/// Fills the places for running checks, so those a test starts wait until [`answer_check`].
fn hold_checks(harness: &mut Harness<App>) {
    for place in 0..4 {
        harness.app.checking.insert(format!("held-{place}"), 0);
    }
}

/// Ends the running or waiting check of `id` with `status`.
fn answer_check(harness: &mut Harness<App>, id: &str, status: ExtensionStatus) {
    let waiting = harness.app.status_queue.len();
    harness.app.status_queue.retain(|queued| queued != id);
    if harness.app.status_queue.len() < waiting {
        harness.app.checking.insert(id.to_owned(), 0);
    }
    let check = harness.app.checking[id];
    apply(harness, Msg::ExtensionStatus { id: id.into(), check, status });
}

/// Applies `msg` as if it arrived from the background, and shows what it changed. A widget is
/// placed one frame after it first shows.
fn apply(harness: &mut Harness<App>, msg: Msg) {
    harness.app.apply(msg);
    forget_results(harness);
    harness.frame();
    harness.frame();
}

/// Lets checks that run in the background end unheard.
fn forget_results(harness: &mut Harness<App>) {
    if harness.app.link.is_some() {
        harness.app.link = Some(Link::new(Arc::new(|| {})));
    }
}

/// Draws frames until no extension is being checked or removed.
fn finish_background(harness: &mut Harness<App>) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while harness.app.any_checking() || !harness.app.removing.is_empty() {
        assert!(std::time::Instant::now() < deadline, "the background work never ended");
        std::thread::sleep(Duration::from_millis(1));
        harness.frame();
    }
    harness.advance(Duration::from_millis(500));
}

/// The settings kept in the data folder, once they are saved.
fn saved_settings(harness: &mut Harness<App>) -> Settings {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while harness.app.settings_save != SaveState::Idle {
        assert!(std::time::Instant::now() < deadline, "saving the settings never ended");
        std::thread::sleep(Duration::from_millis(1));
        harness.frame();
    }
    store::load_settings(&harness.app.paths)
}

/// Drags files over the window. Headless runs leave the flag to the test, unless a test of
/// `--script` made them read the input as a window does.
fn hover_files(harness: &mut Harness<App>) {
    harness.ctx.input.file_hover = true;
    harness.app.drop_over = true;
    harness.frame();
}

fn drop_files(harness: &mut Harness<App>, files: &[PathBuf]) {
    harness.ctx.input.file_hover = false;
    harness.ctx.input.dropped = files.to_vec();
    harness.frame();
    harness.frame();
}

/// More downloaders than fit the smallest window.
fn many_downloaders(s: &mut App) {
    fixtures::extensions_page(s);
    s.installed.extend(["ares", "artemis", "demeter", "hades", "hera", "triton", "zeus"].map(fixtures::installed));
}

#[test]
fn old_extensions_are_blocked_until_replaced() {
    let mut harness = harness(fixtures::required_extension_updates);
    assert!(shows(&harness, "Update Required"));
    assert!(!has_key(&mut harness, "download"), "a link has nothing to download it");
    click_key(&mut harness, "url");
    harness.key(Key::Enter);
    harness.frame();
    assert!(harness.app.jobs.is_empty());
    harness.app.enqueue();
    assert!(harness.app.jobs.is_empty());
    assert!(harness.app.resolvers_for("open.spotify.com").is_empty());
    assert!(harness.app.catalog_providers().next().is_none());
    assert!(!harness.app.installed.iter().any(|item| item.manifest.supports_lookup()));

    click_key(&mut harness, "open-required-updates");
    assert_eq!(harness.app.page, Page::Extensions);
    assert!(shows(&harness, "4 extensions need an update before use."));
    assert!(row_texts(&mut harness, "apollo").contains(&"Update Required".into()));
    assert!(!has_key(&mut harness, "online-status-apollo"));
    open_kind(&mut harness, Kind::Resolver);
    assert!(row_texts(&mut harness, "odesli").contains(&"Update Required".into()));
    open_kind(&mut harness, Kind::Downloader);
    apply(&mut harness, Msg::Imported("update.fext".into(), Ok(Box::new(fixtures::installed("apollo")))));
    assert!(shows(&harness, "3 extensions need an update before use."));
    assert!(!row_texts(&mut harness, "apollo").contains(&"Update Required".into()));
    assert!(has_key(&mut harness, "online-status-apollo"));
    click_key(&mut harness, "nav-downloads");
    click_key(&mut harness, "download");
    assert_eq!(harness.app.jobs[0].extension.manifest.id, "apollo");
}

#[test]
fn extension_details_disable_routing_and_restore_portable_choices() {
    let mut harness = harness(fixtures::extension_details);
    let routed = |harness: &Harness<App>| harness.app.candidates_for("tidal.com").iter().any(|i| i.manifest.id == "apollo");
    assert!(shows(&harness, "What’s New in v1.1.0"));
    assert!(shows(&harness, "Improved progress reporting and reliability on interrupted transfers."));
    assert!(shows(&harness, "19 of 20 Successful (95%) · 4.00 MiB/s Average"));
    assert!(has_key(&mut harness, "verify-apollo"));
    assert!(row_texts(&mut harness, "hermes").contains(&"Disabled".into()));
    assert!(!has_key(&mut harness, "online-status-hermes"));

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("options.json");
    harness.app.settings.preferred.insert("tidal".into(), "nereus".into());
    harness.app.settings.options.insert("nereus/quality".into(), "hires".into());
    click_key(&mut harness, "backup-options");
    answer_dialog(&mut harness, std::slice::from_ref(&path));
    let data = std::fs::read_to_string(&path).unwrap();
    assert!(data.contains("nereus") && !data.contains("output") && !data.contains("stats"), "{data}");

    assert!(routed(&harness));
    click_key(&mut harness, "enable-apollo");
    assert!(harness.app.settings.disabled.contains("apollo"));
    assert!(row_texts(&mut harness, "apollo").contains(&"Disabled".into()));
    assert!(!routed(&harness), "a disabled extension takes no links");
    harness.app.settings.preferred.insert("tidal".into(), "apollo".into());
    harness.app.settings.options.insert("nereus/quality".into(), "cd".into());

    // Cancelling leaves everything as it is.
    click_key(&mut harness, "restore-options");
    answer_dialog(&mut harness, std::slice::from_ref(&path));
    harness.advance(Duration::from_millis(500));
    harness.click(Role::Button, "Cancel");
    harness.advance(Duration::from_millis(500));
    assert!(harness.app.settings.disabled.contains("apollo") && harness.find(Role::Button, "Restore").is_none());

    click_key(&mut harness, "restore-options");
    answer_dialog(&mut harness, &[path]);
    harness.advance(Duration::from_millis(500));
    assert!(harness.app.settings.disabled.contains("apollo"), "restoring asks first");
    harness.click(Role::Button, "Restore");
    harness.advance(Duration::from_millis(500));
    assert!(!harness.app.settings.disabled.contains("apollo"));
    assert_eq!(harness.app.settings.preferred.get("tidal").map(String::as_str), Some("nereus"));
    assert_eq!(harness.app.settings.options.get("nereus/quality").map(String::as_str), Some("hires"));
    assert!(harness.app.settings.disabled.contains("hermes"), "what the backup had disabled stays so");
    assert!(!row_texts(&mut harness, "apollo").contains(&"Disabled".into()));
    assert!(routed(&harness));
}

#[test]
fn the_details_check_the_sha_256_of_the_installed_files() {
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("program");
    std::fs::write(&program, "abc").unwrap();
    let mut harness = harness(fixtures::extension_details);
    let apollo = harness.app.installed.iter_mut().find(|item| item.manifest.id == "apollo").unwrap();
    apollo.dir = dir.path().to_path_buf();
    apollo.manifest.executable.insert(extensions::platform().into(), "program".into());
    let sum = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    apollo.manifest.sha256 = Some([("program".to_owned(), sum.to_owned())].into());
    click_key(&mut harness, "verify-apollo");
    assert!(shows(&harness, "Apollo passed SHA-256 verification."));

    std::fs::write(&program, "changed").unwrap();
    click_key(&mut harness, "verify-apollo");
    assert!(shows(&harness, "SHA-256 mismatch for program."));
}

#[test]
fn version_updates_are_informational_and_disappear_after_manual_replacement() {
    let mut updates = harness(fixtures::extensions_page);
    let installed = |harness: &Harness<App>| harness.app.installed.iter().map(|i| i.manifest.clone()).collect::<Vec<_>>();
    let before = installed(&updates);
    let feed = extension_updates::parse(br#"{"schema_version":1,"extensions":{"hermes":{"version":"1.0.3"},"nereus":{"version":"1.0.2+same"},"unknown":{"version":"9.0.0"}}}"#).unwrap();
    apply(&mut updates, Msg::ExtensionVersionsChecked(Ok(feed)));
    assert!(has_key(&mut updates, "extension-update-hermes"));
    assert!(updates.find(Role::Button, "v1.0.3 Available").is_some());
    assert!(!has_key(&mut updates, "extension-update-nereus"));
    assert!(reads(&updates, "1 Update Available"));
    assert!(shows(&updates, "Download the updated packages manually"));
    opened();
    for link in ["extension-update-hermes", "open-extension-updates"] {
        click_key(&mut updates, link);
        assert_eq!(opened(), [RENTRY], "{link}");
    }
    assert_eq!(installed(&updates), before);
    assert_eq!(updates.app.importing, 0, "updates install by hand only");

    click_key(&mut updates, "check-extension-updates");
    assert_eq!(updates.app.extension_update_check, CheckState::Checking);
    assert!(shows(&updates, "Checking Extension Versions…"));
    apply(&mut updates, Msg::ExtensionVersionsChecked(Err("offline".into())));
    assert!(has_key(&mut updates, "extension-update-hermes"), "failed checks keep last known information");
    assert!(shows(&updates, "Could not check updates") && shows(&updates, "Previous results are kept."));
    click_key(&mut updates, "retry-extension-updates");
    assert_eq!(updates.app.extension_update_check, CheckState::Checking);

    let mut replacement = fixtures::installed("hermes");
    replacement.manifest.version = "1.0.3".into();
    apply(&mut updates, Msg::Imported("update.fext".into(), Ok(Box::new(replacement))));
    assert!(!has_key(&mut updates, "extension-update-hermes"));
    assert!(row_texts(&mut updates, "hermes").contains(&"v1.0.3".into()));

    let mut current = harness(fixtures::extension_updates_current);
    assert!(keys(&mut current).iter().all(|(key, _)| !key.starts_with("extension-update-")));
    assert!(!shows(&current, "Available") && shows(&current, "Version Information Checked"));
    click_key(&mut current, "check-extension-updates");
    assert_eq!(current.app.extension_update_check, CheckState::Checking);
}

#[test]
fn update_indicators_and_refresh_stay_accessible_at_supported_widths() {
    for size in [(800.0, 600.0), MIN_WINDOW, (1280.0, 820.0), (1920.0, 1080.0)] {
        let mut harness = harness_at(fixtures::extension_updates_available, size);
        let header = [
            "check-extension-status", "check-extension-updates", "download-extensions", "backup-options",
            "restore-options", "install-extension", "remove-all-extensions",
        ];
        let header = header.map(|key| key_rect(&mut harness, key));
        assert!(header.windows(2).all(|pair| pair[0].x + pair[0].w <= pair[1].x), "{size:?}: {header:?}");
        assert!(header[0].x > SIDEBAR && header[6].x + header[6].w < size.0, "{size:?}: {header:?}");
        for id in ["apollo", "hermes"] {
            let row = ["kind", "extension-update", "online-status", "details", "remove"].map(|part| key_rect(&mut harness, &format!("{part}-{id}")));
            assert!(row.windows(2).all(|pair| pair[0].x + pair[0].w <= pair[1].x), "{id} at {size:?}: {row:?}");
            assert!(row[4].x + row[4].w < size.0, "{id} at {size:?}: {row:?}");
        }
        click_key(&mut harness, "check-extension-updates");
        assert!(shows(&harness, "Checking Extension Versions…"));
    }
}

#[test]
fn extensions_lists_local_installs_and_keeps_the_header_actions_visible() {
    let mut empty = harness(fixtures::extensions_empty);
    assert!(has_key(&mut empty, "drop-zone"));
    assert!(listed(&mut empty).is_empty());
    click_key(&mut empty, "nav-downloads");
    click_key(&mut empty, "go-extensions");
    assert_eq!(empty.app.page, Page::Extensions);

    let mut harness = harness_at(many_downloaders, MIN_WINDOW);
    assert!(!has_key(&mut harness, "drop-zone"));
    let shown = listed(&mut harness);
    let downloaders = harness.app.installed.iter().filter(|item| item.manifest.kind == Kind::Downloader);
    let downloaders: Vec<_> = downloaders.map(|item| (item.manifest.id.clone(), item.manifest.name.clone())).collect();
    assert_eq!(shown.len(), downloaders.len());
    for (id, name) in &downloaders {
        assert!(shown.contains(id) && reads(&harness, name), "{id} is listed by its name");
    }
    let install = key_rect(&mut harness, "install-extension");
    let check = key_rect(&mut harness, "check-extension-status");
    assert!(install.x > check.x && install.y == check.y);

    let last = |harness: &mut Harness<App>| key_rect(harness, &format!("kind-{}", downloaders.iter().map(|(id, _)| id).max().unwrap()));
    let before = last(&mut harness);
    harness.scroll_at((600.0, 415.0), 0.0, 2000.0);
    harness.settle();
    let after = last(&mut harness);
    assert!(before.y > after.y && after.y + after.h < MIN_WINDOW.1 - 30.0, "the last row scrolls into view: {before:?} {after:?}");
    assert_eq!(key_rect(&mut harness, "install-extension"), install);
    click_key(&mut harness, "install-extension");
    assert!(harness.app.browsing_packages);
}

#[test]
fn remove_all_requires_confirmation_and_removes_packages_across_filters() {
    let root = tempfile::tempdir().unwrap();
    let mut harness = harness_at(fixtures::extensions_page, MIN_WINDOW);
    connect(&mut harness, root.path());
    let paths = harness.app.paths.clone();
    let ids: Vec<_> = harness.app.installed.iter().map(|item| item.manifest.id.clone()).collect();
    for id in &ids {
        std::fs::create_dir_all(paths.extension(id)).unwrap();
    }
    let data = paths.data("hermes");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("settings"), "keep").unwrap();
    let history = harness.app.history.clone();

    open_kind(&mut harness, Kind::Lyrics);
    click_key(&mut harness, "remove-all-extensions");
    assert!(shows(&harness, &format!("This will uninstall {} installed extensions.", ids.len())));
    harness.key(Key::Enter);
    harness.advance(Duration::from_millis(500));
    assert!(harness.app.confirm_action.is_none(), "Enter keeps the extensions");
    assert!(harness.app.removing.is_empty() && harness.app.installed.len() == ids.len());
    assert!(ids.iter().all(|id| paths.extension(id).is_dir()));
    assert!(harness.find(Role::Button, "Remove All").is_none(), "the question closes");

    click_key(&mut harness, "remove-all-extensions");
    harness.click(Role::Button, "Remove All");
    finish_background(&mut harness);
    assert!(harness.app.installed.is_empty());
    assert!(has_key(&mut harness, "drop-zone") && !has_key(&mut harness, "remove-all-extensions"));
    assert!(harness.app.extension_filter.is_none());
    assert!(ids.iter().all(|id| !paths.extension(id).exists()));
    assert_eq!(std::fs::read_to_string(data.join("settings")).unwrap(), "keep");
    assert_eq!(harness.app.history, history);
}

#[test]
fn remove_all_leads_to_the_downloads_that_need_an_extension() {
    let root = tempfile::tempdir().unwrap();
    let mut harness = harness(|s| {
        fixtures::extensions_page(s);
        s.queue_paused = true;
        fixtures::job(s, "hermes", "https://music.amazon.com/tracks/B00GZKCOQM", Status::Queued);
    });
    connect(&mut harness, root.path());
    let count = harness.app.installed.len();
    assert!(has_key(&mut harness, "remove-apollo") && !has_key(&mut harness, "remove-hermes"), "an extension with a job stays");
    click_key(&mut harness, "remove-all-extensions");
    assert!(shows(&harness, "Finish or cancel the active downloads first."));
    assert!(harness.find(Role::Button, "Remove All").is_none() && harness.find(Role::Button, "Keep Extensions").is_some());

    // The download ends while the question is open: its button must not start removing.
    harness.app.jobs[0].status = Status::Cancelled;
    harness.frame();
    assert!(harness.find(Role::Button, "Remove All").is_none());
    harness.click(Role::Button, "Go to Downloads");
    harness.advance(Duration::from_millis(500));
    assert!(harness.app.page == Page::Downloads && harness.app.confirm_action.is_none());
    assert!(harness.app.removing.is_empty() && harness.app.installed.len() == count);

    // Nothing needs them any more. A download that starts meanwhile still stops the removal.
    click_key(&mut harness, "nav-extensions");
    click_key(&mut harness, "remove-all-extensions");
    harness.app.jobs[0].status = Status::Queued;
    harness.click(Role::Button, "Remove All");
    harness.advance(Duration::from_millis(500));
    assert_eq!(harness.app.confirm_action, Some(ConfirmAction::ExtensionsInUse));
    assert!(harness.app.removing.is_empty() && harness.find(Role::Button, "Go to Downloads").is_some());
}

#[test]
fn remove_all_waits_for_library_lookups() {
    let root = tempfile::tempdir().unwrap();
    let mut harness = harness(fixtures::library_lookup_status);
    connect(&mut harness, root.path());
    let count = harness.app.installed.len();
    click_key(&mut harness, "nav-extensions");
    click_key(&mut harness, "remove-all-extensions");
    assert!(shows(&harness, "Wait for the Library and the Catalog to finish."), "Downloads does not show lookups");
    harness.click(Role::Button, "Remove All");
    harness.advance(Duration::from_millis(500));
    assert!(harness.app.removing.is_empty() && harness.app.installed.len() == count);
}

#[test]
fn old_athena_status_only_shows_current_service_badges() {
    let mut harness = harness(fixtures::extensions_page);
    open_kind(&mut harness, Kind::Downloader);
    let athena = row_texts(&mut harness, "athena");
    assert!(athena.contains(&"Amazon Music".into()) && athena.contains(&"Qobuz".into()), "{athena:?}");
    assert!(!athena.contains(&"Tidal".into()), "a service that is down is left out: {athena:?}");
    assert!(!shows(&harness, "Yandex Music"));
}

#[test]
fn extension_cards_are_alphabetical_within_each_category() {
    let mut harness = harness(fixtures::extensions_page);
    click_key(&mut harness, "nav-downloads");
    click_key(&mut harness, "nav-extensions");
    for (kind, order) in [
        (Kind::Downloader, &["apollo", "athena", "hermes", "nereus", "poseidon"][..]),
        (Kind::Resolver, &["odesli", "squigly"][..]),
        (Kind::Metadata, &["musicbrainz"][..]),
        (Kind::Lyrics, &["betterlyrics", "lrclib", "lyricsplus", "musixmatch"][..]),
    ] {
        open_kind(&mut harness, kind);
        assert_eq!(listed(&mut harness), order);
    }
}

#[test]
fn extension_settings_use_manifest_choices_and_update_the_composer() {
    let mut harness = harness(|s| {
        fixtures::extension_options(s);
        s.extension_settings = None;
    });
    assert!(!has_key(&mut harness, "setting-nereus-quality/segment0"));
    open_kind(&mut harness, Kind::Resolver);
    assert!(has_key(&mut harness, "kind-odesli") && !has_key(&mut harness, "configure-odesli"), "Odesli has no settings");
    open_kind(&mut harness, Kind::Downloader);
    click_key(&mut harness, "configure-nereus");
    click_key(&mut harness, "setting-nereus-quality/segment1");
    assert_eq!(harness.app.settings.options.get("nereus/quality").map(String::as_str), Some("hires"));

    click_key(&mut harness, "configure-zeus");
    assert!(!has_key(&mut harness, "setting-nereus-quality/segment0"), "one extension's settings show at a time");
    click_key(&mut harness, "setting-zeus-region/segment1");
    assert_eq!(harness.app.settings.options.get("zeus/region").map(String::as_str), Some("eu"));

    click_key(&mut harness, "nav-downloads");
    assert_eq!(harness.app.selected().unwrap().manifest.id, "nereus");
    let on = key_rect(&mut harness, "option-quality/segment1");
    let off = key_rect(&mut harness, "option-quality/segment0");
    let fill = |harness: &Harness<App>, rect: Rect| color(harness, (rect.x + 6.0, rect.y + rect.h / 2.0));
    let page = color(&harness, (on.x - 2.0, on.y + on.h / 2.0));
    assert!(fill(&harness, on) != page && fill(&harness, off) == page, "the composer shows the choice");
    let quality = harness.app.selected().unwrap().manifest.options.iter().find(|o| o.key == "quality").unwrap();
    assert_eq!(harness.app.pick_index("nereus", quality), 1);
}

#[test]
fn options_with_many_choices_use_a_dropdown() {
    /// Nereus with a second option of 15 choices.
    fn many_choices(s: &mut App) {
        fixtures::extension_options(s);
        let languages = ["No Translation", "Arabic", "Dutch", "English", "French", "German", "Greek", "Indonesian", "Italian", "Japanese", "Korean", "Spanish", "Thai", "Turkish", "Vietnamese"];
        let nereus = s.installed.iter_mut().find(|i| i.manifest.id == "nereus").unwrap();
        let mut option = nereus.manifest.options[0].clone();
        option.key = "translation".into();
        option.label = "Translation".into();
        let choice = option.choices[0].clone();
        option.choices = languages
            .iter()
            .map(|label| {
                let mut choice = choice.clone();
                choice.value = label.to_lowercase();
                choice.label = (*label).into();
                choice
            })
            .collect();
        option.default = Some(option.choices[0].value.clone());
        nereus.manifest.options.push(option);
    }

    let mut harness = harness_at(many_choices, MIN_WINDOW);
    assert!(has_key(&mut harness, "setting-nereus-quality/segment0"));
    assert!(!has_key(&mut harness, "setting-nereus-translation/segment0"));
    assert!(harness.all(Role::ListBoxOption).is_empty());
    click_key(&mut harness, "setting-nereus-translation");
    assert!(harness.find(Role::ListBoxOption, "English").is_some());
    harness.click(Role::ListBoxOption, "English");
    harness.advance(Duration::from_millis(500));
    assert_eq!(harness.app.settings.options.get("nereus/translation").map(String::as_str), Some("english"));
    assert!(harness.all(Role::ListBoxOption).is_empty(), "choosing closes the list");
    assert!(harness.find(Role::ComboBox, "Translation").is_some());
}

#[test]
fn web_cover_size_is_saved_per_extension() {
    let root = tempfile::tempdir().unwrap();
    let mut harness = harness(fixtures::cover_art_size);
    connect(&mut harness, root.path());
    let picked = |harness: &Harness<App>, id: &str| {
        let provider = harness.app.installed.iter().find(|i| i.manifest.id == id).unwrap();
        harness.app.pick_index(id, &provider.manifest.options[0])
    };
    assert_eq!(picked(&harness, "qobuz-web"), 1);
    assert!(!has_key(&mut harness, "setting-qobuz-web-cover-size/segment2"));
    click_key(&mut harness, "setting-qobuz-web-cover-size/segment0");
    assert_eq!(picked(&harness, "qobuz-web"), 0);
    assert_eq!(picked(&harness, "tidal-web"), 2);
    assert_eq!(saved_settings(&mut harness).options, [("qobuz-web/cover-size".into(), "600".into())].into());
}

#[test]
fn extension_settings_fold_without_moving_the_card_header() {
    let mut harness = harness(|s| {
        fixtures::extension_options(s);
        s.extension_settings = None;
    });
    let trigger = key_rect(&mut harness, "configure-hermes");
    let next = key_rect(&mut harness, "kind-nereus");
    click_key(&mut harness, "configure-hermes");
    assert_eq!(key_rect(&mut harness, "configure-hermes"), trigger);
    let setting = key_rect(&mut harness, "setting-hermes-quality/segment0");
    let moved = key_rect(&mut harness, "kind-nereus");
    assert!(setting.y >= trigger.y + trigger.h && setting.y + setting.h <= moved.y, "the settings open between the rows");
    assert!(moved.y > next.y);
    click_key(&mut harness, "configure-hermes");
    assert_eq!(key_rect(&mut harness, "configure-hermes"), trigger);
    assert_eq!(key_rect(&mut harness, "kind-nereus"), next);
    assert!(!has_key(&mut harness, "setting-hermes-quality/segment0"));
}

#[test]
fn the_empty_extension_drop_zone_highlights_and_yields_to_the_install_button() {
    let mut harness = harness(fixtures::extensions_empty);
    let zone = key_rect(&mut harness, "drop-zone");
    let page = (SIDEBAR + 2.0 * ISLAND_GAP + 1180.0 - ISLAND_GAP) / 2.0;
    assert!((zone.x + zone.w / 2.0 - page).abs() < 1.0, "centred on the page");

    let spot = (zone.x + 60.0, zone.y + 60.0);
    let idle = color(&harness, spot);
    hover_files(&mut harness);
    assert!(reads(&harness, "Drop to Install"));
    assert!(!shows(&harness, "Flacora Extension Packages"), "the zone lights up instead of an overlay");
    assert_ne!(color(&harness, spot), idle);

    let package = PathBuf::from("C:/Downloads/odesli.fext");
    drop_files(&mut harness, std::slice::from_ref(&package));
    assert!(!harness.app.drop_over);
    assert_eq!(harness.app.importing, 1);
    assert!(reads(&harness, "Installing Packages…"));

    apply(&mut harness, Msg::Imported(package, Ok(Box::new(fixtures::installed("odesli")))));
    assert!(!has_key(&mut harness, "drop-zone"));
    assert!(has_key(&mut harness, "install-extension"));
    assert_eq!(listed(&mut harness), ["odesli"]);
}

#[test]
fn both_extension_install_controls_can_browse_and_import_a_local_package() {
    let mut tx = Tx::new();
    App::default().browse_packages(&mut tx);
    let [Effect::Files(options, _)] = &tx.effects[..] else { panic!("the install control asks for files") };
    assert_eq!(options.filters, [("Extension Packages (*.fext)".into(), vec!["fext".into()])]);

    for (scene, key) in [(fixtures::extensions_empty as fn(&mut App), "drop-zone"), (fixtures::extensions_page, "install-extension")] {
        let mut harness = harness(scene);
        click_key(&mut harness, key);
        answer_dialog(&mut harness, &[]);
        assert_eq!(harness.app.importing, 0);

        click_key(&mut harness, key);
        answer_dialog(&mut harness, &["C:/Downloads/legacy.zip".into()]);
        assert_eq!(harness.app.importing, 0);
        assert!(shows(&harness, "Select only .fext extension packages."));

        click_key(&mut harness, key);
        answer_dialog(&mut harness, &["C:/Downloads/zeus.fext".into()]);
        assert_eq!(harness.app.importing, 1);
        assert!(shows(&harness, "Installing"));
    }
}

#[test]
fn populated_extensions_shows_a_drop_overlay_only_while_dragging_packages() {
    let mut harness = harness(fixtures::extensions_page);
    assert!(!shows(&harness, "Drop to Install"));
    drop_files(&mut harness, &["C:/Downloads/song.flac".into()]);
    assert_eq!(harness.app.importing, 0);
    assert!(shows(&harness, "song.flac is not an extension. Drop a .fext file to install one."));

    hover_files(&mut harness);
    assert!(shows(&harness, "Drop to Install") && shows(&harness, "Flacora Extension Packages (.fext)"));
    drop_files(&mut harness, &["C:/Downloads/zeus.fext".into()]);
    assert!(!shows(&harness, "Drop to Install"));
    assert_eq!(harness.app.importing, 1);
    assert!(harness.find(Role::Button, "Installing Packages…").is_some());
    assert!(shows(&harness, "Installing 1 Package…"));
}

#[test]
fn extension_cards_show_kind_tiles_and_hide_lyrics_provider_badges() {
    let mut harness = harness(|s| {
        fixtures::extension_badges(s);
        // Its package has the name of its site.
        s.installed.iter_mut().find(|item| item.manifest.id == "lrc-red").unwrap().manifest.name = "lrc.red".into();
    });
    assert!(harness.app.provider_logos.values().all(|logo| logo.bitmap().is_some()), "embedded logos decode");
    click_key(&mut harness, "nav-downloads");
    click_key(&mut harness, "nav-extensions");

    let mut fills = Vec::new();
    for (kind, id, badges) in [
        (Kind::Downloader, "apollo", &[("apollo", "Qobuz"), ("apollo", "Tidal"), ("apollo", "Deezer"), ("poseidon", "Tidal")][..]),
        (Kind::Metadata, "musicbrainz", &[("musicbrainz", "MusicBrainz"), ("spotify-web", "Spotify")][..]),
        (Kind::Lyrics, "betterlyrics", &[][..]),
        (Kind::Resolver, "odesli", &[("odesli", "Spotify"), ("odesli", "YouTube Music"), ("odesli", "Amazon Music"), ("odesli", "Apple Music")][..]),
    ] {
        open_kind(&mut harness, kind);
        let tile = key_rect(&mut harness, &format!("kind-{id}"));
        let fill = color(&harness, (tile.x + 5.0, tile.y + tile.h / 2.0));
        assert!(!fills.contains(&fill), "{} has a distinct tile color", kind.label());
        fills.push(fill);
        harness.move_to((tile.x + tile.w / 2.0, tile.y + tile.h / 2.0));
        harness.advance(Duration::from_secs(1));
        assert!(reads(&harness, kind.label()), "the tile names its kind {}", kind.label());
        harness.leave();
        harness.advance(Duration::from_millis(500));

        if kind == Kind::Lyrics {
            for (id, name) in [("betterlyrics", "Better Lyrics"), ("lrc-red", "LRC Red"), ("lrclib", "LRCLIB"), ("lyricsplus", "LyricsPlus"), ("musixmatch", "Musixmatch")] {
                let version = format!("v{}", fixtures::installed(id).manifest.version);
                assert_eq!(row_texts(&mut harness, id), [name, version.as_str(), "Not Checked"], "{id} shows its name, not its provider");
            }
        }
        for (id, label) in badges {
            let texts = row_labels(&mut harness, id);
            let (_, title) = texts[0];
            assert!(tile.x + tile.w < title.x, "the tile comes before the name");
            let (_, badge) = texts[1..].iter().find(|(text, _)| text == label).unwrap_or_else(|| panic!("{id} shows {label}: {texts:?}"));
            assert!(badge.y >= title.y + title.h, "{label} is below the extension name");
            // Its logo sits before the name of the service, clear of the tile and of other names.
            let (left, middle) = (badge.x - 19.0, badge.y + badge.h / 2.0);
            assert!(left >= title.x, "{label} leaves room for a logo");
            assert!(texts.iter().all(|(_, other)| other.x >= badge.x || other.x + other.w <= left || other.y + other.h <= badge.y));
            let background = color(&harness, (left - 3.0, middle));
            let drawn = (0..14).any(|x| (-6..=6).any(|y| color(&harness, (left + x as f32, middle + y as f32)) != background));
            assert!(drawn, "{label} has a logo");
        }
    }
    let status = key_rect(&mut harness, "online-status-odesli");
    let remove = key_rect(&mut harness, "remove-odesli");
    assert!(status.x + status.w < remove.x);
    assert!((status.y + status.h / 2.0 - remove.y - remove.h / 2.0).abs() < 1.0);
    // Its row lights up under the pointer as well.
    let edge = (status.x + 3.0, status.y + status.h / 2.0);
    harness.move_to((status.x - 20.0, edge.1));
    harness.advance(Duration::from_millis(500));
    let idle = color(&harness, edge);
    harness.move_to(edge);
    harness.advance(Duration::from_millis(500));
    assert_ne!(color(&harness, edge), idle, "the status answers to the pointer");
}

#[test]
fn offline_cards_move_to_the_bottom_and_return_after_a_successful_recheck() {
    let root = tempfile::tempdir().unwrap();
    let mut harness = harness(fixtures::extension_offline_order);
    without_endpoints(&mut harness.app);
    connect(&mut harness, root.path());
    hold_checks(&mut harness);
    let offline = ["poseidon", "zeus", "apollo", "athena"];
    assert_eq!(listed(&mut harness), offline);
    click_key(&mut harness, "status-details-apollo");
    assert!(shows(&harness, "The status endpoint returned HTTP 502."));

    click_key(&mut harness, "online-status-apollo");
    assert_eq!(listed(&mut harness), offline, "a card stays in place while it is checked");
    assert!(row_texts(&mut harness, "apollo").contains(&"Checking…".into()));
    assert!(!has_key(&mut harness, "status-details-apollo"));
    answer_check(&mut harness, "apollo", ExtensionStatus::Unknown("Could not confirm availability.".into()));
    assert_eq!(listed(&mut harness), offline, "an unclear answer moves nothing");
    assert!(has_key(&mut harness, "status-details-apollo"));
    assert!(!shows(&harness, "Could not confirm availability."), "a new reason starts folded");

    click_key(&mut harness, "online-status-apollo");
    answer_check(&mut harness, "apollo", ExtensionStatus::Online);
    assert_eq!(listed(&mut harness), ["apollo", "poseidon", "zeus", "athena"]);

    click_key(&mut harness, "online-status-athena");
    answer_check(&mut harness, "athena", ExtensionStatus::Services(vec!["Tidal".into()]));
    assert_eq!(listed(&mut harness), ["apollo", "athena", "poseidon", "zeus"]);

    click_key(&mut harness, "online-status-apollo");
    answer_check(&mut harness, "apollo", ExtensionStatus::Offline("The endpoint is unreachable.".into()));
    assert_eq!(listed(&mut harness), ["athena", "poseidon", "zeus", "apollo"]);
}

#[test]
fn extension_status_refresh_checks_every_installed_category() {
    let root = tempfile::tempdir().unwrap();
    let mut harness = harness(fixtures::extension_status);
    for (kind, id, label) in [
        (Kind::Downloader, "hermes", "Online"),
        (Kind::Downloader, "athena", "Offline"),
        (Kind::Resolver, "odesli", "Status Unknown"),
        (Kind::Metadata, "musicbrainz", "Online"),
        (Kind::Lyrics, "betterlyrics", "Degraded"),
    ] {
        open_kind(&mut harness, kind);
        let texts = row_texts(&mut harness, id);
        assert!(texts.iter().any(|text| text == label), "{id} is {label}: {texts:?}");
    }

    without_endpoints(&mut harness.app);
    connect(&mut harness, root.path());
    click_key(&mut harness, "check-extension-status");
    finish_background(&mut harness);
    let checked = harness.app.installed.iter().map(|item| harness.app.extension_status.get(&item.manifest.id));
    let answer = ExtensionStatus::Unknown("This extension does not declare a status endpoint.".into());
    assert!(checked.into_iter().all(|status| status == Some(&answer)), "every category is checked");

    // The same refresh, held while its checks run.
    let count = harness.app.installed.len();
    harness.app.check_all();
    forget_results(&mut harness);
    assert_eq!(harness.app.checking.len(), 4, "status checks are concurrency-bounded");
    assert_eq!(harness.app.status_queue.len(), count - 4);
    harness.frame();
    harness.frame();
    assert!(row_texts(&mut harness, "betterlyrics").contains(&"Checking…".into()));
    assert!(harness.find(Role::Button, "Checking Status…").is_some());
    assert!(!has_key(&mut harness, "check-extension-status"), "one refresh at a time");

    // The waiting ones follow as others end.
    let mut checked = Vec::new();
    while let Some(id) = harness.app.checking.keys().next().cloned() {
        assert!(harness.app.checking.len() <= 4);
        answer_check(&mut harness, &id, ExtensionStatus::Online);
        checked.push(id);
    }
    assert_eq!(checked.len(), count, "{checked:?}");
    assert!(row_texts(&mut harness, "betterlyrics").contains(&"Online".into()));
    assert!(has_key(&mut harness, "check-extension-status"));
}

#[test]
fn extension_filters_show_one_category_and_fall_back_when_it_is_removed() {
    let mut harness = harness(fixtures::extension_badges);
    let shown = |harness: &mut Harness<App>, kind: Kind| {
        let mut shown = listed(harness);
        let installed = harness.app.installed.iter().filter(|item| item.manifest.kind == kind);
        let mut expected: Vec<_> = installed.map(|item| item.manifest.id.clone()).collect();
        shown.sort();
        expected.sort();
        assert_eq!(shown, expected, "only {}", kind.label());
    };
    assert!(!shows(&harness, "All ("));
    shown(&mut harness, Kind::Downloader);
    for kind in [Kind::Resolver, Kind::Lyrics, Kind::Metadata] {
        open_kind(&mut harness, kind);
        shown(&mut harness, kind);
    }
    apply(&mut harness, Msg::Removed("musicbrainz".into(), Ok(())));
    shown(&mut harness, Kind::Metadata);
    apply(&mut harness, Msg::Removed("spotify-web".into(), Ok(())));
    shown(&mut harness, Kind::Downloader);
    assert!(shows(&harness, "Downloader (2)") && !shows(&harness, "Metadata ("));
}

#[test]
fn changing_the_extension_category_resets_the_scroll_position() {
    let mut harness = harness_at(many_downloaders, MIN_WINDOW);
    let top = key_rect(&mut harness, "kind-apollo");
    harness.scroll_at((600.0, 415.0), 0.0, 8.0);
    harness.settle();
    assert!(key_rect(&mut harness, "kind-apollo").y < top.y);
    open_kind(&mut harness, Kind::Lyrics);
    assert_eq!(key_rect(&mut harness, "kind-betterlyrics"), top);
    open_kind(&mut harness, Kind::Downloader);
    assert_eq!(key_rect(&mut harness, "kind-apollo"), top);
}

#[test]
fn the_extension_category_can_be_changed_from_the_end_of_a_long_list() {
    /// More lyrics extensions than fit the smallest window too.
    fn many_of_two_kinds(s: &mut App) {
        many_downloaders(s);
        for n in 0..12 {
            let mut item = fixtures::installed("lrclib");
            item.manifest.id = format!("lyrics-{n}");
            s.installed.push(item);
        }
    }

    let mut harness = harness_at(many_of_two_kinds, MIN_WINDOW);
    let top = key_rect(&mut harness, "kind-apollo");
    let filter = key_rect(&mut harness, "extension-filters/segment0");
    harness.scroll_at((600.0, 415.0), 0.0, 120.0);
    harness.settle();
    assert!(key_rect(&mut harness, "kind-apollo").y < top.y - 60.0);
    assert_eq!(key_rect(&mut harness, "extension-filters/segment0"), filter, "the filters stay above the list");
    open_kind(&mut harness, Kind::Lyrics);
    assert_eq!(key_rect(&mut harness, "kind-betterlyrics"), top, "a changed category starts at its first extension");
}

#[test]
fn offline_details_are_collapsed_and_only_one_card_opens_at_a_time() {
    let mut harness = harness(fixtures::extension_offline_order);
    let (apollo, athena) = ("The status endpoint returned HTTP 502.", "The extension reported no online services.");
    assert!(has_key(&mut harness, "status-details-apollo") && has_key(&mut harness, "status-details-athena"));
    assert!(!has_key(&mut harness, "status-details-poseidon"), "an online extension has no reason to show");
    assert!(!shows(&harness, apollo) && !shows(&harness, athena));

    click_key(&mut harness, "status-details-apollo");
    assert!(shows(&harness, apollo) && !shows(&harness, athena));
    click_key(&mut harness, "status-details-athena");
    assert!(!shows(&harness, apollo) && shows(&harness, athena));
    click_key(&mut harness, "status-details-athena");
    assert!(!shows(&harness, apollo) && !shows(&harness, athena));
    assert!(harness.app.checking.is_empty(), "reading a reason checks nothing");
}

#[test]
fn extensions_can_be_filtered_by_category_and_rechecked_individually() {
    let root = tempfile::tempdir().unwrap();
    let mut harness = harness(fixtures::extension_status);
    open_kind(&mut harness, Kind::Resolver);
    let reason = "The status endpoint returned HTTP 403.";
    assert!(!shows(&harness, reason));
    click_key(&mut harness, "status-details-odesli");
    let actions = key_rect(&mut harness, "remove-odesli");
    let detail = harness.get(Role::Label, reason).rect();
    assert!(detail.y >= actions.y + actions.h, "the reason sits below the row's actions: {detail:?} {actions:?}");
    open_kind(&mut harness, Kind::Lyrics);
    assert_eq!(listed(&mut harness), ["betterlyrics", "musixmatch"]);
    open_kind(&mut harness, Kind::Downloader);
    assert!(listed(&mut harness).contains(&"hermes".into()));

    without_endpoints(&mut harness.app);
    connect(&mut harness, root.path());
    hold_checks(&mut harness);
    click_key(&mut harness, "online-status-hermes");
    assert_eq!(harness.app.status_queue, ["hermes"], "only that extension is checked");
    assert!(row_texts(&mut harness, "hermes").contains(&"Checking…".into()));
    assert!(row_texts(&mut harness, "athena").contains(&"Offline".into()));
}

#[test]
fn extensions_opens_rentry_in_both_states() {
    for scene in [fixtures::extensions_empty as fn(&mut App), fixtures::extensions_page] {
        let mut harness = harness(scene);
        assert!(harness.find(Role::Button, "Get Extensions on Rentry").is_some());
        click_key(&mut harness, "download-extensions");
        assert_eq!(opened(), [RENTRY]);
    }
}

#[test]
fn extension_cards_omit_the_data_folder_button_in_every_category() {
    let mut harness = harness(fixtures::extension_badges);
    for (kind, id) in [(Kind::Downloader, "apollo"), (Kind::Resolver, "odesli"), (Kind::Metadata, "musicbrainz"), (Kind::Lyrics, "lrc-red")] {
        open_kind(&mut harness, kind);
        let actions: Vec<_> = keys(&mut harness).into_iter().filter(|(key, _)| key.ends_with(&format!("-{id}"))).map(|(key, _)| key).collect();
        assert!(actions.contains(&format!("remove-{id}")) && !actions.contains(&format!("data-{id}")), "{actions:?}");
        assert!(harness.all(Role::Button).iter().all(|button| !button.name().is_some_and(|name| name.contains("Folder"))));
    }
}

#[test]
fn extension_card_remove_can_be_cancelled_inline() {
    let mut harness = harness(fixtures::extensions_page);
    click_key(&mut harness, "remove-hermes");
    assert_eq!(harness.app.confirm_action, Some(ConfirmAction::RemoveExtension("hermes".into())));
    assert!(harness.find(Role::Button, "Confirm").is_some());
    click_key(&mut harness, "cancel-remove-hermes");
    assert!(harness.app.confirm_action.is_none());
    assert!(harness.find(Role::Button, "Confirm").is_none());
    assert!(listed(&mut harness).contains(&"hermes".into()));
}

#[test]
fn confirming_the_removal_of_an_extension_removes_only_that_one() {
    let root = tempfile::tempdir().unwrap();
    let mut harness = harness(fixtures::extensions_page);
    connect(&mut harness, root.path());
    let paths = harness.app.paths.clone();
    for folder in [paths.extension("hermes"), paths.extension("apollo"), paths.data("hermes")] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let mut left = listed(&mut harness);
    click_key(&mut harness, "remove-hermes");
    click_key(&mut harness, "cancel-remove-hermes");
    finish_background(&mut harness);
    assert!(paths.extension("hermes").is_dir() && listed(&mut harness) == left, "Cancel removes nothing");

    click_key(&mut harness, "remove-hermes");
    assert!(paths.extension("hermes").is_dir(), "removing asks first");
    click_key(&mut harness, "remove-hermes");
    finish_background(&mut harness);
    left.retain(|id| id != "hermes");
    assert_eq!(listed(&mut harness), left);
    assert!(!paths.extension("hermes").exists());
    assert!(paths.extension("apollo").is_dir() && paths.data("hermes").is_dir());
    assert!(shows(&harness, "Removed Hermes"));
}

#[test]
fn an_available_update_stays_in_the_sidebar_on_settings() {
    let mut harness = harness(fixtures::settings_update_available);
    let release = harness.app.available_update.as_ref().unwrap().url.to_string();
    assert!(harness.find(Role::Button, "Check for Updates").is_none(), "the update is already known");
    for section in ["about", "downloads", "storage"] {
        click_key(&mut harness, &format!("settings-nav-{section}"));
        assert!(has_key(&mut harness, "sidebar-update") && reads(&harness, "Update Available"), "in {section}");
    }
    click_key(&mut harness, "sidebar-update");
    assert_eq!(opened(), [release.as_str()]);
    click_key(&mut harness, "settings-nav-about");
    click_key(&mut harness, "open-app-update");
    assert_eq!(opened(), [release.as_str()]);
}

#[test]
fn extension_names_open_websites_without_displaying_domains() {
    let mut harness = harness(fixtures::extension_badges);
    for (id, name) in [("apollo", "Apollo"), ("poseidon", "Poseidon")] {
        let title = row_labels(&mut harness, id)[0].clone();
        assert_eq!(title.0, name);
        harness.click_at((title.1.x + title.1.w / 2.0, title.1.y + title.1.h / 2.0));
        assert!(opened().is_empty(), "downloader names are plain text");
    }
    for (kind, id, name, domain) in [
        (Kind::Resolver, "odesli", "Odesli", "odesli.example"),
        (Kind::Lyrics, "lrc-red", "LRC Red", "lrc-red.example"),
        (Kind::Metadata, "musicbrainz", "MusicBrainz", "musicbrainz.example"),
    ] {
        open_kind(&mut harness, kind);
        assert_eq!(row_texts(&mut harness, id)[0], name);
        assert!(!shows(&harness, domain));
        click_key(&mut harness, &format!("site-{id}"));
        assert_eq!(opened(), [format!("https://{domain}")]);
    }
}

#[test]
fn renamed_installations_use_canonical_controls_and_keep_queued_options() {
    let mut harness = harness(fixtures::extension_identity_migration);
    assert_eq!(listed(&mut harness), ["hera"], "the update replaces the extension under its old name");
    assert_eq!(harness.app.settings.preferred["tidal"], "hera");
    assert_eq!(harness.app.jobs[0].extension.manifest.id, "hera");
    click_key(&mut harness, "configure-hera");
    click_key(&mut harness, "setting-hera-quality/segment0");
    assert_eq!(harness.app.settings.options["hera/quality"], "cd");
    assert_eq!(harness.app.jobs[0].option_values["quality"], "hires");
    click_key(&mut harness, "nav-downloads");
    click_key(&mut harness, "retry-1");
    assert_eq!(harness.app.jobs[0].status, Status::Queued);
    assert_eq!(harness.app.jobs[0].extension.manifest.id, "hera");
    assert_eq!(harness.app.jobs[0].option_values["quality"], "hires");
}

#[test]
fn a_status_reason_is_as_wide_as_its_text_and_wraps_at_the_end_of_the_row() {
    let mut harness = harness_at(fixtures::extension_offline_order, MIN_WINDOW);
    click_key(&mut harness, "status-details-athena");
    let short = key_rect(&mut harness, "status-reason-athena");
    assert!((200.0..400.0).contains(&short.w) && short.h < 32.0, "{short:?}");

    let reason = "The status endpoint did not answer in time. ".repeat(8);
    harness.app.extension_status.insert("athena".into(), ExtensionStatus::Offline(reason));
    harness.frame();
    let long = key_rect(&mut harness, "status-reason-athena");
    let bin = key_rect(&mut harness, "remove-athena");
    assert!(long.h > short.h + 10.0 && long.w > 400.0 && long.x + long.w <= bin.x + bin.w + 1.0, "{long:?} {bin:?}");
}

/// Gives `id` a status command that runs for a minute, from its own folder.
fn long_check(app: &mut App, id: &str) {
    let (source, args) = if cfg!(windows) {
        (PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/ping.exe"), vec!["-n", "60", "127.0.0.1"])
    } else {
        ("/bin/sleep".into(), vec!["60"])
    };
    let dir = app.paths.extension(id);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(source, dir.join("check.exe")).unwrap();
    let item = app.installed.iter_mut().find(|item| item.manifest.id == id).unwrap();
    item.dir = dir;
    item.manifest.browser = false;
    item.manifest.executable = [(extensions::platform().to_owned(), "check.exe".to_owned())].into();
    item.manifest.status = args.into_iter().map(str::to_owned).collect();
}

#[test]
fn removing_extensions_stops_their_status_checks() {
    let root = tempfile::tempdir().unwrap();
    let mut harness = harness(fixtures::extensions_page);
    connect(&mut harness, root.path());
    let ids: Vec<_> = harness.app.installed.iter().map(|item| item.manifest.id.clone()).collect();
    for id in &ids {
        long_check(&mut harness.app, id);
    }
    harness.app.check_all();
    harness.frame();
    assert!(ids.iter().all(|id| harness.app.is_checking(id)));
    // Leaves the commands time to start.
    std::thread::sleep(Duration::from_millis(300));

    let paths = harness.app.paths.clone();
    click_key(&mut harness, "remove-apollo");
    harness.frame();
    click_key(&mut harness, "remove-apollo");
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while harness.app.installed.len() == ids.len() {
        assert!(std::time::Instant::now() < deadline, "the check was not stopped");
        std::thread::sleep(Duration::from_millis(5));
        harness.frame();
    }
    assert!(!paths.extension("apollo").exists() && harness.app.installed.len() == ids.len() - 1);
    assert!(harness.app.is_checking("hermes"), "the other checks go on");

    click_key(&mut harness, "remove-all-extensions");
    assert!(shows(&harness, "This will uninstall"), "checks do not stand in the way");
    harness.click(Role::Button, "Remove All");
    finish_background(&mut harness);
    assert!(harness.app.installed.is_empty(), "{:?}", harness.app.notice.as_ref().map(|notice| &notice.message));
    assert!(ids.iter().all(|id| !paths.extension(id).exists()));
}

#[test]
fn a_download_waiting_for_a_choice_does_not_hold_its_resolver() {
    let root = tempfile::tempdir().unwrap();
    let mut harness = harness(|s| {
        fixtures::extensions_page(s);
        fixtures::job(s, "odesli", "https://open.spotify.com/track/1CPZ5BxNNd0n0nF4Orb9JS", Status::Choosing);
    });
    connect(&mut harness, root.path());
    click_key(&mut harness, "remove-all-extensions");
    harness.click(Role::Button, "Remove All");
    finish_background(&mut harness);
    assert!(harness.app.installed.is_empty());
    assert_eq!(harness.app.jobs.last().unwrap().status, Status::Choosing, "the download still waits");
}

/// A package of nereus whose program is only text; without it, the package is broken.
fn nereus_package(dir: &Path, version: &str, with_program: bool) -> PathBuf {
    use std::io::Write;
    let mut manifest = fixtures::manifest_json("nereus").clone();
    manifest["version"] = version.into();
    let program = manifest["executable"][extensions::platform()].as_str().unwrap().to_owned();
    let path = dir.join(format!("nereus-{version}.fext"));
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("extension.json", options).unwrap();
    zip.write_all(manifest.to_string().as_bytes()).unwrap();
    if with_program {
        zip.start_file(program, options).unwrap();
        zip.write_all(b"not really a program").unwrap();
    }
    zip.finish().unwrap();
    path
}

#[test]
fn installing_a_package_stops_the_status_check_of_the_version_it_replaces() {
    let root = tempfile::tempdir().unwrap();
    let mut harness = harness(fixtures::extensions_page);
    connect(&mut harness, root.path());
    long_check(&mut harness.app, "nereus");
    let version = |app: &App| app.installed.iter().find(|item| item.manifest.id == "nereus").unwrap().manifest.version.clone();
    let before = version(&harness.app);
    harness.app.check_extension("nereus");
    std::thread::sleep(Duration::from_millis(300));
    let install = |harness: &mut Harness<App>, package: PathBuf| {
        harness.app.notice = None;
        drop_files(harness, &[package]);
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while harness.app.importing > 0 {
            assert!(std::time::Instant::now() < deadline, "the installation never ended");
            std::thread::sleep(Duration::from_millis(5));
            harness.frame();
        }
        harness.app.notice.as_ref().or(harness.app.info.as_ref()).map(|notice| notice.message.clone()).unwrap_or_default()
    };

    let message = install(&mut harness, nereus_package(root.path(), "9.0.0", false));
    assert!(message.contains("missing its executable"), "{message}");
    // The check that the broken package stopped starts again instead of showing a failure.
    std::thread::sleep(Duration::from_millis(300));
    harness.frame();
    assert!(harness.app.is_checking("nereus") && !harness.app.extension_status.contains_key("nereus"));
    assert_eq!(version(&harness.app), before);

    let message = install(&mut harness, nereus_package(root.path(), "9.0.1", true));
    assert!(message.starts_with("Installed Nereus 9.0.1"), "{message}");
    assert_eq!(version(&harness.app), "9.0.1");
    // A program still running would keep its old folder on Windows.
    let folders: Vec<_> = std::fs::read_dir(harness.app.paths.extensions()).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert_eq!(folders, ["nereus"]);
}
