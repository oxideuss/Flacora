//! The Catalog page, and the shared components every page is built from.

use super::support::*;
use crate::app::{App, Link, Msg, Page};
use crate::catalog::MISSING_CATALOG_EXTENSION;
use crate::compat::TextEdit;
use crate::fixtures;
use crate::preset::ThemePreset;
use crate::runner::JobEvent;
use crate::store::Theme;
use crate::ui::theme::{ISLAND_GAP, Palette, SIDEBAR, STATUS_BAR, TOP_BAR};
use crate::ui::{icons, kit};
use cpui::accesskit::Toggled;
use cpui::{Color, Key, Rect, Shortcut};
use cpui_test::{Harness, Role, Setup};
use serde_json::json;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const GOLDEN: &str = "https://www.deezer.com/track/3412534581";

/// The part of a window of `size` that the page has.
fn page_area(size: (f32, f32)) -> Rect {
    let left = SIDEBAR + 2.0 * ISLAND_GAP;
    Rect::new(left, TOP_BAR, size.0 - left - ISLAND_GAP, size.1 - TOP_BAR - STATUS_BAR)
}

fn within(inner: Rect, outer: Rect) -> bool {
    inner.x >= outer.x - 0.5 && inner.y >= outer.y - 0.5 && inner.right() <= outer.right() + 0.5 && inner.bottom() <= outer.bottom() + 0.5
}

/// Puts the app's data folder and its extensions in `folder`. Their program only waits, so a
/// request stays open until [`answer`] speaks for it or it is cancelled.
fn move_to_folder(app: &mut App, folder: &Path) {
    let (name, script) = if cfg!(windows) { ("wait.cmd", "@ping -n 60 127.0.0.1 >nul") } else { ("wait.sh", "#!/bin/sh\nexec sleep 60\n") };
    app.paths.root = folder.to_path_buf();
    for extension in &mut app.installed {
        extension.dir = folder.join(&extension.manifest.id);
        extension.manifest.executable.insert(crate::extensions::platform().into(), name.into());
        std::fs::create_dir_all(&extension.dir).unwrap();
        let program = extension.executable().unwrap();
        std::fs::write(&program, script).unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    }
}

/// Runs `action` with background work on, so a catalog request starts as in the app.
fn connected(harness: &mut Harness<App>, action: impl FnOnce(&mut Harness<App>)) {
    harness.app.link = Some(Link::new(Arc::new(|| {})));
    action(harness);
    harness.app.link = None;
}

/// Finishes catalog request `id` with `page`, as its extension prints it.
fn answer(harness: &mut Harness<App>, id: u64, page: serde_json::Value) {
    let line = format!("{}{}", crate::protocol::PREFIX, json!({ "event": "catalog", "page": page }));
    harness.app.apply(Msg::Catalog(id, JobEvent::Line(line)));
    harness.app.apply(Msg::Catalog(id, JobEvent::Exit(Ok(0))));
    harness.frame();
}

/// The platforms drawn as chosen: filled, where the others show the panel behind them.
fn platforms_drawn_chosen(harness: &mut Harness<App>) -> Vec<String> {
    harness.move_to((5.0, 5.0));
    harness.advance(Duration::from_millis(500));
    let chips: Vec<_> = keys(harness).into_iter().filter(|(key, _)| key.starts_with("catalog-provider-")).collect();
    let middle = chips[0].1.y + chips[0].1.h / 2.0;
    let panel = pixel(harness, (chips[0].1.x - 5.0, middle));
    chips.into_iter().filter(|(_, rect)| pixel(harness, (rect.x + 5.0, middle)) != panel).map(|(key, _)| key).collect()
}

#[test]
fn a_catalog_lookup_from_the_library_gets_the_tracks_link() {
    let mut harness = harness(fixtures::library_lookups);
    harness.app.page = Page::Library;
    click_key(&mut harness, "entry-more-0");
    click_key(&mut harness, "lookup-0");
    assert!(harness.app.jobs.is_empty(), "opening the picker starts nothing");
    click_key(&mut harness, "lookup-0-tidal-web");
    let [job] = harness.app.jobs.as_slice() else { panic!("expected one lookup") };
    assert_eq!(job.extension.manifest.id, "tidal-web");
    assert_eq!(job.url, "https://tidal.com/track/441821360");
    assert_eq!(job.url, harness.app.history[0].url);
    // The scene's Windows path is a relative one elsewhere.
    assert_eq!(job.lookup_file, harness.app.history[0].flac_file().and_then(|file| std::path::absolute(file).ok()));
    assert_eq!(job.status, crate::jobs::Status::Queued);
    assert!(harness.app.lookup_picker.is_none());
    key_center(&mut harness, "lookup-running-0");
}

