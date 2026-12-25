//! The hand-drawn controls with the keyboard: tabs and lyrics as one Tab stop, menus, toggles.

use super::support::*;
use crate::app::{App, Page};
use crate::fixtures;
use crate::store::Theme;
use cpui::{Key, Shortcut};
use cpui_test::{Harness, Role};
use std::time::Duration;

/// The name of the widget with the focus.
fn focused(harness: &Harness<App>) -> String {
    harness.focused().and_then(|widget| widget.name().map(str::to_owned)).unwrap_or_default()
}

/// Presses `key` until the widget named `name` has the focus; the names passed on the way.
fn go_to(harness: &mut Harness<App>, key: Key, name: &str) -> Vec<String> {
    let mut passed = Vec::new();
    for _ in 0..80 {
        harness.key(key);
        harness.frame();
        let at = focused(harness);
        if at == name {
            return passed;
        }
        passed.push(at);
    }
    panic!("{name} is not reached, only {passed:?}");
}

fn back(harness: &mut Harness<App>) {
    harness.shortcut(Shortcut::new(Key::Tab).shift());
    harness.frame();
}

#[test]
fn tabs_are_one_stop_and_the_arrow_keys_choose_among_them() {
    let mut harness = harness(fixtures::settings_matcha);
    harness.app.settings.theme = Theme::Light;
    harness.frame();
    let names: Vec<&str> = Theme::ALL.iter().map(|theme| theme.label()).collect();
    let passed = go_to(&mut harness, Key::Tab, "Light");
    assert!(!passed.iter().any(|name| names.contains(&name.as_str())), "{passed:?}");
    harness.key(Key::Tab);
    harness.frame();
    assert!(!names.contains(&focused(&harness).as_str()), "Tab leaves the group");
    back(&mut harness);

    let start = Theme::ALL.iter().position(|theme| *theme == Theme::Light).unwrap();
    for (key, step) in [(Key::Right, 1), (Key::Down, 2), (Key::Right, 3), (Key::Left, 2), (Key::Up, 1), (Key::Left, 0), (Key::Left, 2)] {
        harness.key(key);
        harness.frame();
        let theme = Theme::ALL[(start + step) % 3];
        assert_eq!((focused(&harness).as_str(), harness.app.settings.theme), (theme.label(), theme), "{key:?}");
    }
    harness.key(Key::Tab);
    harness.frame();
    back(&mut harness);
    assert_eq!(focused(&harness), harness.app.settings.theme.label(), "Tab comes back to the chosen one");
}

#[test]
fn a_row_menu_works_from_the_keyboard_and_gives_the_focus_back() {
    let mut harness = harness(fixtures::library);
    harness.app.page = Page::Library;
    harness.frame();
    let dots = {
        go_to(&mut harness, Key::Tab, "Remove from Library");
        back(&mut harness);
        focused(&harness)
    };
    let row = key_center(&mut harness, "entry-more-0");
    assert_eq!(harness.focused().unwrap().center(), row, "the dots come before the bin");

    harness.key(Key::Enter);
    harness.frame();
    assert_eq!(harness.app.library_menu, Some(0));
    let items: Vec<String> = harness.all(Role::MenuItem).iter().filter_map(|item| item.name().map(str::to_owned)).collect();
    assert!(items.len() > 2, "{items:?}");
    assert_eq!(focused(&harness), items[0], "the first entry has the focus");
    let around = go_to(&mut harness, Key::Down, &items[0]);
    assert_eq!(around, items[1..], "Down goes through the entries and round");
    harness.key(Key::Up);
    harness.frame();
    assert_eq!(focused(&harness), items[items.len() - 1]);

    harness.key(Key::Escape);
    harness.frame();
    harness.frame();
    assert_eq!(harness.app.library_menu, None);
    assert_eq!((focused(&harness), harness.focused().unwrap().center()), (dots, row), "closing gives the focus back");

    harness.key(Key::Space);
    harness.frame();
    assert_eq!(focused(&harness), items[0], "it starts at the first entry again");
    go_to(&mut harness, Key::Down, "Track Details");
    harness.key(Key::Enter);
    harness.frame();
    assert_eq!(harness.app.library_menu, None);
    assert!(harness.app.track_inspector.is_some(), "Enter runs the entry");
}

