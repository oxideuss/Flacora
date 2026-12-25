//! The sidebar, notices, themes and what every page shares.

use super::support::*;
use crate::app::{App, ConfirmAction, Msg, Page, UndoAction};
use crate::fixtures;
use crate::jobs::Status;
use crate::preset::ThemePreset;
use crate::store::Theme;
use crate::ui::kit;
use crate::ui::theme::{ISLAND_GAP, MIN_WINDOW, PAGE_MAX, PAGE_PAD, Palette, SIDEBAR, STATUS_BAR, TOP_BAR};
use cpui::{Color, Key, Rect, Shortcut};
use cpui_test::{Harness, Role};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const PLOT: &str = "Audio Level in dBFS by Frequency and Time";

/// The page named in the title bar, after the app's own name.
fn page_title(harness: &Harness<App>) -> String {
    let labels = harness.all(Role::Label);
    let names: Vec<&str> = labels.iter().filter(|label| label.rect().y < TOP_BAR).filter_map(|label| label.name()).collect();
    assert_eq!(names.len(), 2, "{names:?}");
    assert_eq!(names[0], "Flacora");
    names[1].to_owned()
}

/// The Dismiss button of the notice that says `text`.
fn dismiss_button(harness: &Harness<App>, text: &str) -> (f32, f32) {
    let message = text_rect(harness, text);
    let buttons = harness.all(Role::Button);
    let beside = |at: (f32, f32)| at.1 > message.y && at.1 < message.y + message.h;
    buttons.iter().filter(|button| button.name() == Some("Dismiss")).map(|button| button.center()).find(|at| beside(*at)).expect("a button beside the notice")
}

/// Moves the clock that notices run on to `seconds` after the first frame, and draws one.
fn at(harness: &mut Harness<App>, seconds: f64) {
    harness.app.shell.epoch = Instant::now().checked_sub(Duration::from_secs_f64(seconds));
    harness.frame();
}

fn apply(harness: &mut Harness<App>, message: Msg) {
    harness.app.apply(message);
    harness.frame();
}

/// Drops files on the page, as the window reports it.
fn drop_files(harness: &mut Harness<App>, files: &[PathBuf]) {
    let input = &mut harness.ctx.input;
    input.pointer = Some((600.0, 400.0));
    input.file_hover = false;
    input.dropped = files.to_vec();
    harness.frame();
    harness.frame();
}

/// Drags files over the page, or out of the window again. Only in [`own_process`].
fn drag_files(harness: &mut Harness<App>, over: bool) {
    let input = &mut harness.ctx.input;
    input.pointer = over.then_some((600.0, 400.0));
    input.file_hover = over;
    harness.frame();
    harness.frame();
}

/// Headless runs only follow dragged files under a script, a setting of the whole process. Runs
/// the test named `test` again in a process of its own, where this returns true.
fn own_process(test: &str) -> bool {
    const INSIDE: &str = "FLACORA_TEST_DRAGS";
    if std::env::var_os(INSIDE).is_some() {
        crate::SCRIPTED.store(true, std::sync::atomic::Ordering::Relaxed);
        return true;
    }
    let (_, module) = module_path!().split_once("::").unwrap();
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    let output = command.args([&format!("{module}::{test}"), "--exact", "--include-ignored"]).env(INSIDE, "1").output().unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success() && text.contains("1 passed"), "{text}");
    false
}

fn channels(color: Color) -> [i32; 3] {
    [color.r, color.g, color.b].map(|channel| (channel * 255.0).round() as i32)
}

/// The colour drawn at a point.
fn color_at(harness: &Harness<App>, at: (f32, f32)) -> [i32; 3] {
    let shot = harness.snapshot();
    let pixel = shot.pixels[at.1 as usize * shot.width as usize + at.0 as usize];
    [16, 8, 0].map(|shift| (pixel >> shift & 0xFF) as i32)
}

/// The largest difference of a channel.
fn apart(a: [i32; 3], b: [i32; 3]) -> i32 {
    (0..3).map(|i| (a[i] - b[i]).abs()).max().unwrap()
}

/// How close the closest pixel of `rect` comes to `color`.
fn closest(harness: &Harness<App>, rect: Rect, color: Color) -> i32 {
    let (x, y) = (rect.x as usize, rect.y as usize);
    let spots = (y..y + rect.h as usize).flat_map(|y| (x..x + rect.w as usize).map(move |x| (x as f32, y as f32)));
    spots.map(|spot| apart(color_at(harness, spot), channels(color))).min().unwrap()
}

/// The window around the islands.
const FRAME: (f32, f32) = (2.0, 300.0);
/// The sidebar between its pages and its links.
const ISLAND: (f32, f32) = (100.0, 380.0);

fn every_look() -> impl Iterator<Item = (ThemePreset, Theme)> {
    ThemePreset::ALL.into_iter().flat_map(|preset| [(preset, Theme::Light), (preset, Theme::Dark)])
}

/// Chooses a theme and waits for the fade from the last one.
fn set_look(harness: &mut Harness<App>, (preset, theme): (ThemePreset, Theme)) -> Palette {
    harness.app.settings.theme_preset = preset;
    harness.app.settings.theme = theme;
    harness.frame();
    harness.advance(Duration::from_secs(1));
    let colors = Palette::new(preset, theme == Theme::Dark);
    assert_eq!(kit::pal(), colors, "{preset:?} in {theme:?}");
    colors
}