#[test]
fn clearing_the_catalog_search_empties_the_field_and_keeps_the_results() {
    let size = (800.0, 600.0);
    let mut harness = harness_at(fixtures::catalog_results, size);
    let (field, clear, go) = (key_rect(&mut harness, "catalog-input"), key_rect(&mut harness, "catalog-clear-input"), key_rect(&mut harness, "catalog-submit"));
    assert!(within(clear, page_area(size)) && clear.x >= field.right() && go.x - clear.right() >= 6.0, "{field:?} {clear:?} {go:?}");

    click_key(&mut harness, "catalog-clear-input");
    assert_eq!(harness.app.catalog.input.text, "");
    assert!(!has_key(&mut harness, "catalog-clear-input"), "nothing is left to clear");
    assert!(!has_key(&mut harness, "catalog-submit"), "nor to search for");
    assert!(has_key(&mut harness, "catalog-item-0") && shows(&harness, "Results for Golden"), "the results stay");
}

#[test]
fn clearing_the_catalog_search_or_ctrl_f_leaves_the_field_ready_to_type_in() {
    let mut harness = harness(fixtures::catalog_results);
    click_key(&mut harness, "catalog-clear-input");
    assert!(harness.app.catalog.input.focused, "clearing keeps the focus in the field");
    harness.type_text("Soda Pop");
    assert_eq!(harness.app.catalog.input.text, "Soda Pop");

    let mut harness = self::harness(fixtures::catalog_idle);
    harness.shortcut(Shortcut::command('f'));
    harness.advance(Duration::from_millis(500));
    assert!(harness.app.catalog.input.focused, "Ctrl+F goes to the field");
    harness.type_text("Golden");
    assert_eq!(harness.app.catalog.input.text, "Golden");
}

#[test]
fn a_results_cover_and_selection_fit_the_header_in_every_window_size() {
    let smallest = (800.0, 600.0);
    let mut harness = harness_at(
        |s| {
            fixtures::catalog_results(s);
            s.catalog.result.as_mut().unwrap().artwork = Some("https://example.com/catalog-cover.png".into());
        },
        smallest,
    );
    for size in [smallest, (1280.0, 720.0), (2560.0, 1440.0), smallest] {
        harness.resize(size.0, size.1);
        harness.advance(Duration::from_millis(600));
        let (cover, select) = (key_rect(&mut harness, "catalog-cover"), key_rect(&mut harness, "catalog-select-all"));
        let title = harness.get(Role::Label, "Results for Golden").rect();
        assert_eq!((cover.w, cover.h), (56.0, 56.0), "at {size:?}");
        assert!(within(cover, page_area(size)) && within(select, page_area(size)), "at {size:?}: {cover:?} {select:?}");
        assert!(title.w > 0.0 && title.x > cover.right() && select.x > title.right(), "at {size:?}: {cover:?} {title:?} {select:?}");
        assert!((select.y + select.h / 2.0 - cover.y - cover.h / 2.0).abs() < 1.0, "selection stays beside the cover at {size:?}");
    }
    click_key(&mut harness, "catalog-select-all");
    assert_eq!(harness.app.catalog.selected.iter().collect::<Vec<_>>(), [GOLDEN]);
    let (cover, select, send) =
        (key_rect(&mut harness, "catalog-cover"), key_rect(&mut harness, "catalog-select-all"), key_rect(&mut harness, "catalog-use"));
    assert!(within(send, page_area(smallest)) && select.x > cover.right() && send.x > select.right(), "{cover:?} {select:?} {send:?}");
    click_key(&mut harness, "catalog-use");
    assert_eq!(harness.app.page, Page::Downloads);
    assert_eq!(harness.app.url.text, GOLDEN);
}

#[test]
fn a_home_feed_scrolls_sideways_and_sends_selected_tracks_to_downloads() {
    let mut harness = harness(fixtures::catalog_feed);
    let page = page_area((1180.0, 760.0));
    let card = "catalog-feed-item-0-0";
    let first = key_rect(&mut harness, card);
    assert!(shows(&harness, "Top Tracks") && shows(&harness, "Top Albums"));
    assert!(!has_key(&mut harness, "catalog-item-0"), "a feed has no result rows");
    assert!(key_rect(&mut harness, "catalog-feed-item-1-0").y > first.bottom(), "each shelf sits under the last");
    assert!(key_rect(&mut harness, "catalog-feed-item-0-8").x > page.right(), "the shelf goes on past the window");

    let edge = (first.x + first.w / 2.0, first.y);
    let unselected = pixel(&harness, edge);
    click_key(&mut harness, card);
    assert!(harness.app.catalog.selected.contains(GOLDEN));
    assert_ne!(pixel(&harness, edge), unselected, "a selected card has another edge");
    assert!(harness.find(Role::Button, "To Downloads (1)").is_some());
    click_key(&mut harness, "catalog-shelf-0-next");
    assert!(key_rect(&mut harness, card).x < first.x - 100.0);
    let other = key_rect(&mut harness, "catalog-feed-item-1-0");
    assert_eq!(other.x, first.x, "the other shelves stay");
    click_key(&mut harness, "catalog-shelf-0-prev");
    assert!((key_rect(&mut harness, card).x - first.x).abs() < 1.0);
    // A touchpad scrolls it as well.
    harness.scroll_at((first.x + 20.0, first.y + 20.0), 200.0, 0.0);
    harness.advance(Duration::from_millis(500));
    let scrolled = key_rect(&mut harness, card);
    assert!(scrolled.x < first.x - 100.0 && scrolled.y == first.y, "{first:?} -> {scrolled:?}");

    click_key(&mut harness, "catalog-use");
    assert_eq!(harness.app.page, Page::Downloads);
    assert_eq!(harness.app.url.text, GOLDEN);
    assert!(harness.app.jobs.is_empty());
}

