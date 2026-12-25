//! Library: rows and their menu, filters, details, the FLAC editor, scanning and playback.

use super::support::*;
use crate::app::{App, LibrarySort, Msg, Page};
use crate::fixtures;
use crate::jobs::Status;
use crate::library::SidecarInfo;
use crate::ui::theme::{ISLAND_GAP, MIN_WINDOW};
use cpui::{Key, Rect, Shortcut};
use cpui_test::{Harness, Role, Setup};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

/// The tracks listed on the page, by their place in the history, from the top down.
fn listed(harness: &mut Harness<App>) -> Vec<usize> {
    let mut rows: Vec<(f32, usize)> = keys(harness)
        .iter()
        .filter_map(|(key, rect)| Some((rect.y, key.strip_prefix("remove-entry-")?.parse().ok()?)))
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, index)| index).collect()
}

/// Opens the menu of row `index` and returns the keys in it.
fn open_menu(harness: &mut Harness<App>, index: usize) -> Vec<String> {
    let closed: Vec<String> = keys(harness).into_iter().map(|(key, _)| key).collect();
    click_key(harness, &format!("entry-more-{index}"));
    assert_eq!(harness.app.library_menu, Some(index));
    let scrim = format!("entry-menu-{index}-scrim");
    keys(harness).into_iter().map(|(key, _)| key).filter(|key| !closed.contains(key) && *key != scrim).collect()
}

/// Chooses `item` in the menu of row `index`.
fn choose(harness: &mut Harness<App>, index: usize, item: &str) {
    open_menu(harness, index);
    click_key(harness, item);
    assert_eq!(harness.app.library_menu, None, "a choice closes the menu");
}

/// Replaces the text of the field `key` by typing.
fn type_over(harness: &mut Harness<App>, key: &str, text: &str) {
    click_key(harness, key);
    harness.shortcut(Shortcut::command('a'));
    harness.type_text(text);
    harness.frame();
}

/// Lets background work run, with a data folder of its own that goes when the result is dropped.
fn connect(harness: &mut Harness<App>) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    harness.app.paths.root = home.path().into();
    harness.app.link = Some(crate::app::Link::new(std::sync::Arc::new(|| {})));
    home
}