#[test]
fn the_sidebar_shows_each_page_with_its_content() {
    let mut harness = harness(fixtures::home);
    let pages = [
        ("nav-catalog", Page::Catalog, "Catalog", "catalog-install"),
        ("nav-library", Page::Library, "Library", "play-entry-0"),
        ("nav-extensions", Page::Extensions, "Extensions", "install-extension"),
        ("nav-verifier", Page::FlacChecker, "Verifier", "flac-browse"),
        ("nav-settings", Page::Settings, "Settings", "change-output"),
        ("nav-downloads", Page::Downloads, "Downloads", "url"),
    ];
    for (key, page, title, _) in pages {
        click_key(&mut harness, key);
        assert_eq!(harness.app.page, page, "after clicking {key}");
        assert_eq!(page_title(&harness), title);
        let shown = keys(&mut harness);
        for (_, other, _, content) in pages {
            assert_eq!(shown.iter().any(|(key, _)| key == content), other == page, "{content} on {page:?}");
        }
        // Only the link of the page on screen is marked as current.
        let links = harness.all(Role::Link);
        let current: Vec<_> = links.iter().filter(|link| link.node.aria_current().is_some()).filter_map(|link| link.name()).collect();
        assert_eq!(current, [title]);
    }
    let tops = ["nav-downloads", "nav-catalog", "nav-library", "nav-extensions", "nav-verifier", "nav-settings"].map(|key| key_rect(&mut harness, key).y);
    assert!(tops.is_sorted(), "{tops:?}");
}

#[test]
fn pages_show_their_name_without_a_description() {
    let mut harness = harness(|s| {
        fixtures::home(s);
        s.history.truncate(2);
    });
    for (key, title, description) in [
        ("nav-downloads", "Downloads", "Paste links from your music services."),
        ("nav-catalog", "Catalog", "Browse music services and choose tracks"),
        ("nav-library", "Library", "2 Downloads"),
        ("nav-verifier", "Verifier", "Check FLAC integrity"),
        ("nav-settings", "Settings", "Where downloads go, how Flacora looks"),
    ] {
        click_key(&mut harness, key);
        assert_eq!(page_title(&harness), title);
        assert!(!shows(&harness, description), "{title} is not described");
        // Nor in other words: the page starts with its controls.
        let page = SIDEBAR + 2.0 * ISLAND_GAP;
        let top = keys(&mut harness).iter().filter(|(_, rect)| rect.x >= page && rect.y > TOP_BAR).map(|(_, rect)| rect.y).fold(f32::MAX, f32::min);
        let header = |y: f32| y > TOP_BAR && y < top.min(TOP_BAR + 40.0);
        let labels = harness.all(Role::Label);
        let above: Vec<_> = labels.iter().filter(|label| label.rect().x >= page && header(label.rect().y)).filter_map(|label| label.name()).collect();
        assert!(above.is_empty(), "{title} starts with {above:?}");
        // Without a link there is no route to show, only where files go.
        if title == "Downloads" {
            assert!(!shows(&harness, "Using"));
            assert!(has_key(&mut harness, "destination"));
            harness.app.url.text = "https://tidal.com/track/441821360".into();
            harness.frame();
            assert!(shows(&harness, "Using") && has_key(&mut harness, "extension-pick/segment0"));
        }
    }
}

#[test]
fn the_sidebar_counts_installed_extensions_after_loading() {
    let count = |harness: &Harness<App>| {
        let link = harness.get(Role::Link, "Extensions");
        link.node.description().filter(|text| text.parse::<usize>().is_ok()).map(str::to_owned)
    };
    assert_eq!(count(&harness(fixtures::loading)), None, "nothing is counted before extensions load");

    let mut harness = harness(fixtures::fresh);
    click_key(&mut harness, "nav-extensions");
    assert_eq!(count(&harness).as_deref(), Some("0"));
    assert!(has_key(&mut harness, "drop-zone"));

    apply(&mut harness, Msg::Imported("odesli.fext".into(), Ok(Box::new(fixtures::installed("odesli")))));
    assert_eq!(count(&harness).as_deref(), Some("1"));
    assert!(harness.find(Role::Label, "1 Installed Extension").is_some() && shows(&harness, "Odesli"));
    // The count is drawn at the end of its row, not only described.
    let row = key_rect(&mut harness, "nav-extensions");
    let end = Rect::new(row.x + row.w - 30.0, row.y + 4.0, 26.0, row.h - 8.0);
    let drawn = |harness: &Harness<App>| harness.snapshot().pixels.clone();
    let before = drawn(&harness);
    apply(&mut harness, Msg::Imported("zeus.fext".into(), Ok(Box::new(fixtures::installed("zeus")))));
    assert_eq!(count(&harness).as_deref(), Some("2"));
    let (after, width) = (drawn(&harness), harness.snapshot().width as usize);
    let changed = (end.y as usize..(end.y + end.h) as usize).any(|y| {
        let line = y * width + end.x as usize..y * width + (end.x + end.w) as usize;
        before[line.clone()] != after[line]
    });
    assert!(changed, "the badge shows the new count");

    for (id, left) in [("zeus", "1"), ("odesli", "0")] {
        apply(&mut harness, Msg::Removed(id.into(), Ok(())));
        assert_eq!(count(&harness).as_deref(), Some(left));
    }
    assert!(has_key(&mut harness, "drop-zone"));
}

/// A queue, a library, extensions of every kind and a Catalog that can search.
fn everything(s: &mut App) {
    fixtures::queue(s);
    s.installed.extend(["athena", "squigly", "zeus", "lrclib", "musicbrainz", "deezer-web", "tidal-web"].map(fixtures::installed));
}