#[test]
fn catalog_only_extensions_are_platforms_but_not_library_lookups() {
    let mut harness = harness(fixtures::catalog_with_resolver_sources);
    for id in ["ytmusic-web", "apple-web"] {
        let key = format!("catalog-provider-{id}");
        click_key(&mut harness, &key);
        assert_eq!(harness.app.catalog.provider.as_deref(), Some(id));
        assert_eq!(platforms_drawn_chosen(&mut harness), [key]);
    }

    harness.click(Role::Link, "Library");
    click_key(&mut harness, "entry-more-0");
    click_key(&mut harness, "lookup-0");
    assert!(has_key(&mut harness, "lookup-0-deezer-web"));
    assert!(!has_key(&mut harness, "lookup-0-apple-web"));
    assert!(!has_key(&mut harness, "lookup-0-ytmusic-web"));
    assert!(harness.find(Role::Button, "Apple Music").is_none() && harness.find(Role::Button, "YouTube Music").is_none());
}

#[test]
fn the_catalog_opens_the_spotify_feed_and_loads_the_feed_of_another_platform() {
    let folder = tempfile::tempdir().unwrap();
    let mut harness = harness(fixtures::catalog_idle);
    move_to_folder(&mut harness.app, folder.path());
    harness.click(Role::Link, "Downloads");
    connected(&mut harness, |harness| {
        harness.click(Role::Link, "Catalog");
    });
    assert_eq!(harness.app.catalog.active_extension(), Some("spotify-web"));
    assert_eq!(harness.app.catalog.loading(), Some(crate::catalog::Loading::Home));
    harness.frame();
    assert!(shows(&harness, "Loading Catalog…"));
    assert_eq!(platforms_drawn_chosen(&mut harness), ["catalog-provider-spotify-web"]);
    let search = key_rect(&mut harness, "catalog-input");
    assert!(key_rect(&mut harness, "catalog-provider-spotify-web").y > search.bottom(), "the platforms sit under the search");

    let tidal = key_center(&mut harness, "catalog-provider-tidal-web");
    connected(&mut harness, |harness| {
        harness.click_at(tidal);
    });
    assert_eq!(harness.app.catalog.provider.as_deref(), Some("tidal-web"));
    assert_eq!(harness.app.catalog.active_extension(), Some("tidal-web"));
    assert_eq!(platforms_drawn_chosen(&mut harness), ["catalog-provider-tidal-web"]);

    click_key(&mut harness, "catalog-cancel");
    assert!(!harness.app.catalog.busy() && !shows(&harness, "Loading Catalog…"));
}

#[test]
fn one_catalog_platform_is_chosen_at_a_time() {
    let mut harness = harness(fixtures::catalog_results);
    assert_eq!(platforms_drawn_chosen(&mut harness), ["catalog-provider-deezer-web"]);
    for id in ["spotify-web", "tidal-web"] {
        let key = format!("catalog-provider-{id}");
        click_key(&mut harness, &key);
        assert_eq!(harness.app.catalog.provider.as_deref(), Some(id));
        assert_eq!(platforms_drawn_chosen(&mut harness), [key]);
    }
}

#[test]
fn another_platform_searches_the_same_words() {
    use crate::catalog::Loading;
    let folder = tempfile::tempdir().unwrap();
    let mut harness = harness(fixtures::catalog_results);
    move_to_folder(&mut harness.app, folder.path());
    let pick = |harness: &mut Harness<App>, id: &str, words: &str| {
        harness.app.catalog.input = TextEdit::new(words);
        let at = key_center(harness, &format!("catalog-provider-{id}"));
        connected(harness, |harness| {
            harness.click_at(at);
        });
        assert_eq!(harness.app.catalog.active_extension(), Some(id));
        assert_eq!(harness.app.catalog.input.text, words, "the field keeps its text");
        harness.app.catalog.loading()
    };
    assert_eq!(pick(&mut harness, "spotify-web", "Golden"), Some(Loading::Search));
    assert_eq!(harness.app.settings.saved.searches.first().map(String::as_str), Some("Golden"));
    assert_eq!(pick(&mut harness, "tidal-web", "  "), Some(Loading::Home));
    assert_eq!(pick(&mut harness, "spotify-web", "Golden"), Some(Loading::Search), "also from a home feed");
    assert_eq!(pick(&mut harness, "tidal-web", GOLDEN), Some(Loading::Home), "a link belongs to its own platform");
}

