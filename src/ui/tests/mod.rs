//! Headless interface tests: every scene draws, and the shell's navigation and close guard work.

mod catalog;
mod downloads;
mod extensions;
mod keyboard;
mod library;
mod settings;
mod shell;
mod support;

use super::close_request;
use crate::app::{App, ConfirmAction, Page};
use crate::fixtures;
use cpui::Shortcut;
use cpui_test::{Harness, Role, Setup};
use std::sync::atomic::Ordering;
use std::time::Duration;
use support::*;

#[test]
fn every_scene_draws() {
    for (name, scene) in crate::SCENES {
        let mut harness = harness(*scene);
        harness.frame();
        assert!(harness.snapshot().width > 0, "scene {name} drew nothing");
    }
}

#[test]
fn sidebar_links_switch_pages() {
    let mut harness = harness(fixtures::home);
    for (label, page) in [
        ("Library", Page::Library),
        ("Extensions", Page::Extensions),
        ("Verifier", Page::FlacChecker),
        ("Settings", Page::Settings),
        ("Catalog", Page::Catalog),
        ("Downloads", Page::Downloads),
    ] {
        harness.click(Role::Link, label);
        assert_eq!(harness.app.page, page, "after clicking {label}");
    }
}

#[test]
fn shortcuts_switch_pages() {
    let mut harness = harness(fixtures::home);
    harness.shortcut(Shortcut::command('3'));
    assert_eq!(harness.app.page, Page::Library);
    harness.shortcut(Shortcut::command('4'));
    assert_eq!(harness.app.page, Page::Extensions);
    harness.shortcut(Shortcut::command('1'));
    assert_eq!(harness.app.page, Page::Downloads);
}

#[test]
fn closing_with_active_downloads_asks_first() {
    let mut harness = harness(fixtures::queue);
    assert!(harness.app.active_jobs() > 0);
    assert!(!close_request(&mut harness.app));
    assert_eq!(harness.app.confirm_action, Some(ConfirmAction::Exit));
    // The dialog opens after the frame that asks for it.
    harness.frame();
    harness.advance(Duration::from_millis(500));
    assert!(harness.find(Role::Button, "Save and Exit").is_some());
    harness.click(Role::Button, "Keep App Open");
    harness.advance(Duration::from_millis(500));
    assert_eq!(harness.app.confirm_action, None);
}

#[test]
fn the_window_closes_when_idle() {
    let mut harness = harness(fixtures::home);
    assert!(close_request(&mut harness.app));
}

#[test]
fn settings_menu_shows_one_section_at_a_time() {
    let mut harness = harness(fixtures::home);
    harness.click(Role::Link, "Settings");
    assert!(harness.find(Role::Button, "Check for Updates").is_none());
    key_center(&mut harness, "change-output");
    let about = key_center(&mut harness, "settings-nav-about");
    harness.click_at(about);
    harness.settle();
    assert!(harness.find(Role::Button, "Check for Updates").is_some());
    assert!(harness.find(Role::Button, "Change…").is_none());
    // The menu stays in place.
    assert_eq!(key_center(&mut harness, "settings-nav-about"), about);
    // The folder in Downloads leads to the section where it is changed.
    harness.app.page = Page::Downloads;
    harness.advance(Duration::from_secs(1));
    let at = key_center(&mut harness, "destination");
    harness.click_at(at);
    harness.settle();
    key_center(&mut harness, "change-output");
}

#[cfg(not(target_os = "macos"))]
#[test]
fn window_buttons_sit_at_the_top_right() {
    let mut harness = harness(fixtures::home);
    let keys: Vec<(f32, f32)> = ["window-minimize", "window-maximize", "window-close"].iter().map(|k| key_center(&mut harness, k)).collect();
    assert!(keys.windows(2).all(|w| w[0].0 < w[1].0), "minimize, maximize, close from left to right");
    assert!(keys.iter().all(|k| (k.1 - super::theme::TOP_BAR / 2.0).abs() < 1.0), "centred in the top bar");
    let close = keys[2].0 + super::chrome::BUTTON / 2.0;
    assert!((1180.0 - close - 12.0).abs() < 1.0, "close ends 12 px from the window's edge");
}

#[test]
fn a_feed_card_responds_on_its_cover_and_its_text() {
    let mut harness = harness(fixtures::catalog_feed);
    harness.app.page = Page::Catalog;
    super::kit::record_keys();
    super::kit::take_keys();
    harness.frame();
    let keys = super::kit::take_keys();
    let (_, card) = keys.iter().rev().find(|(k, _)| k == "catalog-feed-item-0-0").expect("first feed card");
    let url = harness.app.catalog.result.as_ref().unwrap().sections[0].urls[0].clone();
    // The cover fills the card's top; the title sits under it.
    let cover = (card.x + card.w / 2.0, card.y + card.w / 2.0);
    let text = (card.x + card.w / 2.0, card.y + card.h - 12.0);
    harness.click_at(cover);
    assert!(harness.app.catalog.selected.contains(&url), "a click on the cover selects the track");
    harness.click_at(text);
    assert!(!harness.app.catalog.selected.contains(&url), "a click on the text toggles it back");
}

#[test]
fn the_catalog_skeleton_follows_the_page_on_its_way() {
    use crate::catalog::Loading;
    for loading in [Loading::Home, Loading::Search, Loading::Open] {
        let scene = match loading {
            Loading::Home => fixtures::catalog_loading_home,
            Loading::Search => fixtures::catalog_loading_search,
            Loading::Open => fixtures::catalog_loading_link,
        };
        let harness = harness(scene);
        assert_eq!(harness.app.catalog.loading(), Some(loading));
    }
}