/// Waits until background work brings an error or a warning, and returns it.
fn notice(harness: &mut Harness<App>) -> String {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        harness.frame();
        if let Some(notice) = harness.app.notice.take() {
            return notice.message;
        }
        assert!(Instant::now() < deadline, "no notice came");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The top of the first label that contains `text`.
fn top_of(harness: &Harness<App>, text: &str) -> f32 {
    harness
        .all(Role::Label)
        .iter()
        .filter(|label| label.name().is_some_and(|name| name.contains(text)))
        .map(|label| label.rect().y)
        .min_by(f32::total_cmp)
        .unwrap_or_else(|| panic!("{text:?} is not shown"))
}

/// How red the reddest pixel in `rect` is: 0 for greys.
fn redness(harness: &Harness<App>, rect: Rect) -> u32 {
    let shot = harness.snapshot();
    let mut most = 0;
    for y in rect.y as usize..(rect.y + rect.h) as usize {
        for x in rect.x as usize..(rect.x + rect.w) as usize {
            let [_, r, g, b] = shot.pixels[y * shot.width as usize + x].to_be_bytes().map(u32::from);
            most = most.max(r.saturating_sub(g.max(b)));
        }
    }
    most
}

#[test]
fn a_track_shows_where_it_came_from_and_older_links_stay_generic() {
    let mut harness = harness(fixtures::library_sources);
    harness.click(Role::Link, "Downloads");
    harness.click(Role::Link, "Library");
    let mut lefts = Vec::new();
    for (index, name) in [(0, "Tidal"), (2, "Local File"), (3, "Audio Source")] {
        let icon = key_rect(&mut harness, &format!("source-entry-{index}"));
        let row = key_rect(&mut harness, &format!("remove-entry-{index}"));
        let beside = |harness: &Harness<App>| {
            harness.all(Role::Label).iter().any(|label| {
                let rect = label.rect();
                label.name() == Some(name) && rect.y < row.y + row.h + 40.0 && rect.y + rect.h > row.y
            })
        };
        harness.leave();
        harness.advance(Duration::from_secs(2));
        assert!(!beside(&harness), "the row of {name} names its source only in a tooltip");
        harness.move_to((icon.x + icon.w / 2.0, icon.y + icon.h / 2.0));
        harness.advance(Duration::from_secs(2));
        assert!(beside(&harness), "the source of track {index} is {name}");
        lefts.push(icon.x);
    }
    assert!(lefts.iter().all(|left| (left - lefts[0]).abs() < 0.5), "the icons line up: {lefts:?}");
}

#[test]
fn destructive_buttons_are_red() {
    for (scene, key, filled) in [
        (fixtures::queue as fn(&mut App), "cancel-1", false),
        (fixtures::queue, "remove-4", false),
        (fixtures::library, "clear-history", false),
        (fixtures::library, "remove-entry-0", false),
        (fixtures::library_batch, "library-batch-remove", true),
        (fixtures::extensions_page, "remove-hermes", false),
        (fixtures::settings, "settings-clear-history", true),
    ] {
        let mut harness = harness(scene);
        if key.starts_with("settings-") {
            click_key(&mut harness, "settings-nav-storage");
        }
        let rect = key_rect(&mut harness, key);
        assert!(redness(&harness, rect) > 60, "{key} is not red: {}", redness(&harness, rect));
        let edge = Rect::new(rect.x + 4.0, rect.y + rect.h / 2.0, 2.0, 2.0);
        assert_eq!(redness(&harness, edge) > 60, filled, "{key} is filled: {filled}");
    }
    let mut harness = harness(fixtures::library);
    let export = key_rect(&mut harness, "library-export");
    assert!(redness(&harness, export) < 20, "other buttons are not");

    // What asks first is red where it is confirmed.
    click_key(&mut harness, "clear-history");
    assert_eq!(harness.app.history.len(), 4, "the library is cleared only once confirmed");
    let confirm = harness.get(Role::Button, "Clear Library").rect();
    assert!(redness(&harness, confirm) > 60);
    harness.click(Role::Button, "Cancel");
    harness.advance(Duration::from_millis(500));
    assert_eq!(harness.app.history.len(), 4, "Cancel keeps the library");
    click_key(&mut harness, "clear-history");
    harness.click(Role::Button, "Clear Library");
    assert!(harness.app.history.is_empty());

    let mut harness = self::harness(fixtures::queue_cancel_confirmation);
    harness.advance(Duration::from_secs(1));
    let confirm = harness.all(Role::Button).into_iter().rfind(|button| button.name() == Some("Cancel All")).unwrap().rect();
    assert!(redness(&harness, confirm) > 60);
}

#[test]
fn a_single_tracks_actions_answer_to_the_pointer_and_remove_it() {
    let mut harness = harness(fixtures::library_single);
    for key in ["remove-entry-0", "entry-more-0"] {
        let rect = key_rect(&mut harness, key);
        // Inside the button, away from its icon.
        let spot = (rect.x + 3.0, rect.y + rect.h / 2.0);
        harness.move_to((rect.x - 400.0, rect.y));
        harness.advance(Duration::from_millis(600));
        let row = pixel(&harness, spot);
        harness.move_to((rect.x + rect.w / 2.0, rect.y + rect.h / 2.0));
        harness.advance(Duration::from_millis(600));
        assert_ne!(pixel(&harness, spot), row, "{key} stands out from its highlighted row");
    }
    click_key(&mut harness, "remove-entry-0");
    assert!(harness.app.history.is_empty());
    assert!(shows(&harness, "No Tracks Yet"));
    click_key(&mut harness, "undo");
    assert_eq!(listed(&mut harness), [0]);
    click_key(&mut harness, "remove-entry-0");
    click_key(&mut harness, "go-downloads");
    assert_eq!(harness.app.page, Page::Downloads, "the empty Library leads to Downloads");

    // Among others, the button removes its own track and Undo puts it back in its place.
    let mut harness = self::harness(fixtures::library);
    let before = harness.app.history.clone();
    click_key(&mut harness, "remove-entry-2");
    assert_eq!(harness.app.history, [&before[..2], &before[3..]].concat());
    click_key(&mut harness, "undo");
    assert_eq!(harness.app.history, before);
}

#[test]
fn a_long_library_scrolls_by_dragging_its_scrollbar() {
    let size = (1280.0, 720.0);
    let mut harness = harness_at(fixtures::library_overflow, size);
    let top = key_rect(&mut harness, "library-filters/segment0").y;
    let bar = (size.0 - ISLAND_GAP - 5.0, top + 12.0);
    let away = (100.0, 400.0);
    harness.move_to(away);
    harness.advance(Duration::from_secs(2));
    let hidden = pixel(&harness, bar);
    let row = key_rect(&mut harness, "remove-entry-0");
    assert!(row.x + row.w < bar.0 - 8.0, "the bar covers no button");
    assert!(!listed(&mut harness).contains(&15));

    // The bar shows while the pointer is over the list.
    harness.move_to((600.0, 400.0));
    harness.advance(Duration::from_secs(1));
    assert_ne!(pixel(&harness, bar), hidden, "the scrollbar shows");
    harness.move_to(bar);
    harness.advance(Duration::from_secs(1));
    harness.drag_at(bar, (bar.0, size.1 - 2.0));
    harness.advance(Duration::from_millis(500));
    let rows = listed(&mut harness);
    assert!(rows.contains(&15) && !rows.contains(&0), "the drag ends at the last track: {rows:?}");
    let last = key_rect(&mut harness, "remove-entry-15");
    let page = key_rect(&mut harness, "sidebar-version").y;
    assert!(last.y + last.h < page, "the last track is in view");

    let mut single = harness_at(fixtures::library_single, size);
    let at = key_rect(&mut single, "remove-entry-0");
    single.move_to(away);
    single.advance(Duration::from_secs(2));
    let bar = (bar.0, at.y);
    let empty = pixel(&single, bar);
    single.move_to((600.0, 400.0));
    single.advance(Duration::from_secs(1));
    assert_eq!(pixel(&single, bar), empty, "one track needs no scrollbar");
}

#[test]
fn outdated_web_metadata_asks_for_an_update_instead_of_a_lookup() {
    let mut harness = harness(fixtures::library_outdated_metadata);
    choose(&mut harness, 0, "lookup-0");
    assert!(shows(&harness, "Update Required"));
    click_key(&mut harness, "lookup-0-tidal-web");
    assert!(harness.app.jobs.is_empty());
    assert_eq!(harness.app.page, Page::Library);
    assert!(harness.app.notice.as_ref().is_some_and(|notice| notice.message.contains("v1.0.1")));
    assert!(shows(&harness, "v1.0.1"));
}

#[test]
fn a_chosen_lookup_runs_on_its_row_without_a_second_library_entry() {
    use crate::runner::JobEvent;
    fn scene(s: &mut App) {
        fixtures::library_lookups(s);
        fixtures::separate_files(s);
    }
    let mut harness = harness(scene);
    choose(&mut harness, 0, "lookup-0");
    for action in ["Lyrics & Metadata", "Get Lyrics", "Tag FLAC", "Export JSON"] {
        assert!(shows(&harness, action) || harness.all(Role::Heading).iter().any(|h| h.name() == Some(action)), "{action}");
    }
    let shown = keys(&mut harness);
    for provider in [
        "betterlyrics", "lrclib", "lrc-red", "lyricsplus", "musixmatch", "musicbrainz",
        "spotify-web", "tidal-web", "deezer-web", "qobuz-web", "amazon-web",
    ] {
        assert!(shown.iter().any(|(key, _)| *key == format!("lookup-0-{provider}")), "{provider} is a choice");
    }
    assert!(harness.app.jobs.is_empty(), "opening the picker does not start a lookup");
    click_key(&mut harness, "lookup-close");
    assert!(harness.app.lookup_picker.is_none());
    assert!(!has_key(&mut harness, "lookup-0-musixmatch"));
    choose(&mut harness, 1, "lookup-1");
    assert!(has_key(&mut harness, "lookup-1-musixmatch"));
    harness.key(Key::Escape);
    harness.advance(Duration::from_secs(1));
    assert!(harness.app.lookup_picker.is_none(), "Escape closes it as well");

    choose(&mut harness, 0, "lookup-0");
    click_key(&mut harness, "lookup-0-musixmatch");
    assert_eq!(harness.app.page, Page::Library, "lookups stay with their track");
    assert!(harness.app.lookup_picker.is_none());
    let file = std::path::absolute(&harness.app.history[0].files[0]).unwrap();
    let job = &mut harness.app.jobs[0];
    assert_eq!((job.extension.manifest.id.as_str(), &job.status), ("musixmatch", &Status::Queued));
    assert_eq!(job.lookup_file, Some(file), "the lookup is for the row's own file");
    let id = job.id;
    job.status = Status::Running;
    job.handle = Some(crate::runner::JobHandle::detached());
    assert!(has_key(&mut harness, "lookup-running-0"), "its row shows it at work");
    assert!(!has_key(&mut harness, "lookup-running-1"), "and no other row");
    let count = harness.app.history.len();
    let saved = r#"@flacora {"event":"saved","path":"C:/Music/Golden.lrc"}"#;
    harness.app.job_event(id, JobEvent::Line(saved.into()));
    harness.app.job_event(id, JobEvent::Exit(Ok(0)));
    harness.advance(Duration::from_millis(500));
    assert!(!has_key(&mut harness, "lookup-running-0"));
    assert!(shows(&harness, "Lyrics added to \"Golden\""));
    assert_eq!(harness.app.history.len(), count);

    // In the running app the saved files are checked in the background first.
    choose(&mut harness, 0, "lookup-0");
    click_key(&mut harness, "lookup-0-musicbrainz");
    let job = harness.app.jobs.last_mut().unwrap();
    let id = job.id;
    job.status = Status::Running;
    harness.app.apply(Msg::JobValidated(id, Ok(vec!["C:/Music/Golden.json".into()])));
    harness.frame();
    harness.frame();
    assert!(shows(&harness, "Tags updated for \"Golden\""));
    assert_eq!(harness.app.history.len(), count);
}

#[test]
fn closing_a_rows_dialog_returns_the_keyboard_to_the_row() {
    let mut harness = harness(fixtures::library_lookups);
    choose(&mut harness, 0, "lookup-0");
    click_key(&mut harness, "lookup-close");
    let more = key_center(&mut harness, "entry-more-0");
    assert_eq!(harness.focused().map(|widget| widget.center()), Some(more));
}

#[test]
fn clearing_the_search_lists_every_track_again() {
    let mut harness = harness_at(fixtures::library, MIN_WINDOW);
    assert!(!has_key(&mut harness, "library-clear-search"), "nothing to clear yet");
    type_over(&mut harness, "search", "Deezer");
    assert_eq!(listed(&mut harness), [3]);
    assert!(shows(&harness, "1 of 4 Tracks"));
    // The button is beside the text, not over it or past the window's edge.
    let (field, clear) = (key_rect(&mut harness, "search"), key_rect(&mut harness, "library-clear-search"));
    let view = key_rect(&mut harness, "library-view");
    assert!(field.x + field.w <= clear.x && clear.x + clear.w <= view.x, "{field:?} {clear:?} {view:?}");

    click_key(&mut harness, "library-clear-search");
    assert!(harness.app.search.text.is_empty());
    assert!(!has_key(&mut harness, "library-clear-search"));
    assert_eq!(listed(&mut harness), [0, 1, 2, 3]);
}

#[test]
fn clearing_the_search_keeps_the_field_ready_to_type_in() {
    let mut harness = harness_at(fixtures::library_search, MIN_WINDOW);
    click_key(&mut harness, "library-clear-search");
    assert!(harness.app.search.focused);
    harness.type_text("Qobuz");
    harness.frame();
    assert_eq!(harness.app.search.text, "Qobuz");
    assert_eq!(listed(&mut harness), [2]);
}

#[test]
fn the_search_shortcut_types_into_the_library_search() {
    let mut harness = harness(fixtures::library);
    harness.shortcut(Shortcut::command('f'));
    harness.frame();
    harness.type_text("Deezer");
    harness.frame();
    assert_eq!(harness.app.search.text, "Deezer");
    assert_eq!(listed(&mut harness), [3]);
}

#[test]
fn a_lyrics_file_is_embedded_by_hand_without_any_lookup_extension() {
    let mut harness = harness(fixtures::library_local_lyrics);
    harness.advance(Duration::from_secs(1));
    click_key(&mut harness, "embed-0-lrc");
    assert_eq!(harness.app.pending_writes.len(), 1);
    assert!(harness.app.jobs.is_empty());
    let button = harness.get(Role::Button, "Embed LRC");
    assert!(button.node.is_disabled(), "it waits for the write to end");
    let file = harness.app.history[0].files[0].clone();
    harness.app.pending_writes.clear();
    harness.app.track_specs.get_mut(&file).unwrap().as_mut().unwrap().embedded_lyrics = true;
    assert!(!has_key(&mut harness, "embed-0-lrc"));
    assert!(shows(&harness, "Embedded in FLAC"));

    harness.key(Key::Escape);
    harness.advance(Duration::from_secs(1));
    let menu = open_menu(&mut harness, 0);
    assert!(menu.contains(&"inspect-entry-0".to_owned()), "{menu:?}");
    assert!(!menu.contains(&"lookup-0".to_owned()), "no installed extension looks anything up");
}

#[test]
fn a_missing_file_offers_only_what_still_works_and_can_be_removed() {
    fn scene(s: &mut App) {
        fixtures::library(s);
        s.history[0].files = vec!["C:/Music/Present.flac".into()];
        s.history[1].files = vec!["C:/Music/Missing.flac".into()];
        s.history[1].url = "https://tidal.com/track/441821360".into();
        for (file, exists) in [("C:/Music/Present.flac", true), ("C:/Music/Missing.flac", false)] {
            let sidecars = if exists { vec![("LRC".into(), "C:/Music/Present.lrc".into())] } else { Vec::new() };
            s.library_files.insert(file.into(), SidecarInfo { exists, sidecars, ..Default::default() });
        }
    }
    let mut harness = harness(scene);
    choose(&mut harness, 0, "inspect-entry-0");
    assert!(harness.app.track_inspector.is_some());
    assert!(shows(&harness, "C:/Music/Present.flac"), "the details show");
    harness.key(Key::Escape);
    harness.advance(Duration::from_secs(1));

    assert!(shows(&harness, "4 Tracks · 1 Missing"));
    assert!(!has_key(&mut harness, "play-entry-1") && has_key(&mut harness, "play-entry-0"), "only a file that exists plays");
    let mut menu = open_menu(&mut harness, 1);
    menu.sort();
    assert_eq!(menu, ["locate-entry-1", "redownload-entry-1"]);
    harness.key(Key::Escape);
    harness.advance(Duration::from_millis(500));
    let url = std::mem::take(&mut harness.app.history[1].url);
    assert_eq!(open_menu(&mut harness, 1), ["locate-entry-1"], "without a link there is nothing to download again");
    harness.app.history[1].url = url;
    harness.key(Key::Escape);
    harness.advance(Duration::from_millis(500));
    click_key(&mut harness, "remove-missing");
    assert_eq!(harness.app.history.len(), 3);
    assert!(harness.app.history.iter().all(|entry| !entry.files[0].ends_with("Missing.flac")));
    assert!(has_key(&mut harness, "library-status-filters/segment1") && !has_key(&mut harness, "remove-missing"));
    click_key(&mut harness, "undo");
    assert_eq!(harness.app.history.len(), 4);

    choose(&mut harness, 1, "redownload-entry-1");
    assert_eq!((harness.app.page, harness.app.jobs.len()), (Page::Downloads, 1));
    assert_eq!(harness.app.jobs[0].url, "https://tidal.com/track/441821360");
}

#[test]
fn the_catalog_marks_tracks_in_the_library_and_queues_one_without_leaving() {
    fn scene(s: &mut App) {
        fixtures::catalog_results(s);
        s.history[0].url = "https://www.deezer.com/track/3412534581".into();
    }
    let without = harness(fixtures::catalog_results);
    assert!(!shows(&without, "In Library"));
    let mut harness = harness(scene);
    assert!(shows(&harness, "In Library"));
    let mark = harness.get(Role::Label, "In Library").rect();
    let quick = key_rect(&mut harness, "catalog-quick-0");
    assert!(mark.y < quick.y + quick.h && mark.y + mark.h > quick.y, "the mark is on the track's own row");
    click_key(&mut harness, "catalog-quick-0");
    assert_eq!(harness.app.page, Page::Catalog, "queueing one track stays in the Catalog");
    let [job] = harness.app.jobs.as_slice() else { panic!("one download is queued") };
    assert_eq!(job.url, "https://www.deezer.com/track/3412534581");
    assert!(shows(&harness, "Queued \"Golden\" for download"));
}

#[test]
fn several_flacs_are_edited_at_once_and_their_cover_can_be_extracted() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(fixtures::library);
    harness.app.history.truncate(3);
    let missing = dir.path().join("missing.flac").to_string_lossy().into_owned();
    harness.app.library_files.insert(missing.clone(), SidecarInfo::default());
    harness.app.history[2].files = vec![missing];
    harness.app.paths.root = dir.path().into();
    for (index, track) in harness.app.history.iter_mut().take(2).enumerate() {
        let path = dir.path().join(format!("track{index}.flac"));
        fs::write(&path, include_bytes!("../../fixtures/flac-checker-test.flac")).unwrap();
        let mut tag = metaflac::Tag::read_from_path(&path).unwrap();
        tag.set_vorbis("TITLE", vec![format!("Track {index}")]);
        tag.set_vorbis("ARTIST", vec!["HUNTR/X"]);
        tag.save().unwrap();
        track.files = vec![path.to_string_lossy().into_owned()];
    }
    harness.frame();
    click_key(&mut harness, "library-select-toggle");
    click_key(&mut harness, "library-select-visible");
    assert!(shows(&harness, "3 Selected"));
    click_key(&mut harness, "edit-selected");
    harness.advance(Duration::from_secs(1));
    assert_eq!(harness.app.editor.files.len(), 2, "a missing file is left out");
    type_over(&mut harness, "edit-field-2", "Updated Album");
    click_key(&mut harness, "editor-tabs/segment1");
    assert!(!has_key(&mut harness, "extract-art"), "there is no cover to extract yet");
    let art = dir.path().join("new.png");
    fs::write(&art, crate::LOGO).unwrap();
    click_key(&mut harness, "choose-art");
    answer_dialog(&mut harness, &[art]);
    assert!(shows(&harness, "Your metadata edits will also be saved."));
    let copy = dir.path().join("copy.png");
    click_key(&mut harness, "extract-art");
    answer_dialog(&mut harness, std::slice::from_ref(&copy));
    assert_eq!(fs::read(copy).unwrap(), crate::LOGO);
    click_key(&mut harness, "editor-tabs/segment0");
    assert!(shows(&harness, "Your replacement cover will also be saved."));
    click_key(&mut harness, "save-editor");
    assert!(harness.app.editor.files.is_empty(), "saving closes the editor");
    assert!(shows(&harness, "Updated 2 FLAC files."));
    for (index, track) in harness.app.history.iter().take(2).enumerate() {
        let path = track.flac_file().unwrap();
        let tag = metaflac::Tag::read_from_path(path).unwrap();
        let field = |key: &str| tag.get_vorbis(key).unwrap().next().map(str::to_owned);
        assert_eq!(field("ALBUM").as_deref(), Some("Updated Album"));
        assert_eq!(field("TITLE"), Some(format!("Track {index}")), "an untouched field keeps each track's value");
        assert_eq!(tag.pictures().next().unwrap().data, crate::LOGO);
        crate::flac_checker::verify_complete(Path::new(path)).unwrap();
        assert_eq!(track.album, "Updated Album");
    }
    assert!(shows(&harness, "HUNTR/X · Updated Album"), "the rows show the new album");
}