#[test]
fn pages_keep_their_controls_apart_and_in_view_when_the_window_resizes() {
    let mut harness = harness_at(everything, MIN_WINDOW);
    for size in [MIN_WINDOW, (800.0, 600.0), (1280.0, 720.0), (1920.0, 1080.0), (2560.0, 1440.0), MIN_WINDOW] {
        harness.resize(size.0, size.1);
        let (left, right) = (SIDEBAR + 2.0 * ISLAND_GAP, size.0 - ISLAND_GAP);
        let bottom = size.1 - STATUS_BAR;
        for page in ["nav-downloads", "nav-catalog", "nav-library", "nav-extensions", "nav-verifier", "nav-settings"] {
            click_key(&mut harness, page);
            let mut shown = keys(&mut harness);
            // The rest of a page is scrolled out below the window.
            shown.retain(|(_, rect)| rect.x >= left && rect.y > TOP_BAR && rect.y + rect.h <= bottom);
            assert!(shown.len() > 1, "{page} at {size:?}: {shown:?}");
            for (i, (key, a)) in shown.iter().enumerate() {
                assert!(a.x + a.w <= right, "{key} is cut off on {page} at {size:?}: {a:?}");
                for (other, b) in &shown[i + 1..] {
                    let inside = |a: &Rect, b: &Rect| a.x >= b.x && a.y >= b.y && a.x + a.w <= b.x + b.w && a.y + a.h <= b.y + b.h;
                    let over = a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
                    assert!(!over || inside(a, b) || inside(b, a), "{key} and {other} overlap on {page} at {size:?}: {a:?} {b:?}");
                }
            }
            // The content is at most PAGE_MAX wide and centred, PAGE_PAD from the page's edges at
            // least; a box around controls takes up to 12 px.
            let from = shown.iter().map(|(_, rect)| rect.x).fold(f32::MAX, f32::min);
            let to = shown.iter().map(|(_, rect)| rect.x + rect.w).fold(0.0, f32::max);
            let side = ((right - left - PAGE_MAX) / 2.0).max(PAGE_PAD).floor();
            let inside = |space: f32| (-1.0..=13.0).contains(&space);
            assert!(inside(from - left - side) && inside(right - side - to), "{page} at {size:?} spans {from} to {to}, not {} to {}", left + side, right - side);
        }
    }
}

#[test]
fn the_end_of_a_long_page_is_reached_in_the_smallest_window() {
    for (scene, last) in [
        (everything as fn(&mut App), "alternative-5-0"),
        (fixtures::settings_automation, "retry-limit/segment4"),
        (fixtures::library_overflow, "remove-entry-15"),
        (fixtures::notifications, "remove-zeus"),
        (fixtures::catalog_results, "catalog-more"),
    ] {
        let mut harness = harness_at(scene, MIN_WINDOW);
        (harness.app.info, harness.app.notice) = (None, None);
        harness.scroll_at((620.0, 400.0), 0.0, 5_000.0);
        harness.advance(Duration::from_secs(1));
        let rect = key_rect(&mut harness, last);
        assert!(rect.y > TOP_BAR && rect.y + rect.h < MIN_WINDOW.1 - STATUS_BAR, "{last} at {rect:?}");
    }
}

#[test]
fn the_sidebar_links_open_support_and_project_pages() {
    let mut harness = harness_at(fixtures::home, MIN_WINDOW);
    assert!(!has_key(&mut harness, "sidebar-update"));
    let rect = |harness: &mut Harness<App>, key: &str| key_rect(harness, key);
    let (coffee, settings) = (rect(&mut harness, "buy-me-a-coffee"), rect(&mut harness, "nav-settings"));
    assert_eq!((coffee.x, coffee.w, coffee.h), (settings.x, settings.w, settings.h));
    let heading = text_rect(&harness, "Other Projects");
    assert!(settings.y + settings.h < coffee.y && coffee.y + coffee.h <= heading.y);
    let (first, second) = (rect(&mut harness, "spotbye-status"), rect(&mut harness, "stream-hoarder-status"));
    assert_eq!((first.x, first.w), (second.x, second.w));
    assert!(heading.y + heading.h <= rect(&mut harness, "spotbye-site").y);
    assert!(second.y + second.h < MIN_WINDOW.1 - STATUS_BAR, "the last link is above the status bar");
    assert_eq!(harness.all(Role::Button).iter().filter(|button| button.name() == Some("Status")).count(), 2);
    opened();
    for (key, url) in [
        ("buy-me-a-coffee", "https://afkarxyz.gumroad.com/coffee"),
        ("spotbye-site", "https://spotbye.vip/"),
        ("spotbye-status", "https://status.spotbye.vip/"),
        ("stream-hoarder-site", "https://streamhoarder.app/"),
        ("stream-hoarder-status", "https://status.streamhoarder.app/"),
    ] {
        click_key(&mut harness, key);
        assert_eq!(opened(), [url], "{key}");
        assert_eq!(harness.app.page, Page::Downloads);
    }
}

#[test]
fn an_update_is_offered_above_the_sidebar_links_until_it_is_installed() {
    let mut harness = harness(|s| {
        fixtures::settings_update_available(s);
        s.page = Page::Downloads;
    });
    let (badge, coffee) = (key_rect(&mut harness, "sidebar-update"), key_rect(&mut harness, "buy-me-a-coffee"));
    assert!(badge.y + badge.h <= coffee.y);
    let version = harness.app.available_update.as_ref().unwrap().version.to_string();
    assert!(shows(&harness, "Update Available"));
    assert!(harness.find(Role::Button, &format!("v{version} Available")).is_some(), "the status bar names the version");
    opened();
    for key in ["sidebar-update", "status-update"] {
        click_key(&mut harness, key);
        assert_eq!(opened(), [format!("https://github.com/spotbye/Flacora/releases/tag/v{version}")], "{key}");
        assert_eq!(harness.app.page, Page::Downloads);
    }
    apply(&mut harness, Msg::UpdateChecked(None));
    assert!(!has_key(&mut harness, "sidebar-update") && !has_key(&mut harness, "status-update"));
    assert!(!shows(&harness, "Update Available"));
}

#[test]
fn extension_counts_and_ffmpeg_are_shown_on_their_own_pages() {
    let mut harness = harness(fixtures::home);
    assert!(!shows(&harness, "FFmpeg") && !shows(&harness, " Extensions") && !shows(&harness, "Installed Extension"));
    click_key(&mut harness, "nav-extensions");
    assert!(shows(&harness, "4 Installed Extensions") && shows(&harness, "Downloader (3)"));
    assert!(!shows(&harness, "FFmpeg"));
    click_key(&mut harness, "nav-settings");
    click_key(&mut harness, "settings-nav-helpers");
    assert!(shows(&harness, "FFmpeg") && shows(&harness, "9.0") && has_key(&mut harness, "browse-ffmpeg"));
}