#[test]
fn lyrics_are_one_stop_and_the_arrow_keys_play_the_lines_beside() {
    let mut harness = harness(fixtures::full_player);
    let position = |harness: &Harness<App>| harness.app.player.as_ref().unwrap().position;
    let playing = |harness: &Harness<App>| {
        let line = harness.all(Role::RadioButton).into_iter().find(|line| line.node.toggled() == Some(cpui::accesskit::Toggled::True));
        line.unwrap().name().unwrap().to_owned()
    };
    let before = playing(&harness);
    let passed = go_to(&mut harness, Key::Tab, &before);
    assert!(!passed.iter().any(|name| name.starts_with("Play from")), "{passed:?}");
    let at = position(&harness);
    harness.key(Key::Down);
    harness.frame();
    assert_ne!(focused(&harness), before);
    assert!(focused(&harness).starts_with("Play from") && position(&harness) > at, "the next line plays");
    for _ in 0..6 {
        harness.key(Key::Down);
        harness.advance(Duration::from_millis(300));
        assert!(!has_key(&mut harness, "lyrics-back"), "the lyrics follow the keyboard");
    }
}

#[test]
fn a_toggle_says_whether_it_is_on_and_answers_to_space() {
    let mut harness = harness(fixtures::queue);
    let on = |harness: &Harness<App>| harness.get(Role::Button, "Schedule Queue").node.toggled() == Some(cpui::accesskit::Toggled::True);
    assert!(!on(&harness));
    go_to(&mut harness, Key::Tab, "Schedule Queue");
    harness.key(Key::Space);
    harness.frame();
    assert!(on(&harness) && focused(&harness) == "Schedule Queue");
    harness.key(Key::Space);
    harness.frame();
    assert!(!on(&harness));
}

#[test]
fn a_pressed_control_keeps_its_look_and_the_arrow_keys_go_on_from_it() {
    let mut harness = harness(fixtures::settings_matcha);
    harness.app.settings.theme = Theme::Light;
    harness.advance(Duration::from_secs(1));
    let away = (600.0, 740.0);
    harness.move_to(away);
    harness.advance(Duration::from_secs(1));
    let resting = harness.snapshot().pixels.clone();
    // There and back with the pointer: hovering, choosing and leaving leaves no trace.
    let chosen = Theme::ALL.iter().position(|theme| *theme == Theme::Light).unwrap();
    for index in [chosen + 1, chosen] {
        click_key(&mut harness, &format!("theme/segment{index}"));
    }
    harness.move_to(away);
    harness.advance(Duration::from_secs(1));
    assert!(harness.snapshot().pixels == resting, "the tabs look as before");

    click_key(&mut harness, &format!("theme/segment{chosen}"));
    harness.key(Key::Right);
    harness.frame();
    assert_eq!(harness.app.settings.theme, Theme::ALL[chosen + 1], "the pressed tab has the keyboard");
}

#[test]
fn lyrics_go_on_from_the_playing_line_and_stay_one_stop() {
    let mut harness = harness(fixtures::full_player);
    let position = |harness: &Harness<App>| harness.app.player.as_ref().unwrap().position;
    go_to(&mut harness, Key::Tab, "Play from 1:04: We were never meant to fade");
    // The song has moved on five lines.
    harness.app.player.as_mut().unwrap().position = 85.0;
    harness.frame();
    harness.key(Key::Down);
    harness.frame();
    assert_eq!(position(&harness), 88.0, "the line after the playing one");
    harness.app.player.as_mut().unwrap().position = 60.0;
    harness.frame();
    harness.key(Key::Tab);
    harness.frame();
    assert!(!focused(&harness).starts_with("Play from"), "Tab leaves the lyrics: {}", focused(&harness));

    // The first line, pressed after scrolling to the top while a later one plays.
    let mut harness = self::harness(fixtures::full_player);
    harness.advance(Duration::from_secs(1));
    let line = key_center(&mut harness, "lyric-6");
    harness.scroll_at(line, 0.0, -2000.0);
    harness.advance(Duration::from_secs(1));
    let first = key_center(&mut harness, "lyric-0");
    harness.click_at(first);
    harness.advance(Duration::from_secs(2));
    assert!(!has_key(&mut harness, "lyrics-back"), "the lyrics follow the pressed line");
}