#[test]
fn the_editor_turns_album_gain_off_and_cancels() {
    let mut harness = harness(fixtures::gain_editor);
    harness.advance(Duration::from_secs(1));
    assert!(harness.app.editor.album_gain);
    click_key(&mut harness, "album-gain");
    assert!(!harness.app.editor.album_gain);
    click_key(&mut harness, "close-editor");
    assert!(harness.app.editor.files.is_empty());
    assert!(!has_key(&mut harness, "save-editor"));
}

#[test]
fn one_flac_is_edited_from_its_row_and_its_gain_measured() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(fixtures::library_single);
    harness.app.paths.root = dir.path().into();
    let file = dir.path().join("Tone.flac");
    fs::write(&file, include_bytes!("../../fixtures/tone-1s.flac")).unwrap();
    let path = file.to_string_lossy().into_owned();
    harness.app.history[0].files = vec![path.clone()];
    let tag = |key: &str| {
        let tag = metaflac::Tag::read_from_path(&file).unwrap();
        tag.get_vorbis(key).and_then(|mut values| values.next().map(str::to_owned))
    };

    // The details lead to the editor, and Escape leaves the file alone.
    choose(&mut harness, 0, "inspect-entry-0");
    harness.advance(Duration::from_secs(1));
    click_key(&mut harness, "edit-entry-0");
    harness.advance(Duration::from_secs(1));
    assert!(harness.app.track_inspector.is_none() && harness.app.editor.files == [path.clone()]);
    type_over(&mut harness, "edit-field-0", "Discarded");
    harness.key(Key::Escape);
    harness.advance(Duration::from_secs(1));
    assert!(harness.app.editor.files.is_empty(), "Escape cancels the edit");
    assert_ne!(tag("TITLE").as_deref(), Some("Discarded"));

    choose(&mut harness, 0, "tag-entry-0");
    harness.advance(Duration::from_secs(1));
    assert_eq!(harness.app.editor.files, [path]);
    click_key(&mut harness, "editor-tabs/segment1");
    let art = dir.path().join("new.png");
    fs::write(&art, crate::LOGO).unwrap();
    click_key(&mut harness, "choose-art");
    answer_dialog(&mut harness, &[art]);
    click_key(&mut harness, "write-cover-jpg");
    assert!(fs::read(dir.path().join("cover.jpg")).unwrap().starts_with(&[0xFF, 0xD8]), "a JPEG beside the track");

    assert!(harness.find(Role::Button, "Analyze and Save").is_none());
    click_key(&mut harness, "editor-tabs/segment2");
    harness.click(Role::Button, "Analyze and Save");
    harness.frame();
    assert!(harness.app.editor.files.is_empty());
    assert!(shows(&harness, "Updated 1 FLAC file."));
    assert!(tag("REPLAYGAIN_TRACK_GAIN").is_some_and(|gain| gain.ends_with(" dB")));
    assert_eq!(tag("REPLAYGAIN_ALBUM_GAIN"), None, "only asked for with its switch");
}