#[test]
fn arrow_keys_move_between_catalog_platforms() {
    let mut harness = harness(fixtures::catalog_results);
    click_key(&mut harness, "catalog-provider-spotify-web");
    harness.key(Key::Right);
    assert_eq!(harness.app.catalog.provider.as_deref(), Some("tidal-web"));
    harness.key(Key::Left);
    assert_eq!(harness.app.catalog.provider.as_deref(), Some("spotify-web"));
    assert_eq!(platforms_drawn_chosen(&mut harness), ["catalog-provider-spotify-web"]);
}

#[test]
fn a_link_no_installed_extension_supports_asks_for_one() {
    let mut harness = harness(|s| {
        fixtures::catalog_overflow(s);
        s.installed.retain(|extension| extension.manifest.id != "spotify-web");
    });
    assert!(has_key(&mut harness, "catalog-item-0"));
    click_key(&mut harness, "catalog-clear-input");
    click_key(&mut harness, "catalog-input");
    harness.type_text("https://open.spotify.com/artist/06HL4z0CvFAxyc27GXpf02");
    click_key(&mut harness, "catalog-submit");
    assert!(shows(&harness, "Catalog Extension Required") && shows(&harness, MISSING_CATALOG_EXTENSION));
    assert!(harness.app.catalog.result.is_none(), "results of the last search do not stay under the error");
    assert!(!has_key(&mut harness, "catalog-item-0"));
    click_key(&mut harness, "catalog-open-extensions");
    assert_eq!(harness.app.page, Page::Extensions);
}

#[test]
fn download_later_keeps_its_order_and_goes_to_downloads() {
    let mut harness = harness_at(fixtures::catalog_collection, (1200.0, 820.0));
    // The scene saved the second track.
    click_key(&mut harness, "later-3");
    assert_eq!(harness.app.settings.saved.later.len(), 2);
    click_key(&mut harness, "catalog-saved");
    assert!(shows(&harness, "How It's Done · HUNTR/X") && shows(&harness, "Soda Pop · HUNTR/X"));
    assert!(key_rect(&mut harness, "saved-open-0").y < key_rect(&mut harness, "saved-open-1").y);

    click_key(&mut harness, "later-all");
    assert_eq!(harness.app.page, Page::Downloads);
    assert_eq!(harness.app.url.text, "https://www.deezer.com/track/100 https://www.deezer.com/track/102");
    harness.app.url.clear();
    click_key(&mut harness, "go-back");
    click_key(&mut harness, "saved-open-1");
    assert_eq!(harness.app.page, Page::Downloads);
    assert_eq!(harness.app.url.text, "https://www.deezer.com/track/102", "one track goes alone");
    click_key(&mut harness, "go-back");
    click_key(&mut harness, "later-all");
    assert_eq!(harness.app.url.text, "https://www.deezer.com/track/102 https://www.deezer.com/track/100", "no link is added twice");
    harness.app.url.clear();

    click_key(&mut harness, "go-back");
    click_key(&mut harness, "saved-remove-0");
    let [left] = harness.app.settings.saved.later.as_slice() else { panic!("one track is left") };
    assert_eq!(left.title, "Soda Pop · HUNTR/X");
    assert!(!shows(&harness, "How It's Done"));
    click_key(&mut harness, "later-all");
    assert_eq!(harness.app.page, Page::Downloads);
    assert_eq!(harness.app.url.text, "https://www.deezer.com/track/102");
}

#[test]
fn a_saved_collection_finds_its_new_tracks_and_those_missing_from_the_library() {
    let folder = tempfile::tempdir().unwrap();
    let mut harness = harness_at(fixtures::catalog_collection, (1200.0, 820.0));
    move_to_folder(&mut harness.app, folder.path());
    // Nothing may be fetched while background work is on.
    harness.app.catalog.result.as_mut().unwrap().items.iter_mut().for_each(|item| item.artwork = None);
    assert!(shows(&harness, "2/4 in Library"));
    click_key(&mut harness, "catalog-save-list");
    assert_eq!(harness.app.settings.saved.collections[0].tracks.len(), 4);

    // The playlist had one track less when it was saved.
    harness.app.settings.saved.collections[0].tracks.pop();
    assert!(harness.find(Role::Button, "Check for Updates").is_some());
    let check = key_center(&mut harness, "catalog-save-list");
    connected(&mut harness, |harness| {
        harness.click_at(check);
    });
    assert!(harness.app.catalog.busy());
    let items: Vec<_> = [GOLDEN, "https://www.deezer.com/track/100", "https://www.deezer.com/track/101", "https://www.deezer.com/track/102"]
        .iter()
        .enumerate()
        .map(|(number, url)| json!({ "kind": "track", "title": format!("Track {number}"), "url": url }))
        .collect();
    answer(&mut harness, 1, json!({ "title": "Road Trip", "items": items }));
    harness.advance(Duration::from_millis(500));
    assert_eq!(harness.app.catalog.selected.iter().collect::<Vec<_>>(), ["https://www.deezer.com/track/102"], "the new track is selected");
    assert!(shows(&harness, "1 new track since the last sync"));
    assert_eq!(harness.app.settings.saved.collections[0].tracks.len(), 4);

    click_key(&mut harness, "catalog-missing");
    assert_eq!(harness.app.page, Page::Downloads);
    assert_eq!(harness.app.url.text, "https://www.deezer.com/track/100 https://www.deezer.com/track/102");

    harness.app.url.clear();
    harness.click(Role::Link, "Catalog");
    click_key(&mut harness, "catalog-quick-1");
    assert_eq!(harness.app.jobs.len(), 1);
    click_key(&mut harness, "catalog-missing");
    assert_eq!(harness.app.url.text, "https://www.deezer.com/track/102", "a track in the queue is not missing");
}