#[test]
fn a_library_row_keeps_its_actions_in_a_menu() {
    let mut harness = harness(fixtures::library);
    harness.app.page = Page::Library;
    harness.frame();
    let more = key_center(&mut harness, "entry-more-1");
    harness.click_at(more);
    assert_eq!(harness.app.library_menu, Some(1), "the dots open the row's menu");
    let details = key_center(&mut harness, "inspect-entry-1");
    harness.click_at(details);
    assert!(harness.app.track_inspector.is_some(), "a menu item runs its action");
    assert_eq!(harness.app.library_menu, None, "and closes the menu");

    harness.app.track_inspector = None;
    harness.frame();
    let more = key_center(&mut harness, "entry-more-1");
    harness.click_at(more);
    assert_eq!(harness.app.library_menu, Some(1));
    harness.click_at((300.0, 600.0));
    assert_eq!(harness.app.library_menu, None, "a press outside closes it");
}

#[test]
fn the_player_opens_full_and_seeks_from_a_lyric() {
    let mut harness = harness(fixtures::mini_player);
    let open = key_center(&mut harness, "player-open");
    harness.click_at(open);
    assert!(harness.app.player_full, "the cover and title open the full player");
    let close = key_center(&mut harness, "player-full");
    harness.click_at(close);
    assert!(!harness.app.player_full, "its button returns to the page");

    let mut harness = self::harness(fixtures::full_player);
    // The lyrics glide to the playing line first.
    for _ in 0..80 {
        harness.frame();
    }
    let line = key_center(&mut harness, "lyric-9");
    harness.click_at(line);
    let position = harness.app.player.as_ref().unwrap().position;
    assert!((position - 76.0).abs() < 0.01, "a click on a lyric seeks to it, got {position}");
    let stop = key_center(&mut harness, "close-player");
    harness.click_at(stop);
    assert!(harness.app.player.is_none() && !harness.app.player_full, "stopping leaves the full player");
}

#[test]
fn a_library_cover_plays_its_track() {
    let mut harness = harness(fixtures::library);
    harness.app.page = Page::Library;
    let cover = key_center(&mut harness, "play-entry-1");
    harness.move_to(cover);
    harness.frame();
    harness.click_at(cover);
    let file = harness.app.history[1].main_file().unwrap().to_owned();
    assert_eq!(harness.app.player.as_ref().map(|p| p.file.as_str()), Some(file.as_str()), "the cover starts its track");
    harness.click_at(cover);
    assert!(!harness.app.player.as_ref().unwrap().playing, "and pauses it on a second click");
    let more = key_center(&mut harness, "entry-more-1");
    harness.click_at(more);
    assert_eq!(harness.app.library_menu, Some(1));
    super::kit::record_keys();
    super::kit::take_keys();
    harness.frame();
    let keys = super::kit::take_keys();
    assert!(keys.iter().any(|(k, _)| k == "reveal-entry-1"), "the menu is open");
    assert_eq!(keys.iter().filter(|(k, _)| k == "play-entry-1").count(), 1, "Play is only on the cover, not in the menu");
}

#[test]
fn scrolled_lyrics_stay_until_the_back_button() {
    let mut harness = harness(fixtures::full_player);
    for _ in 0..80 {
        harness.frame();
    }
    let line = key_center(&mut harness, "lyric-6");
    // Scroll further down the lyrics: they stay there while the song plays on.
    harness.scroll_at(line, 0.0, 200.0);
    for _ in 0..40 {
        harness.frame();
    }
    let moved = key_center(&mut harness, "lyric-6");
    assert!(moved.1 < line.1 - 40.0, "the user's scroll holds: {line:?} -> {moved:?}");
    let back = key_center(&mut harness, "lyrics-back");
    harness.click_at(back);
    for _ in 0..80 {
        harness.frame();
    }
    let home = key_center(&mut harness, "lyric-6");
    assert!((home.1 - line.1).abs() < 2.0, "the button brings the playing line back: {line:?} -> {home:?}");
}

#[test]
fn lyrics_fetched_while_playing_show_at_once() {
    let mut harness = harness(fixtures::mini_player);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Song.flac");
    std::fs::write(&file, b"").unwrap();
    let player = harness.app.player.as_mut().unwrap();
    player.file = file.to_string_lossy().into_owned();
    player.lyrics = None;
    std::fs::write(dir.path().join("Song.lrc"), "[00:01.00]Found").unwrap();
    // Another track's lyrics leave the player alone.
    harness.app.reload_player_lyrics(&dir.path().join("Other.flac"));
    assert!(harness.app.player.as_ref().unwrap().lyrics.is_none());
    harness.app.reload_player_lyrics(&file);
    assert!(matches!(harness.app.player.as_ref().unwrap().lyrics, Some(crate::lyrics::Lyrics::Synced(_))));
}

#[test]
fn a_mouse_wheel_scrolls_the_lyrics() {
    // With motion on, a real wheel's notch eases in over several frames.
    crate::HEADLESS.store(true, Ordering::Relaxed);
    let mut app = App::default();
    fixtures::full_player(&mut app);
    let mut harness = Harness::with(Setup::new().size(1180, 760).motion(true), app);
    harness.advance(std::time::Duration::from_secs(2));
    let line = key_center(&mut harness, "lyric-6");
    harness.ctx.input.scroll_notches = true;
    harness.scroll_at(line, 0.0, -2.0);
    harness.advance(std::time::Duration::from_secs(1));
    let moved = key_center(&mut harness, "lyric-6");
    assert!((moved.1 - line.1).abs() > 1.0, "the wheel moves the lyrics: {line:?} -> {moved:?}");
    key_center(&mut harness, "lyrics-back");
}