#[test]
fn the_player_pauses_seeks_changes_volume_and_stays_while_browsing() {
    let mut harness = harness(fixtures::mini_player);
    click_key(&mut harness, "transport-play");
    assert!(!harness.app.player.as_ref().unwrap().playing);
    harness.click(Role::Slider, "Seek");
    let position = harness.app.player.as_ref().unwrap().position;
    assert!((position - 90.0).abs() < 2.0, "the middle of the bar is the middle of the track: {position}");
    harness.frame();
    assert!(shows(&harness, "1:30"));
    assert!(harness.app.settings.volume > 0.65);
    click_key(&mut harness, "player-volume");
    assert_eq!(harness.app.settings.volume, 0.5);
    assert!(shows(&harness, "50%"));

    // The library is grouped by album, so the next listed track is not the next in time.
    let next = listed(&mut harness)[1];
    assert_eq!(next, 3);
    click_key(&mut harness, "transport-next");
    let player = harness.app.player.as_ref().unwrap();
    assert_eq!((&player.file, player.playing), (&harness.app.history[next].files[0], true));
    click_key(&mut harness, "transport-previous");
    assert_eq!(harness.app.player.as_ref().unwrap().file, harness.app.history[0].files[0]);

    harness.click(Role::Link, "Settings");
    assert!(harness.app.player.is_some());
    click_key(&mut harness, "close-player");
    assert!(harness.app.player.is_none());
    assert!(!has_key(&mut harness, "transport-play"));
}