#[test]
fn a_recent_search_runs_again_without_being_listed_twice() {
    let folder = tempfile::tempdir().unwrap();
    let mut harness = harness(fixtures::catalog_saved);
    move_to_folder(&mut harness.app, folder.path());
    click_key(&mut harness, "saved-tabs/segment2");
    let recent = key_center(&mut harness, "recent-0");
    connected(&mut harness, |harness| {
        harness.click_at(recent);
    });
    assert_eq!(harness.app.catalog.input.text, "Golden");
    assert_eq!(harness.app.catalog.loading(), Some(crate::catalog::Loading::Search));
    assert!(!harness.app.catalog.shelf.open, "its results show");
    assert_eq!(harness.app.settings.saved.searches, ["Golden"]);

    click_key(&mut harness, "catalog-saved");
    click_key(&mut harness, "clear-searches");
    assert!(harness.app.settings.saved.searches.is_empty() && shows(&harness, "No Recent Searches"));
}

#[test]
fn load_more_adds_the_next_page_and_keeps_the_selection() {
    let folder = tempfile::tempdir().unwrap();
    let mut harness = harness(fixtures::catalog_collection);
    move_to_folder(&mut harness.app, folder.path());
    let page = harness.app.catalog.result.as_mut().unwrap();
    page.items.iter_mut().for_each(|item| item.artwork = None);
    page.next = Some("50".into());
    click_key(&mut harness, "catalog-item-1");
    let more = key_center(&mut harness, "catalog-more");
    connected(&mut harness, |harness| {
        harness.click_at(more);
    });
    assert!(harness.app.catalog.busy() && harness.app.catalog.loading().is_none());
    assert!(has_key(&mut harness, "catalog-item-3") && !has_key(&mut harness, "catalog-more"), "the tracks stay while more load");
    let items: Vec<_> = [102, 103].map(|id| json!({ "kind": "track", "title": format!("Track {id}"), "url": format!("https://www.deezer.com/track/{id}") })).into();
    answer(&mut harness, 1, json!({ "title": "Road Trip", "items": items }));
    let urls: Vec<_> = harness.app.catalog.result.as_ref().unwrap().items.iter().map(|item| item.url.as_str()).collect();
    assert_eq!(urls[1..], [100, 101, 102, 103].map(|id| format!("https://www.deezer.com/track/{id}")), "the track both pages have is listed once");
    assert_eq!(harness.app.catalog.selected.iter().collect::<Vec<_>>(), ["https://www.deezer.com/track/100"]);
    assert!(has_key(&mut harness, "catalog-item-4") && !has_key(&mut harness, "catalog-more"), "nothing is left to load");
}

#[test]
fn a_long_result_scrolls_by_its_bar_to_the_centred_load_more_button() {
    for size in [(1280.0, 720.0), (800.0, 600.0)] {
        let mut harness = harness_at(fixtures::catalog_overflow, size);
        let page = page_area(size);
        assert!(key_rect(&mut harness, "catalog-more").y > page.bottom(), "the results overflow at {size:?}");
        let content_end = keys(&mut harness).iter().filter(|(key, _)| key.starts_with("catalog-item-") || key == "catalog-saved").map(|(_, rect)| rect.right()).fold(0.0, f32::max);

        // The bar shows under the pointer, at the page's edge and clear of its content.
        let bar = (page.right() - 5.0, page.y + 40.0);
        assert!(content_end < page.right() - 12.0, "content ends at {content_end} at {size:?}");
        let empty = pixel(&harness, bar);
        harness.move_to(bar);
        harness.advance(Duration::from_millis(500));
        assert_ne!(pixel(&harness, bar), empty, "no bar at {size:?}");
        harness.drag_at(bar, (bar.0, size.1 - 5.0));
        harness.advance(Duration::from_millis(500));

        let more = key_rect(&mut harness, "catalog-more");
        assert!(within(more, page), "at {size:?}: {more:?}");
        assert!(more.w < page.w / 4.0 && (more.x + more.w / 2.0 - page.x - page.w / 2.0).abs() < 1.0, "at {size:?}: {more:?}");
        // The wheel finds nothing below.
        harness.scroll_at((page.x + page.w / 2.0, page.y + page.h / 2.0), 0.0, 400.0);
        harness.advance(Duration::from_millis(500));
        assert_eq!(key_rect(&mut harness, "catalog-more").y, more.y);
    }

    let size = (1280.0, 720.0);
    let mut harness = harness_at(fixtures::catalog_overflow, size);
    harness.scroll_at((700.0, 400.0), 0.0, 5_000.0);
    harness.advance(Duration::from_millis(500));
    assert!(within(key_rect(&mut harness, "catalog-item-11"), page_area(size)));
    click_key(&mut harness, "catalog-item-11");
    assert!(harness.app.catalog.selected.contains("https://www.deezer.com/track/12"));
    assert!(within(key_rect(&mut harness, "catalog-more"), page_area(size)), "selecting a track keeps the place");
}