#[test]
fn the_volume_snaps_to_tens() {
    use crate::ui::now_playing::snap_volume;
    for (value, snapped) in [(0.483, 0.5), (0.52, 0.5), (0.531, 0.53), (0.07, 0.07), (0.019, 0.0), (0.985, 1.0), (1.2, 1.0)] {
        assert!((snap_volume(value) - snapped).abs() < 1e-6, "{value} -> {} not {snapped}", snap_volume(value));
    }
}

#[test]
fn dragging_the_volume_is_drawn_to_fifty() {
    let mut harness = harness(fixtures::mini_player);
    let (x, y) = key_center(&mut harness, "player-volume");
    harness.click_at((x + 0.8, y));
    assert_eq!(harness.app.settings.volume, 0.5, "a press beside the middle lands on 50%");
}

#[test]
fn a_click_on_a_lyric_follows_again() {
    let mut harness = harness(fixtures::full_player);
    for _ in 0..80 {
        harness.frame();
    }
    let line = key_center(&mut harness, "lyric-6");
    harness.scroll_at(line, 0.0, -200.0);
    harness.frame();
    key_center(&mut harness, "lyrics-back");
    let past = key_center(&mut harness, "lyric-2");
    harness.click_at(past);
    for _ in 0..5 {
        harness.frame();
    }
    super::kit::record_keys();
    super::kit::take_keys();
    harness.frame();
    assert!(!super::kit::take_keys().iter().any(|(key, _)| key == "lyrics-back"), "the back button goes once a line is chosen");
}

#[test]
fn the_queue_opens_from_the_mini_player_and_plays_a_later_track() {
    let mut harness = harness(fixtures::mini_player);
    let queue = key_center(&mut harness, "player-queue");
    harness.click_at(queue);
    assert!(harness.app.player_queue && !harness.app.player_full, "the queue opens beside the page");
    let later = harness.app.playback_queue()[2].flac_file().unwrap().to_owned();
    let row = key_center(&mut harness, "queue-2");
    harness.click_at(row);
    assert_eq!(harness.app.player.as_ref().unwrap().file, later);
}

#[test]
fn the_next_track_plays_when_one_ends() {
    let mut harness = harness(fixtures::mini_player);
    let next = harness.app.playback_neighbor(1).unwrap();
    harness.app.track_ended();
    let player = harness.app.player.as_ref().unwrap();
    assert_eq!(player.file, next);
    assert!(player.playing);
}

#[test]
fn the_full_player_shows_the_queue_and_the_side_panel_closes() {
    let mut harness = harness(fixtures::full_player);
    key_center(&mut harness, "queue-1");
    let mut harness = self::harness(fixtures::mini_player_queue);
    let close = key_center(&mut harness, "queue-close");
    harness.click_at(close);
    assert!(!harness.app.player_queue);
}

#[test]
fn a_batch_edit_hides_each_tracks_own_tags() {
    fn one_track(s: &mut App) {
        fixtures::batch_tag_editor(s);
        s.editor.files.truncate(1);
    }
    // The sheet opens over a moment.
    let inputs = |scene: fn(&mut App)| {
        let mut harness = harness(scene);
        harness.advance(std::time::Duration::from_secs(1));
        harness.all(Role::TextInput).len()
    };
    assert_eq!(inputs(one_track) - inputs(fixtures::batch_tag_editor), 3, "a batch leaves out Title, Track and ISRC");
}

#[test]
fn a_downloader_hides_its_site() {
    let harness = harness(fixtures::extensions_page);
    assert!(harness.find(Role::Label, "Apollo").is_some(), "the downloader is listed");
    assert!(harness.find(Role::Label, "apollo.example").is_none(), "its site stays hidden, as in the Rune GUI");
}

#[test]
fn the_upgrade_question_sits_above_the_track_details() {
    let mut harness = harness(fixtures::library_albums);
    let entry = harness.app.history[3].clone();
    harness.app.toggle_track_inspector(entry.date, entry.files[0].clone());
    // The panel opens on one frame and slides in over the next ones.
    harness.advance(Duration::from_secs(1));
    harness.advance(Duration::from_secs(1));
    harness.click(Role::Button, "Upgrade to 24-bit · Tidal");
    harness.advance(Duration::from_secs(1));
    assert!(harness.app.browse.upgrade.is_some());
    harness.click(Role::Button, "Keep Original");
    harness.advance(Duration::from_secs(1));
    assert!(harness.app.browse.upgrade.is_none(), "the question can be answered");
    assert!(harness.app.track_inspector.is_some(), "the details stay open behind it");
}

#[test]
fn the_status_bar_adds_up_the_library_files() {
    let mut app = App::default();
    fixtures::library(&mut app);
    let file = |size| crate::library::SidecarInfo { exists: true, size, ..Default::default() };
    app.library_files = [("a".to_owned(), file(100 << 20)), ("b".to_owned(), file(64 << 20))].into();
    assert_eq!(super::library_storage(&app), "164 MB · 4 Tracks · 218 GB Free");
    app.library_files.insert("c".into(), file(2 << 30));
    app.free_space = Some(3 << 40);
    assert_eq!(super::library_storage(&app), "2.16 GB · 4 Tracks · 3.00 TB Free");
    app.library_files.clear();
    app.free_space = None;
    assert_eq!(super::library_storage(&app), "4 Tracks", "sizes show once they are looked up");
    app.history.clear();
    assert_eq!(super::library_storage(&app), "0 MB · 0 Tracks");
}