#[test]
fn an_upgrade_requests_only_24_bit_and_leaves_the_original_alone() {
    let mut harness = harness(fixtures::library_hires);
    harness.advance(Duration::from_secs(1));
    let old = harness.app.history[0].clone();
    harness.app.settings.options.insert("nereus/fallback".into(), "cd".into());
    click_key(&mut harness, "try-hires-0-nereus");
    assert_eq!(harness.app.history, [old]);
    let [job] = harness.app.jobs.as_slice() else { panic!("one download is requested") };
    assert_eq!(job.control.quality, Some(crate::extensions::AudioQuality::Hires));
    assert!(!job.control.allow_lower_quality);
    assert_eq!((job.option_values["quality"].as_str(), job.option_values["fallback"].as_str()), ("hires", "off"));
    assert_eq!(harness.app.page, Page::Downloads);
    assert!(shows(&harness, "Requested a separate 24-bit copy"));
}

#[test]
fn replacing_a_flac_by_a_better_copy_needs_a_decision() {
    let mut harness = harness_at(fixtures::library_upgrade, (1180.0, 900.0));
    harness.advance(Duration::from_secs(1));
    harness.click(Role::Button, "Keep Original");
    harness.advance(Duration::from_secs(1));
    assert!(harness.app.browse.upgrade.is_none());
    assert_eq!(harness.app.history[0].audio.bits, 16);
    assert!(harness.app.pending_writes.is_empty());

    click_key(&mut harness, "upgrade-0-3");
    harness.advance(Duration::from_secs(1));
    let (target, source) = (harness.app.history[0].files[0].clone(), harness.app.history[3].files[0].clone());
    let plan = harness.app.browse.upgrade.as_ref().unwrap();
    assert_eq!((&plan.target, &plan.source), (&target, &source));
    assert!(shows(&harness, &format!("Replace {target} with {source}")), "the question names both files");
    assert!(harness.find(Role::Button, "Replace FLAC").is_some());
    assert!(harness.app.pending_writes.is_empty(), "nothing is written before the answer");
    harness.key(Key::Escape);
    harness.advance(Duration::from_secs(1));
    assert!(harness.app.browse.upgrade.is_none() && harness.app.pending_writes.is_empty(), "Escape keeps the original");

    click_key(&mut harness, "upgrade-0-3");
    harness.advance(Duration::from_secs(1));
    harness.click(Role::Button, "Replace FLAC");
    harness.advance(Duration::from_secs(1));
    assert!(harness.app.pending_writes.contains(Path::new(&target)), "only a confirmed upgrade starts");
}

#[test]
fn an_upgrade_is_offered_only_for_an_available_better_copy() {
    fn scene(s: &mut App) {
        fixtures::library_albums(s);
        s.history[0].service = "Tidal".into();
        s.history[0].url = "https://tidal.com/track/441821360".into();
        s.library_files.insert(s.history[0].files[0].clone(), SidecarInfo { exists: true, ..Default::default() });
    }
    let offers = |harness: &mut Harness<App>| -> Vec<String> {
        let shown = keys(harness).into_iter().map(|(key, _)| key);
        shown.filter(|key| ["upgrade-", "try-hires-"].iter().any(|offer| key.starts_with(offer))).collect()
    };
    // Track 0 has 24 bits, track 3 is a 16-bit copy of it.
    let mut harness = harness_at(scene, (1180.0, 900.0));
    choose(&mut harness, 0, "inspect-entry-0");
    harness.advance(Duration::from_secs(1));
    assert!(has_key(&mut harness, "compare-0"));
    assert_eq!(offers(&mut harness), [""; 0], "a 24-bit track needs none");
    harness.key(Key::Escape);
    harness.advance(Duration::from_secs(1));
    choose(&mut harness, 3, "inspect-entry-3");
    harness.advance(Duration::from_secs(1));
    assert_eq!(offers(&mut harness), ["upgrade-3-0"]);
    let better = harness.app.history[0].files[0].clone();
    harness.app.library_files.get_mut(&better).unwrap().exists = false;
    assert_eq!(offers(&mut harness), [""; 0], "the better copy is gone");
    assert!(!has_key(&mut harness, "compare-3"));
}