#[test]
fn back_from_a_search_restores_the_home_feed_and_its_selection() {
    const TRACK: &str = "https://open.spotify.com/track/1CPZ5BxNNd0n0nF4Orb9JS";
    let folder = tempfile::tempdir().unwrap();
    let mut harness = harness(fixtures::catalog_idle);
    move_to_folder(&mut harness.app, folder.path());
    let items = json!([{ "kind": "track", "title": "Golden", "url": TRACK }]);
    harness.click(Role::Link, "Downloads");
    connected(&mut harness, |harness| {
        harness.click(Role::Link, "Catalog");
    });
    answer(&mut harness, 1, json!({ "title": "Spotify Home", "items": items, "sections": [{ "title": "Featured Tracks", "urls": [TRACK] }] }));
    assert!(shows(&harness, "Featured Tracks"));
    click_key(&mut harness, "catalog-feed-item-0-0");
    assert_eq!(harness.app.catalog.selected.iter().collect::<Vec<_>>(), [TRACK]);

    click_key(&mut harness, "catalog-input");
    harness.type_text("Golden");
    connected(&mut harness, |harness| {
        harness.key(Key::Enter);
    });
    assert_eq!(harness.app.catalog.loading(), Some(crate::catalog::Loading::Search));
    answer(&mut harness, 2, json!({ "title": "Search Results", "items": items }));
    assert!(has_key(&mut harness, "catalog-item-0") && !has_key(&mut harness, "catalog-feed-item-0-0"));
    assert!(harness.app.catalog.selected.is_empty());

    click_key(&mut harness, "go-back");
    assert!(has_key(&mut harness, "catalog-feed-item-0-0") && !has_key(&mut harness, "catalog-item-0"));
    assert!(shows(&harness, "Spotify Home"));
    assert_eq!(harness.app.catalog.selected.iter().collect::<Vec<_>>(), [TRACK]);
    assert!(harness.find(Role::Button, "To Downloads (1)").is_some());
    assert_eq!(harness.app.catalog.input.text, "");
    assert!(!harness.app.catalog.busy(), "the feed is not loaded again");
}

#[test]
fn an_album_link_opens_in_the_catalog_and_chosen_tracks_wait_in_downloads() {
    let mut harness = harness(fixtures::catalog_link);
    click_key(&mut harness, "download");
    assert_eq!(harness.app.page, Page::Catalog);
    assert_eq!(harness.app.catalog.input.text, "https://www.deezer.com/us/album/771853201");
    assert!(harness.app.jobs.is_empty(), "a collection is not downloaded as a whole");
    assert!(harness.app.url.text.is_empty());

    let mut harness = self::harness(fixtures::catalog_results);
    let (cover, select) = (key_rect(&mut harness, "catalog-artwork-0"), key_rect(&mut harness, "catalog-item-0"));
    assert!((cover.y + cover.h / 2.0 - select.y - select.h / 2.0).abs() < 1.0 && select.right() < cover.x);
    // The album and the artist are cards that open.
    assert!(shows(&harness, "KPop Demon Hunters Cast"));
    assert!(has_key(&mut harness, "catalog-item-1") && has_key(&mut harness, "catalog-item-2"));
    assert!(harness.find(Role::Label, "Golden").is_some(), "a row has its track's title");
    click_key(&mut harness, "catalog-item-0");
    assert_eq!(harness.get(Role::CheckBox, "Select Golden").node.toggled(), Some(Toggled::True));
    click_key(&mut harness, "catalog-use");
    assert_eq!(harness.app.page, Page::Downloads);
    assert_eq!(harness.app.url.text, GOLDEN);
    assert!(harness.app.jobs.is_empty(), "the tracks wait for the user to start them");

    harness.click(Role::Link, "Catalog");
    assert!(harness.app.catalog.result.is_some(), "the results are still there");
    click_key(&mut harness, "catalog-item-0");
    click_key(&mut harness, "catalog-provider-spotify-web");
    assert!(harness.app.catalog.result.is_none() && harness.app.catalog.selected.is_empty(), "another platform starts afresh");
    assert!(!has_key(&mut harness, "catalog-item-0"));
}