#[test]
fn extension_names_link_to_their_site_without_showing_it() {
    let mut harness = harness(fixtures::extension_metadata_badges);
    assert!(harness.find(Role::Label, "musicbrainz.example").is_none());
    key_center(&mut harness, "site-musicbrainz");
}

#[test]
fn the_row_menu_opens_a_lyrics_file() {
    let mut harness = harness(fixtures::library_local_lyrics);
    harness.app.track_inspector = None;
    harness.app.library_menu = Some(0);
    harness.advance(Duration::from_secs(1));
    key_center(&mut harness, "sidecar-0-lrc");
}

#[test]
fn a_library_row_removes_its_track_and_offers_undo() {
    let mut harness = harness(fixtures::library);
    let before = harness.app.history.len();
    let (x, y) = key_center(&mut harness, "remove-entry-1");
    harness.click_at((x, y));
    assert_eq!(harness.app.history.len(), before - 1);
    assert!(harness.app.undo.is_some(), "Undo brings the track back");
}

#[test]
fn added_times_stay_short() {
    use super::library::ago;
    let now = 1_797_940_800; // 2026-12-22 12:00 UTC
    assert_eq!(ago(now, now), "Now");
    assert_eq!(ago(now - 600, now), "10m");
    assert_eq!(ago(now - 4 * 3600, now), "4h");
    assert_eq!(ago(now - 3 * 86_400, now), "3d");
    assert!(ago(now - 35 * 86_400, now).starts_with("Nov 1"));
    assert!(ago(now - 400 * 86_400, now).ends_with(" ’25"));
}

#[test]
fn a_library_row_retries_and_dismisses_a_failed_lookup() {
    let mut harness = harness(fixtures::library_lookup_status);
    key_center(&mut harness, "lookup-running-0");
    let at = key_center(&mut harness, "retry-lookup-2");
    harness.click_at(at);
    assert_eq!(harness.app.jobs[2].status, crate::jobs::Status::Queued);
    harness.app.jobs[2].status = crate::jobs::Status::Failed("Nothing found".into());
    harness.app.library_menu = Some(2);
    harness.advance(std::time::Duration::from_secs(1));
    let at = key_center(&mut harness, "dismiss-lookup-2");
    harness.click_at(at);
    assert_eq!(harness.app.jobs.len(), 2);
}

#[test]
fn the_mini_player_shows_the_volume_percent_in_the_smallest_window() {
    let mut app = App::default();
    fixtures::mini_player(&mut app);
    crate::HEADLESS.store(true, Ordering::Relaxed);
    let mut harness = Harness::with(Setup::new().size(1024, 600), app);
    harness.frame();
    let (percent, close) = (key_center(&mut harness, "player-volume-percent"), key_center(&mut harness, "close-player"));
    assert!(percent.0 < close.0 && close.0 < 1000.0, "{percent:?} {close:?}");
}

#[test]
fn extension_statuses_line_up_with_and_without_settings() {
    let mut harness = harness(fixtures::extensions_page);
    super::kit::record_keys();
    super::kit::take_keys();
    harness.frame();
    let keys = super::kit::take_keys();
    let ends: Vec<f32> = keys.iter().filter(|(key, _)| key.starts_with("online-status-")).map(|(_, rect)| rect.x + rect.w).collect();
    assert!(keys.iter().any(|(key, _)| key.starts_with("configure-")) && ends.len() > 2);
    assert!(ends.iter().all(|end| (end - ends[0]).abs() < 0.5), "{ends:?}");
}

#[test]
fn completed_downloads_are_cleared_beside_the_filters() {
    let mut harness = harness(fixtures::queue);
    let filter = key_center(&mut harness, "queue-filter-all");
    let clear = key_center(&mut harness, "clear-completed");
    assert!((filter.1 - clear.1).abs() < 1.0, "{filter:?} {clear:?}");
    click_key(&mut harness, "clear-completed");
    assert!(harness.app.downloads().all(|job| job.status != crate::jobs::Status::Done));
}