#[test]
fn track_details_put_actions_above_the_file_table() {
    fn scene(s: &mut App) {
        fixtures::library_upgrade(s);
        s.browse.upgrade = None;
    }
    for size in [(1180.0, 900.0), MIN_WINDOW] {
        let mut harness = harness_at(scene, size);
        harness.advance(Duration::from_secs(1));
        let favorite = key_rect(&mut harness, "favorite-0");
        let table = harness.get(Role::Label, "Album Progress").rect().y.min(top_of(&harness, "C:/Music/3.flac"));
        assert!(favorite.y + favorite.h < table);
        assert!(shows(&harness, "3/14 Tracks"), "the album's progress is in the table");
        for key in ["favorite-0", "edit-entry-0", "compare-0", "upgrade-0-3"] {
            let rect = key_rect(&mut harness, key);
            assert!(rect.y + rect.h < table && rect.x + rect.w < size.0, "{key} is cut off at {size:?}: {rect:?}");
        }
        click_key(&mut harness, "compare-0");
        assert!(harness.app.track_inspector.is_none());
        assert_eq!(listed(&mut harness), [0, 3], "both copies are listed to compare");

        let mut harness = harness_at(fixtures::library_local_lyrics, size);
        harness.advance(Duration::from_secs(1));
        let embed = key_rect(&mut harness, "embed-0-lrc");
        let favorite = key_rect(&mut harness, "favorite-0");
        assert!(embed.y >= favorite.y && embed.y + embed.h < top_of(&harness, "Separate LRC file"));
        assert!(embed.x + embed.w < size.0 && embed.y + embed.h < top_of(&harness, "24-bit / 48 kHz · Stereo"));
    }
}

#[test]
fn the_library_groups_filters_and_favorites_tracks() {
    let mut harness = harness_at(fixtures::library_albums, (1180.0, 900.0));
    assert!(shows(&harness, "KPop Demon Hunters · HUNTR/X · 3/14 Tracks"), "an album shows how complete it is");
    let off = key_rect(&mut harness, "library-duplicates").w;
    click_key(&mut harness, "library-duplicates");
    assert_eq!(listed(&mut harness), [0, 3], "only copies of one recording");
    assert!(key_rect(&mut harness, "library-duplicates").w > off + 8.0, "a filter in use has a check");
    click_key(&mut harness, "bits-24");
    assert_eq!(listed(&mut harness), [0]);
    click_key(&mut harness, "library-reset-view");
    click_key(&mut harness, "rate-44100");
    assert_eq!(listed(&mut harness).len(), 3);
    assert!(!listed(&mut harness).contains(&0));
    click_key(&mut harness, "library-reset-view");
    assert!(!has_key(&mut harness, "library-reset-view"));
    assert_eq!(listed(&mut harness).len(), 4);
    click_key(&mut harness, "rate-96000");
    assert_eq!(listed(&mut harness), [0]);
    click_key(&mut harness, "rate-96000");
    assert_eq!(listed(&mut harness).len(), 4, "a second press turns a filter off");

    click_key(&mut harness, "library-group/segment2");
    assert!(shows(&harness, "HUNTR/X · 4 Tracks"));
    click_key(&mut harness, "library-display/segment1");
    assert!(harness.app.browse.grid && listed(&mut harness).is_empty());
    // While selecting, a cover selects its track.
    click_key(&mut harness, "library-select-toggle");
    click_key(&mut harness, "grid-track-1");
    assert!(harness.app.browse.grid && harness.app.track_inspector.is_none());
    assert!(shows(&harness, "1 Selected"));
    click_key(&mut harness, "library-select-done");
    // Otherwise it leads to its track's details in the list.
    let gone = SidecarInfo::default();
    harness.app.library_files.insert(harness.app.history[1].files[0].clone(), gone);
    harness.frame();
    assert!(harness.find(Role::Label, "Missing").is_some(), "the grid marks a missing file");
    click_key(&mut harness, "grid-track-2");
    harness.advance(Duration::from_secs(1));
    assert_eq!(harness.app.search.text, "Takedown");
    assert_eq!(listed(&mut harness), [2]);
    click_key(&mut harness, "favorite-2");
    assert!(harness.find(Role::Label, "Favorite").is_some());
    harness.key(Key::Escape);
    harness.advance(Duration::from_secs(1));
    click_key(&mut harness, "library-clear-search");
    click_key(&mut harness, "library-favorites");
    assert_eq!(listed(&mut harness), [2]);
    // Filters that leave nothing are cleared in one step.
    type_over(&mut harness, "search", "Golden");
    assert!(shows(&harness, "No Matches"));
    click_key(&mut harness, "library-clear-filters");
    assert_eq!(listed(&mut harness).len(), 4);
}

#[test]
fn a_folder_is_scanned_a_moved_file_found_again_and_a_playlist_exported() {
    use std::io::Write;
    let root = tempfile::tempdir().unwrap();
    let album = root.path().join("Album");
    fs::create_dir(&album).unwrap();
    for (number, name) in [("2", "Second"), ("1", "Étoile")] {
        let mut tag = metaflac::Tag::new();
        tag.push_block(metaflac::Block::StreamInfo(metaflac::block::StreamInfo {
            sample_rate: 44_100,
            bits_per_sample: 16,
            num_channels: 2,
            md5: vec![0; 16],
            ..Default::default()
        }));
        tag.set_vorbis("TITLE", vec![name]);
        tag.set_vorbis("TRACKNUMBER", vec![number]);
        let mut file = fs::File::create(album.join(format!("{name}.flac"))).unwrap();
        tag.write_to(&mut file).unwrap();
        file.write_all(b"frames").unwrap();
    }
    fs::write(album.join("invalid.flac"), b"invalid").unwrap();

    let mut harness = harness(fixtures::library);
    harness.app.history.clear();
    harness.app.paths.root = root.path().into();
    // The empty page and the toolbar both scan; a second time adds nothing.
    for (button, summary) in [
        ("empty-scan-folder", "Added 2 Tracks · 0 Already in Library · 1 unreadable"),
        ("scan-folder", "Added 0 Tracks · 2 Already in Library · 1 unreadable"),
    ] {
        click_key(&mut harness, button);
        answer_dialog(&mut harness, &[root.path().into()]);
        assert!(shows(&harness, summary), "{summary}");
        assert_eq!(harness.app.history.iter().map(|entry| entry.title.as_str()).collect::<Vec<_>>(), ["Étoile", "Second"]);
        assert_eq!(harness.app.history[0].audio.bits, 16);
        assert_eq!(listed(&mut harness).len(), 2);
        assert!(shows(&harness, "Étoile"));
        assert!(!harness.app.scanning);
    }
    // Cancelling the dialog changes nothing.
    click_key(&mut harness, "scan-folder");
    answer_dialog(&mut harness, &[]);
    assert!(!harness.app.scanning && harness.app.history.len() == 2);

    let (from, to) = (album.join("Étoile.flac"), album.join("#Moved.flac"));
    fs::rename(&from, &to).unwrap();
    harness.app.library_files = crate::library::inspect_files(&[from.to_string_lossy().into_owned()]);
    harness.advance(Duration::from_millis(500));
    assert!(shows(&harness, "1 Missing"));
    choose(&mut harness, 0, "locate-entry-0");
    answer_dialog(&mut harness, std::slice::from_ref(&to));
    assert_eq!(harness.app.history[0].flac_file(), to.to_str());
    assert!(!shows(&harness, "1 Missing"));

    let playlist = album.join("test.m3u8");
    click_key(&mut harness, "library-export");
    answer_dialog(&mut harness, std::slice::from_ref(&playlist));
    let text = fs::read_to_string(playlist).unwrap();
    assert!(text.starts_with("#EXTM3U\n"));
    assert!(text.contains("Étoile\n./#Moved.flac\n"), "a name that starts with # is not a comment: {text}");
    assert!(text.ends_with("Second.flac\n"));
    assert!(shows(&harness, "Exported 2 tracks to test.m3u8"));
}