const INSTALLED: &str = "Installed Zeus";
const BROKEN: &str = "broken.fext: This is not a Flacora extension package";

#[test]
fn notices_are_dismissed_one_at_a_time() {
    let mut harness = harness(fixtures::notifications);
    assert!(shows(&harness, INSTALLED) && shows(&harness, BROKEN));
    let button = dismiss_button(&harness, INSTALLED);
    harness.click_at(button);
    assert!(harness.app.info.is_none() && harness.app.notice.is_some());
    assert!(!shows(&harness, INSTALLED) && shows(&harness, BROKEN));
    let button = dismiss_button(&harness, BROKEN);
    harness.click_at(button);
    assert!(harness.app.notice.is_none() && !shows(&harness, BROKEN));

    // The other way round.
    let mut harness = self::harness(fixtures::notifications);
    let button = dismiss_button(&harness, BROKEN);
    harness.click_at(button);
    assert!(harness.app.notice.is_none() && harness.app.info.is_some());
    assert!(shows(&harness, INSTALLED) && !shows(&harness, BROKEN));
}

#[test]
fn notices_stand_at_the_bottom_right() {
    let harness = harness_at(fixtures::notifications, MIN_WINDOW);
    for text in [INSTALLED, BROKEN] {
        let message = text_rect(&harness, text);
        let dismiss = dismiss_button(&harness, text);
        assert!(message.x > MIN_WINDOW.0 / 2.0 && dismiss.0 > MIN_WINDOW.0 - 60.0 && dismiss.0 < MIN_WINDOW.0, "{message:?} {dismiss:?}");
        assert!(message.y > MIN_WINDOW.1 / 2.0);
    }
}

#[test]
fn the_details_of_a_failed_check_are_as_narrow_as_a_question() {
    let mut failed = harness(fixtures::verifier_failed);
    failed.advance(Duration::from_millis(500));
    let banner = text_rect(&failed, "Check Failed");
    let close = key_rect(&mut failed, "flac-close-detail");
    assert!(close.x + close.w - banner.x < 480.0, "{banner:?} {close:?}");

    let mut whole = harness(fixtures::flac_checker_detail);
    whole.advance(Duration::from_millis(500));
    assert!(key_rect(&mut whole, "flac-close-detail").x > close.x + 200.0, "a spectrogram keeps its width");
}

#[test]
fn notices_wear_the_colour_of_their_kind_and_expire_on_their_own() {
    for theme in [Theme::Dark, Theme::Light] {
        let mut harness = harness(fixtures::notifications);
        let colors = set_look(&mut harness, (ThemePreset::Neutral, theme));
        for (text, own, other) in [(INSTALLED, colors.success, colors.error), (BROKEN, colors.error, colors.success)] {
            let message = text_rect(&harness, text);
            let icon = Rect::new(message.x - 26.0, message.y, 16.0, message.h);
            let (own, other) = (closest(&harness, icon, own), closest(&harness, icon, other));
            assert!(own < 24 && other > own + 40, "{text} in {theme:?}: {own} from its colour, {other} from the other");
        }

        at(&mut harness, 2.0);
        assert!(shows(&harness, INSTALLED) && shows(&harness, BROKEN));
        at(&mut harness, 2.6);
        assert!(!shows(&harness, INSTALLED) && shows(&harness, BROKEN));
        assert!(harness.app.info.is_none());
        at(&mut harness, 3.5);
        assert!(shows(&harness, BROKEN), "an error stays longer");
        at(&mut harness, 4.1);
        assert!(!shows(&harness, BROKEN) && harness.app.notice.is_none());
    }

    // One that can be undone stays longer.
    let mut harness = harness(|s| {
        fixtures::notifications(s);
        s.undo = Some(UndoAction::FinishedJobs(Vec::new()));
    });
    assert!(harness.find(Role::Button, "Undo").is_some());
    at(&mut harness, 5.8);
    assert!(shows(&harness, INSTALLED));
    at(&mut harness, 6.2);
    assert!(!shows(&harness, INSTALLED) && harness.app.undo.is_none());
}