#[test]
fn the_verifier_checks_files_and_redraws_and_saves_their_spectrograms() {
    use crate::flac_checker::{Palette, SPECTROGRAM_BANDS, WindowFunction};
    let folder = tempfile::tempdir().unwrap();
    let mut flac = include_bytes!("../../fixtures/flac-checker-test.flac").to_vec();
    let (good, bad, wide) = (folder.path().join("good.FLAC"), folder.path().join("bad.flac"), folder.path().join("wide.flac"));
    std::fs::write(&good, &flac).unwrap();
    flac[26] ^= 1;
    std::fs::write(&bad, &flac).unwrap();
    std::fs::write(&wide, include_bytes!("../../fixtures/flac-checker-32bit.flac")).unwrap();

    let mut harness = harness(fixtures::flac_checker_empty);
    super::checker::drop_files(&mut harness.app, vec![good.clone()]);
    finish_check(&mut harness);
    let shown = |harness: &Harness<App>| harness.app.flac_checker.entries[0].result.clone().unwrap().unwrap().spectrogram.unwrap();
    let first = shown(&harness);
    click_key(&mut harness, "flac-spectrum-options");
    // Colours need no other analysis, a window does.
    click_key(&mut harness, "flac-palette/segment2");
    assert_eq!(harness.app.flac_checker.look.palette, Palette::Mono);
    assert!(std::sync::Arc::ptr_eq(&first, &shown(&harness)));
    click_key(&mut harness, "flac-function/segment2");
    finish_check(&mut harness);
    assert_eq!(harness.app.flac_checker.analysis.function, WindowFunction::BlackmanHarris);
    assert!(!std::sync::Arc::ptr_eq(&first, &shown(&harness)));

    // Every change is kept in the settings; restoring keeps the defaults.
    let kept = |harness: &Harness<App>| harness.app.settings.verifier;
    assert_eq!((kept(&harness).look.palette, kept(&harness).analysis.function), (Palette::Mono, WindowFunction::BlackmanHarris));
    click_key(&mut harness, "flac-restore");
    finish_check(&mut harness);
    assert_eq!(kept(&harness), Default::default());
    assert_eq!((harness.app.flac_checker.look, harness.app.flac_checker.analysis), Default::default());

    // Several files list their results; the settings stay for the details of one.
    super::checker::drop_files(&mut harness.app, vec![good, bad, wide]);
    finish_check(&mut harness);
    click_key(&mut harness, "flac-detail-1");
    assert!(harness.app.flac_checker.detail.as_ref().unwrap().report.as_ref().unwrap().as_ref().unwrap_err().contains("MD5"));
    harness.key(cpui::Key::Escape);
    assert!(harness.app.flac_checker.detail.is_none());
    click_key(&mut harness, "flac-detail-2");
    finish_check(&mut harness);
    click_key(&mut harness, "flac-window/segment0");
    finish_check(&mut harness);
    let report = harness.app.flac_checker.detail.as_ref().unwrap().report.clone().unwrap().unwrap();
    assert_eq!((report.bits, harness.app.flac_checker.analysis.window), (32, 2048));
    let out = folder.path().join("wide.png");
    super::checker::save_shown(&mut harness.app, &out).unwrap();
    let picture = image::open(&out).unwrap();
    assert_eq!((picture.width(), picture.height()), (1600, 900));
    assert!(report.spectrogram.unwrap().columns.iter().all(|column| column.len() == SPECTROGRAM_BANDS));
    // A click beside the dialog closes it.
    harness.click_at((8.0, 380.0));
    assert!(harness.app.flac_checker.detail.is_none());
    assert_eq!(harness.app.page, Page::FlacChecker);
}

#[test]
fn a_long_verifier_batch_draws_only_the_rows_on_screen() {
    let mut harness = harness(fixtures::flac_checker_results);
    let entries = &mut harness.app.flac_checker.entries;
    for index in 0..5_000 {
        entries.push(crate::flac_checker::Entry { path: format!("{index}.flac").into(), result: Some(Err("Damaged".into())) });
    }
    super::kit::record_keys();
    super::kit::take_keys();
    harness.frame();
    let rows = super::kit::take_keys().iter().filter(|(key, _)| key.starts_with("flac-detail-")).count();
    assert!((5..60).contains(&rows), "{rows}");
}

#[test]
fn only_download_services_are_named_as_missing_an_extension() {
    let mut app = fixtures::app();
    fixtures::choose(&mut app);
    // The resolver also found Apple Music, YouTube Music and Pandora.
    let job = &mut app.jobs[0];
    assert!(super::downloads::queue::services_without_extension(job).is_empty());
    job.choices.retain(|choice| choice.service.key != "deezer");
    assert_eq!(super::downloads::queue::services_without_extension(job), ["Deezer"]);
}

#[test]
fn queue_buttons_line_up_in_every_state() {
    let mut harness = harness(fixtures::queue);
    let keys = |harness: &mut Harness<App>| {
        super::kit::record_keys();
        super::kit::take_keys();
        harness.frame();
        super::kit::take_keys()
    };
    // The last button of every row ends at one point, whatever its state.
    let ends: Vec<f32> = keys(&mut harness)
        .iter()
        .filter(|(key, _)| key.starts_with("cancel-") && key != "cancel-all" || key.strip_prefix("remove-").is_some_and(|id| id.parse::<u64>().is_ok()))
        .map(|(_, rect)| rect.x + rect.w)
        .collect();
    assert!(ends.len() > 2 && ends.iter().all(|end| (end - ends[0]).abs() < 0.5), "{ends:?}");

    // Only a saved file can be played or shown; disabled buttons have no key.
    let saved: Vec<u64> = harness.app.jobs.iter().filter(|job| job.status == crate::jobs::Status::Done).map(|job| job.id).collect();
    let shown = keys(&mut harness);
    for action in ["play-", "reveal-"] {
        let ids: Vec<u64> = shown.iter().filter_map(|(key, _)| key.strip_prefix(action)?.parse().ok()).collect();
        assert_eq!(ids, saved, "{action}");
    }

    // A removed job can be brought back.
    let count = harness.app.jobs.len();
    click_key(&mut harness, &format!("remove-{}", saved[0]));
    assert_eq!(harness.app.jobs.len(), count - 1);
    harness.app.undo_last();
    assert_eq!(harness.app.jobs.len(), count);
}

#[test]
fn downloads_leave_lookups_to_the_library() {
    let mut harness = harness(fixtures::library_lookup_status);
    let failed = harness.app.jobs[2].id;
    harness.app.page = Page::Downloads;
    harness.advance(std::time::Duration::from_secs(1));
    super::kit::record_keys();
    super::kit::take_keys();
    harness.frame();
    let keys = super::kit::take_keys();
    assert!(!keys.iter().any(|(key, _)| key == "queue-more" || key == "retry-failed" || key == "cancel-all" || key.starts_with("cancel-")));
    harness.app.retry_failed_jobs();
    harness.app.cancel_all_jobs();
    harness.app.clear_unsuccessful();
    assert_eq!(harness.app.jobs.len(), 3, "queue actions leave lookups alone");
    assert!(matches!(harness.app.jobs[2].status, crate::jobs::Status::Failed(_)));

    harness.app.page = Page::Library;
    harness.app.library_menu = Some(2);
    harness.advance(std::time::Duration::from_secs(1));
    let at = key_center(&mut harness, "lookup-details-2");
    harness.click_at(at);
    assert_eq!(harness.app.lookup_details, Some(failed));
    harness.advance(std::time::Duration::from_secs(1));
    let at = key_center(&mut harness, "lookup-retry");
    harness.click_at(at);
    assert_eq!(harness.app.jobs[2].status, crate::jobs::Status::Queued);
    assert_eq!(harness.app.lookup_details, None);
}