#[test]
fn file_dialogs_ask_for_what_the_library_needs() {
    use crate::compat::{DialogKind, Effect, Tx};
    /// What the dialog asks for: its kind, its suggested name and the extensions it lists.
    fn asked(app: &mut App, ask: impl FnOnce(&mut App, &mut Tx)) -> (DialogKind, Option<String>, Vec<String>) {
        let mut tx = Tx::new();
        ask(app, &mut tx);
        let Some(Effect::Dialog(kind, options, _)) = tx.effects.pop() else { panic!("no file dialog") };
        (kind, options.file_name, options.filters.into_iter().flat_map(|(_, extensions)| extensions).collect())
    }
    let mut app = App::default();
    fixtures::art_editor(&mut app);
    assert_eq!(asked(&mut app, App::pick_scan_folder), (DialogKind::OpenFolder, None, vec![]));
    let track = App::entry_selection_key(&app.history[0]);
    assert_eq!(asked(&mut app, |s, tx| s.relocate(track, tx)), (DialogKind::OpenFile, None, vec!["flac".into()]));
    let (kind, name, extensions) = asked(&mut app, App::export_library);
    assert_eq!((kind, name.as_deref()), (DialogKind::SaveFile, Some("flacora-library.csv")));
    assert_eq!(extensions, ["csv", "m3u8", "json"]);
    let (kind, _, extensions) = asked(&mut app, App::pick_art);
    assert_eq!((kind, extensions.join(" ")), (DialogKind::OpenFile, "jpg jpeg png webp".into()));
    app.editor.art = crate::library::editor::Art::decode(crate::LOGO.to_vec()).ok();
    let (kind, name, _) = asked(&mut app, App::extract_art);
    assert_eq!((kind, name.as_deref()), (DialogKind::SaveFile, Some("cover.png")));
}

#[test]
fn selected_tracks_are_filtered_exported_looked_up_and_removed() {
    fn scene(s: &mut App) {
        fixtures::library_batch(s);
        // The sample tracks share a file; a lookup belongs to one.
        s.history[3].files = vec!["C:/Music/Other.flac".into()];
    }
    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(scene);
    assert!(shows(&harness, "2 Selected"));
    assert!(shows(&harness, "Has Lyrics (1)") && shows(&harness, "Missing (1)"));
    click_key(&mut harness, "library-status-filters/segment1");
    assert_eq!(listed(&mut harness), [0], "the track with a lyrics file");
    click_key(&mut harness, "library-status-filters/segment2");
    assert_eq!(listed(&mut harness), [1], "the track whose file is gone");
    click_key(&mut harness, "library-status-filters/segment0");
    assert_eq!(listed(&mut harness), [0, 1, 2, 3]);

    // Only the selected tracks are exported.
    let csv = dir.path().join("selected.csv");
    click_key(&mut harness, "library-export");
    answer_dialog(&mut harness, std::slice::from_ref(&csv));
    let text = fs::read_to_string(csv).unwrap();
    assert!(text.lines().count() == 3 && text.contains("Tidal") && text.contains("Qobuz"), "{text}");
    assert!(shows(&harness, "Exported 2 tracks"));

    // One lookup is queued for each selected track, and shown on its row.
    click_key(&mut harness, "library-batch-lookup");
    click_key(&mut harness, "batch-lookup-lrclib");
    assert_eq!(harness.app.jobs.len(), 2);
    assert!(!harness.app.library_select_mode && harness.app.library_selected.is_empty());
    let shown = keys(&mut harness);
    let running: Vec<&str> = shown.iter().filter_map(|(key, _)| key.strip_prefix("lookup-running-")).collect();
    assert_eq!(running, ["0", "2"]);

    let mut harness = self::harness(scene);
    click_key(&mut harness, "library-batch-remove");
    assert_eq!(listed(&mut harness).len(), 2);
    assert!(harness.app.history.iter().all(|entry| ["Amazon Music", "Deezer"].contains(&entry.service.as_str())));
    click_key(&mut harness, "undo");
    assert_eq!(listed(&mut harness), [0, 1, 2, 3]);
}

#[test]
fn tracks_are_selected_one_by_one_or_all_that_show() {
    let mut harness = harness(fixtures::library);
    assert!(!has_key(&mut harness, "select-entry-2"));
    click_key(&mut harness, "library-select-toggle");
    assert!(shows(&harness, "0 Selected"));
    for action in ["edit-selected", "library-batch-remove", "library-clear-selection"] {
        assert!(!has_key(&mut harness, action), "{action} needs a selection");
    }
    click_key(&mut harness, "select-entry-2");
    assert!(shows(&harness, "1 Selected"));
    // Only what the filter shows is added; what it hides stays selected.
    click_key(&mut harness, "library-filters/segment1");
    assert_eq!(listed(&mut harness), [0]);
    click_key(&mut harness, "library-select-visible");
    assert!(shows(&harness, "2 Selected"));
    click_key(&mut harness, "library-clear-selection");
    assert!(shows(&harness, "0 Selected"));
    click_key(&mut harness, "library-select-visible");
    click_key(&mut harness, "library-select-done");
    assert!(harness.app.library_selected.is_empty() && !has_key(&mut harness, "select-entry-0"));
}

#[test]
fn a_batch_lookup_skips_missing_files() {
    let mut harness = harness(fixtures::library_batch);
    click_key(&mut harness, "select-entry-1");
    click_key(&mut harness, "select-entry-2");
    assert!(shows(&harness, "2 Selected"));
    click_key(&mut harness, "library-batch-lookup");
    click_key(&mut harness, "batch-lookup-lrclib");
    let [job] = harness.app.jobs.as_slice() else { panic!("only the file that exists is looked up") };
    assert_eq!(job.lookup_file.as_deref(), Some(Path::new(&harness.app.history[0].files[0])));
}