#[test]
fn notices_wait_while_the_pointer_is_on_one() {
    let mut harness = harness(fixtures::notifications);
    at(&mut harness, 2.0);
    let center = |rect: Rect| (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
    let (info, notice) = (center(text_rect(&harness, INSTALLED)), center(text_rect(&harness, BROKEN)));
    let both = |harness: &Harness<App>| shows(harness, INSTALLED) && shows(harness, BROKEN);
    harness.move_to(info);
    harness.frame();
    assert!(harness.app.info_hovered && !harness.app.notice_hovered);
    at(&mut harness, 8.0);
    assert!(both(&harness), "both wait well past their time");

    // From one straight onto the other, and onto the button that closes it.
    harness.move_to(notice);
    assert!(harness.app.notice_hovered && !harness.app.info_hovered);
    at(&mut harness, 13.0);
    assert!(both(&harness));
    let close = dismiss_button(&harness, BROKEN);
    harness.move_to(close);
    at(&mut harness, 18.0);
    assert!(both(&harness), "neither goes as the pointer reaches the button");

    // Leaving gives the one that was nearly gone a whole second, the other the rest of its time.
    harness.move_to((100.0, 400.0));
    assert!(!harness.app.info_hovered && !harness.app.notice_hovered);
    at(&mut harness, 18.1);
    at(&mut harness, 18.7);
    assert!(both(&harness));
    at(&mut harness, 19.6);
    assert!(!shows(&harness, INSTALLED) && shows(&harness, BROKEN));
    at(&mut harness, 20.8);
    assert!(!shows(&harness, BROKEN));
}

#[test]
fn notices_say_their_kind_to_a_screen_reader() {
    let harness = harness(fixtures::notifications);
    let nodes = harness.ctx.accessibility().nodes;
    for kind in ["Success", "Error"] {
        let says = |text: Option<&str>| text.is_some_and(|text| text.contains(kind));
        assert!(nodes.iter().any(|(_, node)| says(node.label()) || says(node.value()) || says(node.description())), "{kind} is only an icon");
    }
}

#[test]
fn packages_install_only_on_the_extensions_page() {
    const WHERE: &str = "Open Extensions to install packages.";
    let mut harness = harness(fixtures::queue);
    for page in ["nav-downloads", "nav-catalog", "nav-library", "nav-verifier", "nav-settings"] {
        click_key(&mut harness, page);
        harness.app.notice = None;
        drop_files(&mut harness, &["C:/Downloads/zeus.FEXT".into()]);
        assert!(harness.app.importing == 0 && shows(&harness, WHERE), "{page}");
        assert!(harness.app.flac_checker.entries.is_empty());
    }
    click_key(&mut harness, "nav-extensions");
    harness.app.notice = None;
    drop_files(&mut harness, &["C:/Downloads/athena-0.2.0-windows-x64.flacora".into(), "C:/Downloads/zeus.fext".into()]);
    assert!(shows(&harness, "Installing 2 Packages…") && harness.app.notice.is_none());

    click_key(&mut harness, "nav-downloads");
    drop_files(&mut harness, &["C:/Music/Golden.flac".into()]);
    assert_eq!(harness.app.importing, 2);
    assert!(shows(&harness, "Open the Verifier to check FLAC files."));

    // The full player covers the page.
    let mut harness = self::harness(fixtures::full_player);
    harness.app.page = Page::Extensions;
    drop_files(&mut harness, &["C:/Downloads/zeus.fext".into()]);
    assert!(harness.app.importing == 0 && harness.app.notice.as_ref().is_some_and(|notice| notice.message == WHERE));
}

#[test]
fn dragged_files_show_where_they_can_be_dropped() {
    if !own_process("dragged_files_show_where_they_can_be_dropped") {
        return;
    }
    let mut harness = harness(fixtures::queue);
    for page in ["nav-downloads", "nav-catalog", "nav-library", "nav-settings"] {
        click_key(&mut harness, page);
        drag_files(&mut harness, true);
        assert!(!harness.app.drop_over && !shows(&harness, "Drop to"), "{page} takes no files");
        drag_files(&mut harness, false);
    }
    click_key(&mut harness, "nav-extensions");
    assert!(!shows(&harness, "Drop to Install"));
    drag_files(&mut harness, true);
    assert!(harness.app.drop_over && shows(&harness, "Drop to Install"));
    assert!(shows(&harness, "Flacora Extension Packages (.fext)"));
    drag_files(&mut harness, false);
    assert!(!harness.app.drop_over && !shows(&harness, "Drop to Install"));
    drag_files(&mut harness, true);
    drop_files(&mut harness, &["C:/Downloads/athena.fext".into()]);
    assert!(harness.app.importing == 1 && !harness.app.drop_over && !shows(&harness, "Drop to Install"));

    // The Verifier's own zone answers for it, in place.
    let mut harness = self::harness(fixtures::flac_checker_empty);
    let zone = key_rect(&mut harness, "flac-empty");
    drag_files(&mut harness, true);
    assert!(harness.app.flac_drop_over && !harness.app.drop_over);
    assert!(shows(&harness, "Drop to Check") && !shows(&harness, "Drop to Install"));
    assert_eq!(key_rect(&mut harness, "flac-empty"), zone);
    drag_files(&mut harness, false);
    assert!(!harness.app.flac_drop_over && harness.app.flac_checker.entries.is_empty());
    assert!(shows(&harness, "Drop FLAC Files"));
}

#[test]
fn the_verifier_asks_only_for_flac_files() {
    if !own_process("the_verifier_asks_only_for_flac_files") {
        return;
    }
    for scene in [fixtures::flac_checker_empty as fn(&mut App), fixtures::flac_checker_results] {
        let mut harness = harness(scene);
        drag_files(&mut harness, true);
        assert!(shows(&harness, "Drop to Check") && !shows(&harness, "Install"));
    }
}

#[test]
fn an_empty_extension_page_lights_its_drop_zone_in_every_theme() {
    if !own_process("an_empty_extension_page_lights_its_drop_zone_in_every_theme") {
        return;
    }
    let mut harness = harness(fixtures::extensions_empty);
    let zone = key_rect(&mut harness, "drop-zone");
    // Away from its texts and its dashed edge.
    let spot = (zone.x + 40.0, zone.y + 40.0);
    for look in every_look() {
        let colors = set_look(&mut harness, look);
        harness.advance(Duration::from_secs(1));
        let resting = color_at(&harness, spot);
        assert!(apart(resting, channels(colors.group)) <= 1, "{look:?}: {resting:?}");
        let aside = color_at(&harness, ISLAND);
        drag_files(&mut harness, true);
        harness.advance(Duration::from_secs(1));
        assert!(apart(color_at(&harness, spot), resting) >= 4, "{look:?} shows where to drop");
        assert_eq!(key_rect(&mut harness, "drop-zone"), zone);
        assert!(shows(&harness, "Drop to Install") && !shows(&harness, "Flacora Extension Packages"));
        assert_eq!(color_at(&harness, ISLAND), aside, "nothing covers the page");
        drag_files(&mut harness, false);
        harness.advance(Duration::from_secs(1));
        assert_eq!(color_at(&harness, spot), resting, "{look:?} rests again");
        assert_eq!(key_rect(&mut harness, "drop-zone"), zone);
    }
}

#[test]
fn the_verifier_checks_picked_and_dropped_files() {
    let folder = tempfile::tempdir().unwrap();
    let file = |name: &str, bytes: &[u8]| {
        let path = folder.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    };
    let mut flac = include_bytes!("../../fixtures/flac-checker-test.flac").to_vec();
    let good = file("good.FLAC", &flac);
    flac[26] ^= 1;
    let bad = file("bad.flac", &flac);
    let wide = file("32-bit-stereo.flac", include_bytes!("../../fixtures/flac-checker-32bit.flac"));
    let plot = |harness: &Harness<App>| harness.find(Role::Image, PLOT).is_some();
    let rows = |harness: &mut Harness<App>| keys(harness).iter().filter(|(key, _)| key.starts_with("flac-detail-")).count();

    let mut harness = harness(fixtures::home);
    click_key(&mut harness, "nav-verifier");
    // A cancelled dialog checks nothing.
    click_key(&mut harness, "flac-browse");
    answer_dialog(&mut harness, &[]);
    assert!(harness.app.flac_checker.entries.is_empty() && has_key(&mut harness, "flac-empty"));

    // One file shows its result and its spectrogram.
    click_key(&mut harness, "flac-browse");
    answer_dialog(&mut harness, std::slice::from_ref(&good));
    finish_check(&mut harness);
    assert_eq!(harness.app.flac_checker.entries.len(), 1);
    assert!(harness.app.flac_checker.entries[0].result.as_ref().unwrap().as_ref().unwrap().md5_verified);
    for text in ["1 File Checked", "good.FLAC", "Integrity OK", "MD5 Matches"] {
        assert!(shows(&harness, text), "{text}");
    }
    assert!(plot(&harness) && rows(&mut harness) == 0, "no details to open");

    // Several files, picked over the first, list their results.
    click_key(&mut harness, "flac-browse");
    answer_dialog(&mut harness, &[good.clone(), bad, wide.clone()]);
    finish_check(&mut harness);
    let results: Vec<_> = harness.app.flac_checker.entries.iter().map(|entry| entry.result.clone().unwrap()).collect();
    assert!(results.len() == 3 && results[1].as_ref().unwrap_err().contains("MD5"));
    let report = results[2].as_ref().unwrap();
    assert_eq!((report.bits, report.channels, report.md5_verified), (32, 2, true));
    assert!(report.spectrogram.is_none(), "a batch draws no spectrograms");
    for text in ["3 Files Checked", "good.FLAC", "bad.flac", "32-bit-stereo.flac", "Check Failed", "32-bit / "] {
        assert!(shows(&harness, text), "{text}");
    }
    assert!(!plot(&harness) && rows(&mut harness) == 3);

    // Details draw the spectrogram of a file, or say why there is none.
    click_key(&mut harness, "flac-detail-2");
    assert_eq!(harness.app.flac_checker.detail.as_ref().map(|detail| detail.index), Some(2));
    finish_check(&mut harness);
    assert!(shows(&harness, "Details for 32-bit-stereo.flac") && plot(&harness));
    click_key(&mut harness, "flac-close-detail");
    assert!(harness.app.flac_checker.detail.is_none() && !shows(&harness, "Details for"));
    click_key(&mut harness, "flac-detail-1");
    assert!(shows(&harness, "Details for bad.flac") && !plot(&harness));
    harness.key(Key::Escape);
    assert!(harness.app.flac_checker.detail.is_none() && !shows(&harness, "Details for"));

    click_key(&mut harness, "flac-clear");
    assert!(harness.app.flac_checker.entries.is_empty() && has_key(&mut harness, "flac-empty"));

    // Files dropped beside the zone are checked too, others are refused.
    drop_files(&mut harness, &[folder.path().join("notes.txt")]);
    assert!(harness.app.flac_checker.entries.is_empty() && shows(&harness, "Choose or drop one or more FLAC files."));
    drop_files(&mut harness, &[good, wide]);
    finish_check(&mut harness);
    assert_eq!(harness.app.flac_checker.entries.len(), 2);
    assert!(rows(&mut harness) == 2 && shows(&harness, "2 Files Checked"));
}

#[test]
fn a_checked_file_shows_its_path_and_whole_result_on_hover() {
    let mut harness = harness_at(
        |s| {
            fixtures::flac_checker_results(s);
            for entry in &mut s.flac_checker.entries {
                entry.path = PathBuf::from("C:/Users/you/Music/Album").join(&entry.path);
            }
        },
        MIN_WINDOW,
    );
    let entry = &harness.app.flac_checker.entries[1];
    let name = entry.path.file_name().unwrap().to_string_lossy().into_owned();
    let path = entry.path.display().to_string();
    let detail = "16-bit / 44.1 kHz / 2 ch  ·  MD5 Matches  ·  Sharp Cutoff Near 16.0 kHz";
    let count = |harness: &Harness<App>, text: &str| harness.all(Role::Label).iter().filter(|label| label.name() == Some(text)).count();
    for (hovered, tip) in [(name.as_str(), path.as_str()), (detail, detail)] {
        let before = count(&harness, tip);
        harness.hover(Role::Label, hovered);
        harness.advance(Duration::from_secs(2));
        assert_eq!(count(&harness, tip), before + 1, "a tooltip shows {tip}");
        harness.move_to((100.0, 400.0));
        harness.advance(Duration::from_secs(2));
    }
}

#[test]
fn every_page_has_a_shortcut() {
    let mut harness = harness(fixtures::home);
    for (digit, page) in [
        ('2', Page::Catalog),
        ('3', Page::Library),
        ('4', Page::Extensions),
        ('5', Page::Settings),
        ('6', Page::FlacChecker),
        ('1', Page::Downloads),
        ('5', Page::Settings),
    ] {
        harness.shortcut(Shortcut::command(digit));
        assert_eq!(harness.app.page, page);
        assert_eq!(page_title(&harness), if page == Page::FlacChecker { "Verifier".to_owned() } else { format!("{page:?}") });
    }
    harness.shortcut(Shortcut::command('l'));
    assert_eq!(harness.app.page, Page::Downloads);
    // They work from a text field as well.
    click_key(&mut harness, "url");
    harness.type_text("https://tidal.com/track/1");
    harness.shortcut(Shortcut::command('3'));
    assert_eq!((harness.app.page, harness.app.url.text.as_str()), (Page::Library, "https://tidal.com/track/1"));

    // Search stays in the Library, and goes there from elsewhere without a catalog extension, to
    // the Catalog with one.
    let mut catalog = self::harness(|s| {
        fixtures::home(s);
        s.installed.push(fixtures::installed("deezer-web"));
    });
    for (harness, elsewhere) in [(&mut harness, Page::Library), (&mut catalog, Page::Catalog)] {
        for (key, page) in [("nav-library", Page::Library), ("nav-downloads", elsewhere), ("nav-settings", elsewhere)] {
            click_key(harness, key);
            harness.shortcut(Shortcut::command('f'));
            assert_eq!(harness.app.page, page, "from {key}");
        }
    }
}

#[test]
fn shortcuts_to_the_link_box_and_the_search_are_ready_to_type() {
    let mut harness = harness(fixtures::home);
    click_key(&mut harness, "nav-library");
    harness.shortcut(Shortcut::command('f'));
    harness.frame();
    harness.type_text("Deezer");
    assert_eq!(harness.app.search.text, "Deezer");
    harness.shortcut(Shortcut::command('l'));
    harness.frame();
    harness.type_text("https://tidal.com/track/1");
    assert_eq!(harness.app.url.text, "https://tidal.com/track/1");
}

#[test]
fn an_emptied_field_is_ready_to_type_again() {
    let mut harness = harness(everything);
    for (page, field, clear) in [("nav-downloads", "url", "downloads-clear-links"), ("nav-catalog", "catalog-input", "catalog-clear-input")] {
        click_key(&mut harness, page);
        click_key(&mut harness, field);
        harness.type_text("golden");
        click_key(&mut harness, clear);
        harness.type_text("https://tidal.com/track/1");
        let text = if field == "url" { &harness.app.url.text } else { &harness.app.catalog.input.text };
        assert_eq!(text, "https://tidal.com/track/1", "{field}");
    }
}

#[test]
fn escape_closes_confirmations_panels_and_menus() {
    let mut harness = harness(fixtures::queue);
    let active = harness.app.active_jobs();
    click_key(&mut harness, "cancel-all");
    assert_eq!(harness.app.confirm_action, Some(ConfirmAction::CancelAll));
    assert!(harness.find(Role::Button, "Keep Downloading").is_some());
    harness.key(Key::Escape);
    harness.advance(Duration::from_secs(1));
    assert!(harness.app.confirm_action.is_none() && harness.find(Role::Button, "Keep Downloading").is_none());
    assert_eq!(harness.app.active_jobs(), active, "nothing was cancelled");

    click_key(&mut harness, "queue-more");
    assert!(harness.app.queue_menu_open && has_key(&mut harness, "remove-unsuccessful"));
    harness.key(Key::Escape);
    assert!(!harness.app.queue_menu_open && !has_key(&mut harness, "remove-unsuccessful"));
    assert_eq!(harness.focused().and_then(|widget| widget.name().map(str::to_owned)).as_deref(), Some("More Queue Actions"), "the keyboard goes on from the menu's button");

    click_key(&mut harness, "nav-extensions");
    click_key(&mut harness, "configure-nereus");
    assert_eq!(harness.app.extension_settings.as_deref(), Some("nereus"));
    assert!(has_key(&mut harness, "setting-nereus-quality/segment0"));
    harness.key(Key::Escape);
    assert!(harness.app.extension_settings.is_none() && !has_key(&mut harness, "setting-nereus-quality/segment0"));
}

#[test]
fn a_theme_applies_at_once_to_every_page() {
    let mut harness = harness_at(fixtures::queue, MIN_WINDOW);
    harness.ctx.set_system_dark(true);
    click_key(&mut harness, "nav-settings");
    click_key(&mut harness, "settings-nav-appearance");
    let near = |harness: &Harness<App>, at: (f32, f32), color: Color| apart(color_at(harness, at), channels(color)) <= 1;
    for preset in ThemePreset::ALL {
        click_key(&mut harness, &format!("theme-preset-{}", preset.key()));
        assert_eq!((harness.app.settings.theme_preset, harness.app.settings.theme), (preset, Theme::System));
        let colors = Palette::new(preset, true);
        assert!(near(&harness, FRAME, colors.frame) && near(&harness, ISLAND, colors.card), "{preset:?}");
        // The chosen card alone has an accent edge.
        for card in ThemePreset::ALL {
            let rect = key_rect(&mut harness, &format!("theme-preset-{}", card.key()));
            assert_eq!(near(&harness, (rect.x + 1.0, rect.y + rect.h / 2.0), colors.accent), card == preset, "{card:?} while {preset:?} is chosen");
        }
    }
    click_key(&mut harness, "theme-preset-matcha");
    click_key(&mut harness, "theme/segment1");
    assert_eq!((harness.app.settings.theme_preset, harness.app.settings.theme), (ThemePreset::Matcha, Theme::Light));
    let colors = Palette::new(ThemePreset::Matcha, false);
    assert!(near(&harness, FRAME, colors.frame));
    click_key(&mut harness, "nav-downloads");
    let row = (254.0, key_center(&mut harness, "cancel-1").1);
    assert!(near(&harness, row, colors.group), "the queue follows: {:?}", color_at(&harness, row));
}

#[test]
fn rows_pages_and_the_window_stand_apart_in_every_theme() {
    let mut harness = harness(fixtures::choose);
    let row = (254.0, key_center(&mut harness, "cancel-1").1);
    for look in every_look() {
        set_look(&mut harness, look);
        let [frame, island, group] = [FRAME, ISLAND, row].map(|at| color_at(&harness, at));
        for (what, a, b) in [("the page and the window", island, frame), ("a job and the page", group, island), ("a job and the window", group, frame)] {
            assert!(apart(a, b) >= 4, "{look:?}: {what} are {a:?} and {b:?}");
        }
    }
}

#[test]
fn a_theme_moves_nothing_and_its_controls_work() {
    // Every widget and text with its place.
    let layout = |harness: &mut Harness<App>| {
        harness.frame();
        let nodes = harness.ctx.accessibility().nodes.into_iter();
        let texts: Vec<_> = nodes.map(|(_, node)| (node.role(), node.label().or(node.value()).map(str::to_owned), node.bounds())).collect();
        (texts, keys(harness))
    };
    for scene in [
        fixtures::queue as fn(&mut App),
        fixtures::library,
        fixtures::catalog_results,
        fixtures::settings,
        fixtures::extensions_page,
        fixtures::queue_cancel_confirmation,
    ] {
        let mut harness = harness(scene);
        harness.advance(Duration::from_secs(1));
        let first = layout(&mut harness);
        for look in every_look() {
            set_look(&mut harness, look);
            assert_eq!(layout(&mut harness), first, "{look:?}");
        }
    }
    let mut tagging = harness(fixtures::auto_tag_available_settings);
    let on = |harness: &Harness<App>| harness.get(Role::Switch, "Automatically Tag Downloads").node.toggled() == Some(cpui::accesskit::Toggled::True);
    for look in every_look() {
        set_look(&mut tagging, look);
        for wanted in [true, false] {
            click_key(&mut tagging, "auto-tag");
            assert!(tagging.app.settings.auto_tag == wanted && on(&tagging) == wanted, "{look:?}");
        }
        let mut choose = harness(fixtures::choose);
        set_look(&mut choose, look);
        assert_eq!(choose.app.jobs[0].status, Status::Choosing);
        click_key(&mut choose, "choose-1-0");
        assert_ne!(choose.app.jobs[0].status, Status::Choosing, "{look:?}");
    }
}

#[test]
fn pickers_name_their_service_and_choice() {
    let mut harness = harness(fixtures::settings);
    click_key(&mut harness, "settings-nav-defaults");
    let value = |harness: &Harness<App>| harness.get(Role::ComboBox, "Tidal").node.value().map(str::to_owned);
    assert_eq!(value(&harness).as_deref(), Some("Automatic"));
    click_key(&mut harness, "default-tidal");
    harness.click(Role::ListBoxOption, "Nereus");
    harness.advance(Duration::from_secs(1));
    assert_eq!(harness.app.settings.preferred.get("tidal").map(String::as_str), Some("nereus"));
    assert_eq!(value(&harness).as_deref(), Some("Nereus"));
    click_key(&mut harness, "default-tidal");
    let options = harness.all(Role::ListBoxOption);
    let picked: Vec<_> = options.iter().filter(|option| option.node.is_selected() == Some(true)).filter_map(|option| option.name()).collect();
    assert_eq!(picked, ["Nereus"]);
}

#[test]
fn pickers_filters_and_cards_are_large_enough_to_press() {
    for (scene, prefixes) in [
        (fixtures::settings_matcha as fn(&mut App), &["theme-preset-", "theme/"][..]),
        (fixtures::settings_default_dropdown, &["default-"]),
        (fixtures::catalog_feed, &["catalog-feed-item-", "catalog-provider-"]),
        (fixtures::library, &["library-filters/", "library-sort/", "play-entry-"]),
        (fixtures::queue, &["queue-filter-", "extension-pick/"]),
    ] {
        let mut harness = harness(scene);
        let shown = keys(&mut harness);
        for prefix in prefixes {
            let sizes: Vec<_> = shown.iter().filter(|(key, _)| key.starts_with(prefix)).map(|(_, rect)| (rect.w, rect.h)).collect();
            assert!(!sizes.is_empty() && sizes.iter().all(|(w, h)| *w >= 24.0 && *h >= 24.0), "{prefix}: {sizes:?}");
        }
    }
    let feed = harness(fixtures::catalog_feed);
    for name in ["Scroll Left", "Scroll Right"] {
        let buttons = feed.all(Role::Button);
        let rect = buttons.iter().find(|button| button.name() == Some(name)).unwrap().rect();
        assert!(rect.w >= 24.0 && rect.h >= 24.0, "{name}: {rect:?}");
    }
}

#[test]
fn cards_and_tabs_say_their_name_and_choice_and_take_the_keyboard() {
    let on = |harness: &Harness<App>, name: &str| {
        let nodes = harness.ctx.accessibility().nodes;
        let control = nodes.iter().map(|(_, node)| node).find(|node| node.role() != Role::Label && node.label().is_some_and(|label| label.contains(name)));
        control.map(|node| node.toggled() == Some(cpui::accesskit::Toggled::True) || node.is_selected() == Some(true))
    };
    let mut feed = harness(fixtures::catalog_feed);
    click_key(&mut feed, "catalog-feed-item-0-0");
    assert_eq!(on(&feed, "Golden"), Some(true), "a chosen track of the feed");

    let mut harness = harness(fixtures::settings_matcha);
    assert_eq!((on(&harness, "Matcha"), on(&harness, "Stone")), (Some(true), Some(false)));
    assert!(on(&harness, "Color Mode").is_some() && on(&harness, "Dark").is_some(), "the colour modes and their group");
    // Stone follows Matcha: an arrow key moves there in a group of radio buttons.
    let mut arrow = true;
    for _ in 0..60 {
        match harness.focused().and_then(|widget| widget.name().map(str::to_owned)).as_deref() {
            Some("Stone") => break,
            Some("Matcha") if std::mem::take(&mut arrow) => harness.key(Key::Right),
            _ => harness.key(Key::Tab),
        };
    }
    harness.key(Key::Space);
    assert_eq!(harness.app.settings.theme_preset, ThemePreset::Stone, "chosen with the keyboard");
    assert_eq!(on(&harness, "Stone"), Some(true));
}

#[test]
fn fixture_manifests_have_unique_extension_ids() {
    let ids: std::collections::BTreeSet<_> =
        fixtures::MANIFESTS.iter().map(|json| crate::extensions::parse_manifest(&json.to_string()).unwrap().id).collect();
    assert_eq!(ids.len(), fixtures::MANIFESTS.len());
}