#[test]
fn a_failed_download_offers_other_ways_and_cancel_keeps_the_row() {
    use crate::jobs::Status;
    let mut harness = harness(fixtures::queue_alternatives);
    let ids: Vec<u64> = harness.app.jobs.iter().map(|job| job.id).collect();
    // Tidal via Nereus, Deezer, Amazon Music.
    let at = key_center(&mut harness, &format!("alternative-{}-1", ids[0]));
    harness.click_at(at);
    let job = &harness.app.jobs[0];
    assert_eq!((&job.status, job.service.map(|service| service.key), job.links.len()), (&Status::Queued, Some("deezer"), 3));

    harness.advance(std::time::Duration::from_secs(1));
    let at = key_center(&mut harness, &format!("dismiss-{}", ids[1]));
    harness.click_at(at);
    assert_eq!(harness.app.jobs[1].status, Status::Cancelled);
    harness.advance(std::time::Duration::from_secs(1));
    let at = key_center(&mut harness, &format!("retry-{}", ids[1]));
    harness.click_at(at);
    assert_eq!(harness.app.jobs[1].status, Status::Queued);
}

#[test]
fn downloads_show_tracks_saved_for_later_until_they_are_queued() {
    let mut harness = harness(fixtures::queue_alternatives);
    let at = key_center(&mut harness, "later-view");
    harness.click_at(at);
    assert!(harness.app.page == Page::Catalog && harness.app.catalog.shelf.open);
    harness.app.page = Page::Downloads;
    harness.advance(std::time::Duration::from_secs(1));
    let at = key_center(&mut harness, "later-add");
    harness.click_at(at);
    assert_eq!(harness.app.url.text.split_whitespace().count(), 2);
    assert_eq!((harness.app.later_waiting(), harness.app.settings.saved.later.len()), (0, 2));
    harness.app.enqueue();
    assert!(harness.app.settings.saved.later.is_empty());
    assert_eq!(harness.app.jobs.len(), 4);
}

#[test]
fn the_drop_zones_of_extensions_and_the_verifier_look_and_answer_alike() {
    let mut extensions = harness(fixtures::extensions_empty);
    let mut verifier = harness(fixtures::flac_checker_empty);
    let at = key_center(&mut extensions, "drop-zone");
    assert_eq!(at, key_center(&mut verifier, "flac-empty"));
    // Away from the text: resting, at every step of the fade and hovered.
    let spot = (at.0 - 300.0, at.1 + 100.0);
    let (idle, other) = (pixel(&extensions, spot), pixel(&verifier, spot));
    assert_eq!(idle, other);
    extensions.move_to(spot);
    verifier.move_to(spot);
    for _ in 0..30 {
        extensions.advance(Duration::from_millis(16));
        verifier.advance(Duration::from_millis(16));
        let (now, other) = (pixel(&extensions, spot), pixel(&verifier, spot));
        assert_eq!(now, other);
        assert!(now.abs_diff(idle) < 20, "a subtle highlight, not a grey flash: {idle:?} to {now:?}");
    }
    assert_ne!(pixel(&extensions, spot), idle, "the zone answers to the pointer");
    extensions.click_at(spot);
    assert!(extensions.app.browsing_packages);
    // The button in it opens the same dialog.
    let mut extensions = harness(fixtures::extensions_empty);
    let at = key_center(&mut extensions, "install-extension");
    extensions.click_at(at);
    assert!(extensions.app.browsing_packages);
}

#[test]
fn wide_windows_keep_page_content_within_a_width() {
    use super::theme::{ISLAND_GAP, PAGE_MAX, SIDEBAR};
    crate::HEADLESS.store(true, Ordering::Relaxed);
    let sidebar = SIDEBAR + 2.0 * ISLAND_GAP;
    let middle = (sidebar + 2560.0 - ISLAND_GAP) / 2.0;
    for (scene, left, right) in [
        (fixtures::settings as fn(&mut App), "settings-nav-downloads", "open-output"),
        (fixtures::home, "queue-options", "destination"),
        (fixtures::library, "library-filters/segment0", "clear-history"),
        (fixtures::extensions_page, "extension-filters/segment0", "remove-all-extensions"),
        (fixtures::flac_checker_empty, "flac-empty", "flac-empty"),
        (fixtures::catalog_results, "catalog-input", "catalog-saved"),
    ] {
        let mut app = App::default();
        scene(&mut app);
        let mut harness = Harness::with(Setup::new().size(2560, 1080), app);
        harness.frame();
        harness.settle();
        super::kit::record_keys();
        super::kit::take_keys();
        harness.frame();
        let keys = super::kit::take_keys();
        let rect = |key: &str| keys.iter().find(|(k, _)| k == key).unwrap_or_else(|| panic!("no widget keyed {key}")).1;
        let (from, to) = (rect(left).x, rect(right).x + rect(right).w);
        // A field is measured from its text, after its icon and the padding of its box.
        let (start, end) = (middle - PAGE_MAX / 2.0, middle + PAGE_MAX / 2.0);
        assert!((start - 1.0..start + 50.0).contains(&from), "{left} starts at {from}, not {start}");
        assert!((end - 50.0..end + 1.0).contains(&to), "{right} ends at {to}, not {end}");
    }
}