#[test]
fn alt_and_an_arrow_choose_nothing() {
    let mut harness = harness(fixtures::settings_matcha);
    go_to(&mut harness, Key::Tab, "Matcha");
    let before = harness.app.settings.theme_preset;
    for key in [Key::Left, Key::Right] {
        harness.shortcut(Shortcut::new(key).alt());
        harness.frame();
        assert_eq!(harness.app.settings.theme_preset, before, "{key:?} goes through the pages");
    }
}

#[test]
fn an_open_menu_keeps_the_keyboard_and_a_press_outside_gives_it_back() {
    let mut harness = harness(fixtures::library_lookup_status);
    let dots = key_center(&mut harness, "entry-more-0");
    harness.click_at(dots);
    harness.frame();
    go_to(&mut harness, Key::Down, "Cancel Lookup");
    harness.app.jobs[0].status = crate::jobs::Status::Done;
    for _ in 0..3 {
        harness.frame();
    }
    assert_eq!(focused(&harness), "Show in Folder", "its entry went");
    harness.click_at((700.0, 740.0));
    for _ in 0..3 {
        harness.frame();
    }
    assert_eq!(harness.app.library_menu, None);
    assert_eq!((focused(&harness).as_str(), harness.focused().unwrap().center()), ("More Actions", dots));
}

#[test]
fn pressing_a_control_that_is_cut_off_does_not_scroll() {
    let mut harness = harness_at(fixtures::library_overflow, (1024.0, 600.0));
    // The lowest row whose dots are at the edge of the page.
    let cut = keys(&mut harness).into_iter().rfind(|(key, rect)| key.starts_with("entry-more-") && rect.y + 4.0 < 574.0).unwrap();
    assert!(cut.1.y + cut.1.h > 550.0, "{cut:?}");
    harness.click_at((cut.1.x + cut.1.w / 2.0, cut.1.y + 3.0));
    harness.advance(Duration::from_secs(1));
    assert!(harness.app.library_menu.is_some());
    assert_eq!(key_rect(&mut harness, &cut.0).y, cut.1.y);
}

#[test]
fn searching_uncovers_the_field_first() {
    let mut harness = harness(fixtures::catalog_saved);
    harness.shortcut(Shortcut::command('f'));
    harness.frame();
    harness.type_text("abc");
    assert!(harness.app.catalog.input.text.ends_with("abc"), "{}", harness.app.catalog.input.text);

    let mut harness = self::harness(fixtures::full_player);
    harness.shortcut(Shortcut::command('l'));
    harness.frame();
    harness.type_text("https://example.com/1");
    assert!(!harness.app.player_full && harness.app.url.text.contains("example.com"));
}

#[test]
fn screen_readers_hear_notices_and_failures_once() {
    let mut harness = harness(fixtures::queue);
    let heard = |harness: &Harness<App>| -> Vec<String> {
        let nodes = harness.ctx.accessibility().nodes;
        let live = nodes.iter().filter(|(_, node)| node.live().is_some_and(|live| live != cpui::accesskit::Live::Off));
        live.filter_map(|(_, node)| node.label().map(str::to_owned)).collect()
    };
    assert_eq!(heard(&harness), [""; 0], "an old failure is not news");
    for _ in 0..2 {
        harness.app.error("Broken package");
        harness.frame();
        harness.frame();
        assert_eq!(heard(&harness), ["Error: Broken package"], "again for the same error");
        harness.advance(Duration::from_secs(3));
        assert_eq!(heard(&harness), [""; 0]);
    }
    let job = harness.app.jobs.iter().position(|job| matches!(job.status, crate::jobs::Status::Running)).unwrap();
    harness.app.jobs[job].status = crate::jobs::Status::Failed("No space left".into());
    harness.frame();
    harness.frame();
    assert!(heard(&harness).len() == 1 && heard(&harness)[0].ends_with("failed. No space left"), "{:?}", heard(&harness));
}

#[test]
fn the_verifier_details_keep_the_keyboard() {
    let mut harness = harness(fixtures::flac_checker_detail);
    harness.advance(Duration::from_secs(1));
    let mut names = std::collections::BTreeSet::new();
    for _ in 0..40 {
        harness.key(Key::Tab);
        harness.frame();
        names.insert(focused(&harness));
    }
    assert!(names.contains("Close") && !names.contains("Downloads") && !names.contains("Status"), "{names:?}");
    harness.key(Key::Escape);
    harness.frame();
    assert!(harness.app.flac_checker.detail.is_none());
}