#[test]
fn an_album_among_the_results_opens_and_keeps_the_search() {
    let folder = tempfile::tempdir().unwrap();
    let mut harness = harness(fixtures::catalog_results);
    move_to_folder(&mut harness.app, folder.path());
    harness.app.catalog.result.as_mut().unwrap().items.iter_mut().for_each(|item| item.artwork = None);
    let album = key_center(&mut harness, "catalog-item-1");
    connected(&mut harness, |harness| {
        harness.click_at(album);
    });
    assert_eq!(harness.app.catalog.loading(), Some(crate::catalog::Loading::Open));
    assert!(harness.app.catalog.selected.is_empty());
    answer(&mut harness, 1, json!({ "title": "KPop Demon Hunters", "items": [{ "kind": "track", "title": "Takedown", "url": "https://www.deezer.com/track/101" }] }));
    assert_eq!(harness.app.catalog.collection_url(), Some("https://www.deezer.com/album/771853201"));
    assert!(shows(&harness, "Takedown") && shows(&harness, "0/1 in Library"));
    assert_eq!(harness.app.catalog.input.text, "Golden");
}

#[test]
fn the_select_button_follows_how_many_tracks_are_selected() {
    let mut harness = harness(fixtures::catalog_collection);
    let named = |harness: &Harness<App>, name| harness.find(Role::Button, name).is_some();
    assert!(named(&harness, "Select Loaded Tracks") && !has_key(&mut harness, "catalog-use"));
    click_key(&mut harness, "catalog-item-1");
    assert!(named(&harness, "Select Loaded Tracks") && named(&harness, "Clear") && named(&harness, "To Downloads (1)"));
    click_key(&mut harness, "catalog-item-3");
    assert!(named(&harness, "To Downloads (2)"), "a second track joins the first");
    click_key(&mut harness, "catalog-select-all");
    assert_eq!(harness.app.catalog.selected.len(), 4);
    assert!(named(&harness, "Clear Selection") && !named(&harness, "Clear") && named(&harness, "To Downloads (4)"));
    click_key(&mut harness, "catalog-item-1");
    assert_eq!(harness.app.catalog.selected.len(), 3, "a selected track is taken out alone");
    click_key(&mut harness, "catalog-clear-selection");
    assert!(harness.app.catalog.selected.is_empty() && named(&harness, "Select Loaded Tracks"));
    click_key(&mut harness, "catalog-select-all");
    click_key(&mut harness, "catalog-select-all");
    assert!(harness.app.catalog.selected.is_empty());
}

#[test]
fn an_exported_playlist_follows_the_catalog_order_and_leaves_out_missing_files() {
    let folder = tempfile::tempdir().unwrap();
    let mut harness = harness(fixtures::catalog_collection);
    let urls: Vec<_> = harness.app.catalog.result.as_ref().unwrap().items.iter().map(|item| item.url.clone()).collect();
    for (i, entry) in harness.app.history.iter_mut().enumerate() {
        let file = folder.path().join(format!("{i}.flac"));
        if i != 2 {
            std::fs::write(&file, b"fLaC").unwrap();
        }
        entry.files = vec![file.to_string_lossy().into_owned()];
        // The Library lists the tracks the other way round, under another form of their links.
        entry.url = format!("{}?utm_source=link", urls[3 - i]);
        entry.source_url.clear();
    }
    // A newer copy of the first track is gone; the file that is there still counts.
    let mut gone = harness.app.history[3].clone();
    gone.files = vec![folder.path().join("gone.flac").to_string_lossy().into_owned()];
    harness.app.library_files.insert(gone.files[0].clone(), crate::library::SidecarInfo::default());
    harness.app.history.insert(0, gone);
    harness.frame();
    let list = folder.path().join("tracks.m3u8");
    click_key(&mut harness, "catalog-export");
    answer_dialog(&mut harness, std::slice::from_ref(&list));
    let text = std::fs::read_to_string(&list).unwrap();
    assert_eq!(text.lines().filter(|line| !line.starts_with('#')).collect::<Vec<_>>(), ["3.flac", "1.flac", "0.flac"]);
    assert!(shows(&harness, "Exported 3 tracks to tracks.m3u8"));
}

/// An app of its own, built from the shared components.
#[derive(Default)]
struct Demo {
    presses: usize,
    enabled: bool,
    choice: usize,
    picked: usize,
    input: TextEdit,
}