#[test]
fn back_and_next_walk_through_pages_and_settings_sections() {
    use crate::app::SettingsSection;
    let mut harness = harness(fixtures::home);
    assert_eq!(steps(&mut harness), (false, false));
    harness.click(Role::Link, "Library");
    harness.click(Role::Link, "Settings");
    click_key(&mut harness, "settings-nav-appearance");
    assert_eq!(harness.app.settings_section, SettingsSection::Appearance);

    click_key(&mut harness, "go-back");
    assert_eq!((harness.app.page, harness.app.settings_section), (Page::Settings, SettingsSection::Downloads));
    click_key(&mut harness, "go-back");
    assert_eq!(harness.app.page, Page::Library);
    click_key(&mut harness, "go-back");
    assert_eq!(harness.app.page, Page::Downloads);
    assert!(!steps(&mut harness).0);

    for _ in 0..3 {
        click_key(&mut harness, "go-next");
    }
    assert_eq!((harness.app.page, harness.app.settings_section), (Page::Settings, SettingsSection::Appearance));
    assert!(!steps(&mut harness).1);

    // Going somewhere else after Back leaves nothing to go on to.
    click_key(&mut harness, "go-back");
    harness.click(Role::Link, "Extensions");
    assert!(!steps(&mut harness).1);
    click_key(&mut harness, "go-back");
    assert_eq!(harness.app.page, Page::Settings);
}

#[test]
fn back_leaves_the_saved_shelf_and_keeps_the_open_collection() {
    let mut harness = harness(fixtures::catalog_collection);
    click_key(&mut harness, "catalog-saved");
    assert!(harness.app.catalog.shelf.open);
    harness.click(Role::Link, "Library");
    click_key(&mut harness, "go-back");
    assert!(harness.app.page == Page::Catalog && harness.app.catalog.shelf.open);
    click_key(&mut harness, "go-back");
    assert!(!harness.app.catalog.shelf.open);
    assert_eq!(harness.app.catalog.result.as_ref().unwrap().title, "Road Trip");
    click_key(&mut harness, "go-next");
    assert!(harness.app.catalog.shelf.open);
    // The sidebar's Catalog leaves the shelf too.
    harness.click(Role::Link, "Catalog");
    assert!(!harness.app.catalog.shelf.open);
}

#[test]
fn back_and_next_restore_catalog_views() {
    let mut harness = harness(fixtures::catalog_collection);
    let title = |harness: &Harness<App>| harness.app.catalog.result.as_ref().map(|page| page.title.clone());
    let selected = harness.app.catalog.result.as_ref().unwrap().items[0].url.clone();
    harness.app.catalog.selected.insert(selected);
    harness.app.catalog.fixture_collection("https://www.deezer.com/album/1");
    assert_eq!(title(&harness), None, "a new view starts empty");
    let mut album = crate::catalog::ResultPage {
        title: "Album".into(), note: String::new(), items: Vec::new(), next: None, artwork: None, sections: Vec::new(),
    };
    harness.app.catalog.result = Some(album.clone());
    harness.frame();
    click_key(&mut harness, "go-back");
    assert_eq!(title(&harness).as_deref(), Some("Road Trip"));
    assert_eq!(harness.app.catalog.selected.len(), 1);
    assert_eq!(harness.app.catalog.input.text, "https://www.deezer.com/playlist/1234567");
    click_key(&mut harness, "go-next");
    assert_eq!(title(&harness).as_deref(), Some("Album"));
    assert!(harness.app.catalog.selected.is_empty());

    // A view Next can no longer reach is dropped, and so are those of a removed extension.
    click_key(&mut harness, "go-back");
    harness.app.catalog.fixture_collection("https://www.deezer.com/album/2");
    album.title = "Other".into();
    harness.app.catalog.result = Some(album);
    harness.frame();
    assert!(!steps(&mut harness).1);
    harness.app.catalog.clear_for_removed("deezer-web");
    assert!(!steps(&mut harness).0);
}

#[test]
fn back_closes_the_full_player_first() {
    let mut harness = harness(fixtures::full_player);
    let page = harness.app.page;
    click_key(&mut harness, "go-back");
    assert!(!harness.app.player_full);
    assert_eq!(harness.app.page, page);
}

#[test]
fn saved_tracks_and_collections_show_their_covers() {
    let mut harness = harness(fixtures::catalog_collection);
    let cover = "https://example.com/track-art.jpg";
    harness.app.save_later(0);
    harness.app.collect_catalog(crate::catalog::shelf::Action::Save);
    let saved = &harness.app.settings.saved;
    assert_eq!(saved.later.last().unwrap().artwork.as_deref(), Some(cover));
    assert_eq!(saved.collections[0].artwork.as_deref(), Some(cover), "a collection without a cover takes its first track's");

    // Ones saved before covers were kept get theirs from the next results that hold them.
    harness.app.settings.saved.later.last_mut().unwrap().artwork = None;
    harness.app.settings.saved.collections[0].artwork = None;
    harness.app.complete_saved_artwork();
    let saved = &harness.app.settings.saved;
    assert_eq!(saved.later.last().unwrap().artwork.as_deref(), Some(cover));
    assert_eq!(saved.collections[0].artwork.as_deref(), Some(cover));

    harness.app.catalog.shelf.open = true;
    harness.app.catalog.shelf.tab = 1;
    harness.advance(Duration::from_millis(500));
    let empty = harness.snapshot().pixels.clone();
    harness.app.catalog_artwork_loaded(cover.into(), Some(crate::LOGO.to_vec()));
    std::thread::sleep(Duration::from_millis(300));
    harness.advance(Duration::from_millis(500));
    assert!(harness.app.catalog.artwork(cover).is_some());
    assert_ne!(harness.snapshot().pixels, empty, "the cover takes the icon's place");
}