#[test]
fn the_selection_bar_fits_the_smallest_window() {
    /// The player's queue takes a part of the page.
    fn beside_the_queue(s: &mut App) {
        fixtures::library_batch(s);
        let file = s.history[0].files[0].clone();
        s.play_file(&file);
        s.player_queue = true;
    }
    for scene in [fixtures::library_batch as fn(&mut App), beside_the_queue] {
        let mut harness = harness_at(scene, MIN_WINDOW);
        let mut edge = MIN_WINDOW.0 - ISLAND_GAP;
        if harness.app.player_queue {
            let close = key_rect(&mut harness, "queue-close");
            assert!(close.x + close.w <= edge, "the page pushes the queue out of the window: {close:?}");
            edge = harness.get(Role::Label, "Queue").rect().x;
        }
        let bar = ["library-select-visible", "edit-selected", "library-batch-lookup", "library-batch-remove", "library-clear-selection", "library-select-done"]
            .map(|key| key_rect(&mut harness, key));
        let count = harness.get(Role::Label, "2 Selected").rect();
        assert!(count.x + count.w <= bar[0].x, "{count:?} {bar:?}");
        assert!(bar.windows(2).all(|pair| pair[0].x + pair[0].w <= pair[1].x || pair[0].y + pair[0].h <= pair[1].y), "{bar:?}");
        assert!(bar.iter().all(|rect| rect.x + rect.w <= edge), "{bar:?}");
    }
}

#[test]
fn the_library_filters_by_service_sorts_and_shows_files_beside_a_track() {
    fn scene(s: &mut App) {
        fixtures::library(s);
        for (index, title, artist) in [(0, "Zebra", "Beta"), (1, "Alpha", "Aaron")] {
            s.history[index].title = title.into();
            s.history[index].artist = artist.into();
            s.history[index].files = vec![format!("C:/Music/{title}.flac")];
        }
        let beside = [("LRC", "C:/Music/Zebra.lrc"), ("Meta", "C:/Music/Zebra.json")];
        let sidecars = beside.map(|(label, path)| (label.to_owned(), path.to_owned())).into();
        s.library_files.insert("C:/Music/Zebra.flac".into(), SidecarInfo { exists: true, sidecars, ..Default::default() });
        s.library_files.insert("C:/Music/Alpha.flac".into(), SidecarInfo::default());
    }
    let mut harness = harness(scene);
    assert!(has_key(&mut harness, "sidecar-0-meta"));
    let row = key_rect(&mut harness, "remove-entry-1");
    let missing = harness.get(Role::Label, "Missing").rect();
    assert!(missing.y >= row.y - 8.0 && missing.y < row.y + row.h, "the missing file is marked on its row");
    // The files do not exist, so opening one ends in a notice that names it.
    let _home = connect(&mut harness);
    click_key(&mut harness, "sidecar-0-meta");
    assert_eq!(notice(&mut harness), "File or folder not found: C:/Music/Zebra.json");
    choose(&mut harness, 0, "sidecar-0-lrc");
    assert_eq!(notice(&mut harness), "File or folder not found: C:/Music/Zebra.lrc");
    choose(&mut harness, 0, "reveal-entry-0");
    assert_eq!(notice(&mut harness), "File not found: C:/Music/Zebra.flac");
    harness.app.link = None;

    click_key(&mut harness, "library-filters/segment1");
    assert_eq!(harness.app.library_service.as_deref(), Some("Tidal"));
    assert_eq!(listed(&mut harness), [0]);
    click_key(&mut harness, "library-filters/segment0");
    assert_eq!(listed(&mut harness).len(), 4);

    click_key(&mut harness, "library-sort/segment1");
    assert_eq!(harness.app.library_sort, LibrarySort::Title);
    assert_eq!(listed(&mut harness), [1, 2, 3, 0], "Alpha, Golden twice, Zebra");
    click_key(&mut harness, "library-sort/segment2");
    assert_eq!(harness.app.library_sort, LibrarySort::Artist);
    assert_eq!(listed(&mut harness)[..2], [1, 0], "Aaron, then Beta");
    click_key(&mut harness, "library-sort/segment0");
    assert_eq!(listed(&mut harness), [0, 1, 2, 3]);
}

/// Draws texts at the size of a row's time, as wide as they need.
struct Times(Vec<String>);

impl cpui::App for Times {
    fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
        ui.scroll().fill().children(|ui| {
            ui.column().items_start().children(|ui| {
                for time in &self.0 {
                    ui.text(time).text_size(11);
                }
            });
        });
    }
}

#[test]
fn the_time_a_track_was_added_is_not_cut_off() {
    crate::HEADLESS.store(true, std::sync::atomic::Ordering::Relaxed);
    // In the font the app ships with.
    let setup = Setup::new().size(1180, 900).fonts(crate::fonts());
    let now = crate::jobs::now();
    let days: Vec<u64> = (31..330).collect();
    let time = |days: u64| crate::ui::library::ago(now - days * 86_400, now);
    let mut times: Vec<String> = days.iter().map(|days| time(*days)).collect();
    times.dedup();
    let drawn = Harness::with(setup.clone(), Times(times));
    let needed = |text: &str| drawn.get(Role::Label, text).rect().w;
    // The widest days of the past year.
    let mut widest = days;
    widest.sort_by(|a, b| needed(&time(*b)).total_cmp(&needed(&time(*a))));

    let mut app = App::default();
    fixtures::library(&mut app);
    for (entry, days) in app.history.iter_mut().zip(widest) {
        entry.date = now - days * 86_400;
    }
    let harness = Harness::with(setup, app);
    for entry in &harness.app.history {
        let text = crate::ui::library::ago(entry.date, now);
        let labels = harness.all(Role::Label);
        let shown = labels.iter().find(|label| label.name() == Some(text.as_str())).unwrap().rect().w;
        assert!(shown + 0.1 >= needed(&text), "{text} needs {} px and has {shown}", needed(&text));
    }
}

#[test]
fn the_keyboard_reaches_the_library_controls_and_a_rows_actions() {
    /// Presses Tab until the widget keyed `key` has the focus.
    fn tab_to(harness: &mut Harness<App>, key: &str) {
        let (x, y) = key_center(harness, key);
        let reached = (0..80).any(|_| {
            harness.key(Key::Tab);
            harness.focused().is_some_and(|widget| {
                let at = widget.center();
                (at.0 - x).abs() < 1.0 && (at.1 - y).abs() < 1.0
            })
        });
        assert!(reached, "Tab never reaches {key}");
    }
    let mut harness = harness(fixtures::library_lookups);
    for key in ["remove-entry-0", "library-view", "library-select-toggle"] {
        tab_to(&mut harness, key);
    }
    tab_to(&mut harness, "play-entry-0");
    harness.key(Key::Enter);
    harness.frame();
    assert!(harness.app.player.as_ref().is_some_and(|player| player.playing), "Enter plays the track");
    tab_to(&mut harness, "entry-more-0");
    harness.key(Key::Enter);
    harness.frame();
    assert_eq!(harness.app.library_menu, Some(0), "Enter opens the row's menu");
}