impl cpui::App for Demo {
    fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
        ui.column().w(500).p(20).gap(12).children(|ui| {
            if kit::button(ui, "run", "Run", Some(icons::PLAY), kit::Variant::Primary).clicked() {
                self.presses += 1;
            }
            if kit::button_if(ui, "off", "Off", None, kit::Variant::Outline, false) {
                self.presses += 100;
            }
            kit::keyed(ui, "enabled", |ui| ui.switch(&mut self.enabled, "").aria_label("Enabled").response());
            kit::tabs(ui, "choice", "Choice", &mut self.choice, &[(0, "First"), (1, "Second")]);
            ui.row().gap(6).children(|ui| {
                for (index, label) in ["A", "B", "C"].into_iter().enumerate() {
                    if kit::chip(ui, &format!("pick-{index}"), label, None, self.picked == index) {
                        self.picked = index;
                    }
                }
            });
            ui.row().w_fill().gap(6).children(|ui| {
                kit::text_field(ui, "input", &mut self.input, "Type Here", None);
                if !self.input.text.is_empty() && kit::icon_button(ui, "clear", icons::X, "Clear").clicked() {
                    self.input.clear();
                    kit::request_focus("input");
                }
            });
        });
    }
}

#[test]
fn shared_components_work_in_an_app_of_their_own() {
    let mut harness = Harness::with(Setup::new().size(640, 640), Demo::default());
    let tap = |harness: &mut Harness<Demo>, key: &str| {
        kit::record_keys();
        kit::take_keys();
        harness.frame();
        let keys = kit::take_keys();
        let rect = keys.iter().rev().find(|(k, _)| k == key).unwrap_or_else(|| panic!("no widget keyed {key}")).1;
        harness.click_at((rect.x + rect.w / 2.0, rect.y + rect.h / 2.0));
        harness.advance(Duration::from_millis(500));
    };
    tap(&mut harness, "run");
    assert_eq!(harness.app.presses, 1);
    harness.click(Role::Button, "Off");
    assert_eq!(harness.app.presses, 1, "a disabled button ignores presses");
    tap(&mut harness, "enabled");
    assert!(harness.app.enabled);
    tap(&mut harness, "enabled");
    assert!(!harness.app.enabled);
    tap(&mut harness, "choice/segment1");
    assert_eq!(harness.app.choice, 1);
    tap(&mut harness, "pick-2");
    assert_eq!(harness.app.picked, 2);

    tap(&mut harness, "input");
    harness.ctx.input.text.push_str("pasted text");
    harness.shortcut(Shortcut::command('v'));
    assert_eq!(harness.app.input.text, "pasted text");
    tap(&mut harness, "clear");
    assert!(harness.app.input.text.is_empty() && harness.app.input.focused);
    harness.type_text("typed");
    assert_eq!(harness.app.input.text, "typed");
}

#[test]
fn every_colour_scheme_draws_opaque_and_readable_in_light_and_dark() {
    // Relative luminance and contrast as WCAG defines them.
    let luminance = |color: Color| {
        let linear = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    };
    let contrast = |a: Color, b: Color| {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    };
    let mut harness = harness(fixtures::catalog_results);
    for preset in ThemePreset::ALL {
        for dark in [false, true] {
            let palette = Palette::new(preset, dark);
            assert_eq!(palette.dark, dark || preset.always_dark(), "{preset:?}");
            for color in [palette.frame, palette.card, palette.popup] {
                assert!(color.a > 0.99, "{preset:?} is opaque");
                assert!(contrast(palette.text, color) >= 4.5, "{preset:?} text is readable, dark: {dark}");
            }
            // The window takes it on.
            harness.app.settings.theme_preset = preset;
            harness.app.settings.theme = if dark { Theme::Dark } else { Theme::Light };
            harness.settle();
            let shown = |at| pixel(&harness, at) as f32 / 255.0;
            assert!((shown((2.0, 300.0)) - palette.frame.g).abs() < 0.01, "{preset:?} frame, dark: {dark}");
            assert!((shown((SIDEBAR / 2.0, 400.0)) - palette.card.g).abs() < 0.01, "{preset:?} card, dark: {dark}");
        }
    }
}

#[test]
fn the_seek_bar_holds_still_as_the_time_grows() {
    for scene in [fixtures::mini_player as fn(&mut App), fixtures::full_player] {
        let mut harness = harness(scene);
        harness.app.player.as_mut().unwrap().duration = 3700.0;
        let mut ends = Vec::new();
        for position in [1.0, 71.0, 1111.0, 3699.0] {
            harness.app.player.as_mut().unwrap().position = position;
            harness.advance(Duration::from_millis(500));
            assert!(shows(&harness, &kit::clock(position)));
            let bar = harness.get(Role::Slider, "Seek").rect();
            ends.push((bar.x, bar.right()));
        }
        assert!(ends.windows(2).all(|pair| (pair[0].0 - pair[1].0).abs() < 0.01 && (pair[0].1 - pair[1].1).abs() < 0.01), "the bar moved: {ends:?}");
    }
}

#[test]
fn a_track_longer_than_an_hour_shows_hours() {
    let mut harness = harness(fixtures::mini_player);
    let player = harness.app.player.as_mut().unwrap();
    (player.position, player.duration) = (3599.0, 3700.0);
    harness.frame();
    assert!(shows(&harness, "59:59") && shows(&harness, "1:01:40"));
}