#[test]
fn a_track_waiting_for_a_service_is_cancelled_from_its_row() {
    use crate::jobs::Status;
    let mut harness = harness(fixtures::choose);
    let id = harness.app.jobs[0].id;
    let cancel = key_center(&mut harness, &format!("cancel-{id}"));
    let service = key_center(&mut harness, &format!("choose-{id}-0"));
    assert!(cancel.1 < service.1 && cancel.0 > service.0, "Cancel is with the row's actions, not among the services");
    harness.click_at(cancel);
    assert_eq!((harness.app.jobs.len(), &harness.app.jobs[0].status), (1, &Status::Cancelled));
}

#[test]
fn buttons_answer_to_the_pointer() {
    // The brightest change anywhere in the button's box, away from its text and icon.
    for (scene, keys) in [
        (fixtures::queue as fn(&mut App), &["cancel-all", "toggle-pause", "queue-filter-done", "extension-pick/segment1", "destination", "queue-more", "sidebar-version"][..]),
        (fixtures::choose, &["choose-1-0"]),
        (fixtures::settings, &["change-output", "settings-nav-queue"]),
        (fixtures::catalog_collection, &["catalog-saved", "later-0"]),
        (fixtures::light, &["cancel-all", "queue-filter-done"]),
    ] {
        for key in keys {
            let mut harness = harness(scene);
            super::kit::record_keys();
            super::kit::take_keys();
            harness.frame();
            let found = super::kit::take_keys();
            let rect = found.iter().rev().find(|(k, _)| k == key).unwrap_or_else(|| panic!("no widget keyed {key}")).1;
            let spot = (rect.x + 3.0, rect.y + rect.h / 2.0);
            let idle = pixel(&harness, spot);
            harness.move_to((rect.x + rect.w / 2.0, rect.y + rect.h / 2.0));
            harness.advance(Duration::from_millis(600));
            let over = pixel(&harness, spot);
            assert!(over.abs_diff(idle) >= 12, "{key} goes from {idle} to {over} under the pointer");
        }
    }
}

#[test]
fn catalog_platforms_stay_on_one_line() {
    crate::HEADLESS.store(true, Ordering::Relaxed);
    let mut widths = Vec::new();
    // The smallest window holds all names; one narrower keeps only the chosen platform's.
    for window in [1024, 860] {
        let mut app = App::default();
        fixtures::catalog_platforms(&mut app);
        let mut harness = Harness::with(Setup::new().size(window, 600), app);
        harness.settle();
        super::kit::record_keys();
        super::kit::take_keys();
        harness.frame();
        let keys = super::kit::take_keys();
        let chips: Vec<_> = keys.iter().filter(|(key, _)| key.starts_with("catalog-provider-")).map(|(_, rect)| *rect).collect();
        assert_eq!(chips.len(), 7);
        assert!(chips.iter().all(|chip| chip.y == chips[0].y), "at {window}: {chips:?}");
        let width = |id: &str| keys.iter().find(|(key, _)| key == &format!("catalog-provider-{id}")).unwrap().1.w;
        widths.push((width("deezer-web"), width("tidal-web")));
    }
    assert!(widths[0].0 == widths[1].0 && widths[0].1 > 50.0 && widths[1].1 < 40.0, "{widths:?}");
}

#[test]
fn only_catalog_extensions_pass_their_options_to_catalog_commands() {
    let mut app = crate::fixtures::app();
    let mut apple = crate::fixtures::installed("apple-web").manifest;
    app.settings.options.insert("apple-web/country".into(), "jp".into());
    assert_eq!(app.catalog_option_args(&apple), ["--country", "jp"]);
    // An extension that also tags files would refuse its tag options here.
    apple.catalog_only = false;
    assert!(app.catalog_option_args(&apple).is_empty());
}

#[test]
fn catalog_results_can_show_one_kind() {
    use crate::catalog::Kind;
    let mut harness = harness(fixtures::catalog_results);
    let keys = |harness: &mut Harness<App>| {
        super::kit::record_keys();
        super::kit::take_keys();
        harness.frame();
        super::kit::take_keys().into_iter().map(|(key, _)| key).collect::<Vec<_>>()
    };
    assert!(keys(&mut harness).contains(&"catalog-select-all".to_owned()));
    click_key(&mut harness, "catalog-kind-albums");
    assert_eq!(harness.app.catalog.only, Some(Kind::Album));
    let shown = keys(&mut harness);
    assert!(shown.contains(&"catalog-item-1".to_owned()), "the album stays: {shown:?}");
    assert!(!shown.contains(&"catalog-item-2".to_owned()), "the artist is hidden");
    assert!(!shown.contains(&"catalog-select-all".to_owned()), "no hidden tracks to select");

    // An album's own page has only tracks, which the choice does not hide.
    let page = harness.app.catalog.result.as_mut().unwrap();
    page.items.retain(|item| item.kind == Kind::Track);
    let shown = keys(&mut harness);
    assert!(shown.contains(&"catalog-select-all".to_owned()) && !shown.iter().any(|key| key.starts_with("catalog-kind-")));
}
