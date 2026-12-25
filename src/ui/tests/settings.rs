//! The Settings page.

use super::*;
use crate::app::{Link, Msg, RESOLVER_KEY, SaveState};
use crate::helpers::Helper;
use crate::output::{Filename, Folders, Layout};
use crate::store::{self, ExtensionStatus, Theme};
use crate::ui::theme::{MIN_WINDOW, PAGE_PAD, STATUS_BAR, TOP_BAR};
use cpui::accesskit::Toggled;
use cpui::{Key, Rect};
use cpui_test::Element;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// `scene` with the settings section `id` open.
fn section(scene: fn(&mut App), id: &str) -> Harness<App> {
    section_at(scene, id, (1180.0, 760.0))
}

fn section_at(scene: fn(&mut App), id: &str, size: (f32, f32)) -> Harness<App> {
    let mut harness = harness_at(scene, size);
    assert_eq!(harness.app.page, Page::Settings);
    open(&mut harness, id);
    harness
}

/// Opens the section `id` from the menu.
fn open(harness: &mut Harness<App>, id: &str) {
    click_key(harness, &format!("settings-nav-{id}"));
}

/// Whether the widget keyed `key` can be used. One that just appeared has a place, and so a key,
/// from its second frame on.
fn offers(harness: &mut Harness<App>, key: &str) -> bool {
    harness.frame();
    has_key(harness, key)
}

/// Whether the dialog named `title` is open.
fn asks(harness: &Harness<App>, title: &str) -> bool {
    harness.find(Role::Dialog, title).is_some()
}

/// The choices of the open list, in order.
fn options(harness: &Harness<App>) -> Vec<String> {
    harness.all(Role::ListBoxOption).iter().filter_map(|option| option.name().map(str::to_owned)).collect()
}

/// Opens the list keyed `key` and picks `option`.
fn pick(harness: &mut Harness<App>, key: &str, option: &str) {
    click_key(harness, key);
    harness.click(Role::ListBoxOption, option);
    harness.advance(Duration::from_millis(500));
    assert!(options(harness).is_empty(), "a choice closes the list");
}

/// What the list named `name` shows as chosen.
fn chosen(harness: &Harness<App>, name: &str) -> String {
    harness.get(Role::ComboBox, name).node.value().unwrap_or_default().to_owned()
}

/// Whether the switch named `name` is drawn on.
fn is_on(harness: &Harness<App>, name: &str) -> bool {
    harness.get(Role::Switch, name).node.toggled() == Some(Toggled::True)
}

fn button(harness: &mut Harness<App>, name: &str) {
    harness.click(Role::Button, name);
    harness.advance(Duration::from_millis(500));
}

/// The path in Path Preview.
fn preview(harness: &Harness<App>) -> String {
    let label = harness.get(Role::Label, "Path Preview").rect();
    let middle = label.y + label.h / 2.0;
    let path = harness.all(Role::Label).into_iter().find(|text| text.rect().x > label.x && (text.center().1 - middle).abs() < 2.0);
    path.expect("a path beside Path Preview").name().unwrap().to_owned()
}

/// The texts in the row of the helper whose Browse button is keyed `key`.
fn helper_row(harness: &mut Harness<App>, key: &str) -> Vec<Element> {
    let left = key_rect(harness, "settings-nav-helpers");
    let rows = ["browse-ffmpeg", "browse-cloakbrowser"].map(|key| (key, key_center(harness, key).1));
    let nearest = |y: f32| rows.iter().min_by(|a, b| (a.1 - y).abs().total_cmp(&(b.1 - y).abs())).unwrap().0;
    let texts = harness.all(Role::Label).into_iter();
    texts.filter(|text| text.rect().x > left.x + left.w && (text.center().1 - rows[0].1).abs() < 100.0 && nearest(text.center().1) == key).collect()
}

fn has_text(texts: &[Element], text: &str) -> bool {
    texts.iter().any(|label| label.name() == Some(text))
}

/// Lets the app work in the background, which saves its settings, with its data in `root`.
fn connect(harness: &mut Harness<App>, root: &Path) {
    harness.app.paths.root = root.to_path_buf();
    harness.app.link = Some(Link::new(Arc::new(|| {})));
}

/// Checks that the settings file holds the settings as they are, once the save under way ended.
#[track_caller]
fn assert_saved(harness: &mut Harness<App>, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while harness.app.settings_save != SaveState::Idle {
        assert!(Instant::now() < deadline, "the save never ended");
        std::thread::sleep(Duration::from_millis(1));
        harness.frame();
    }
    assert!(store::load_settings(&harness.app.paths) == harness.app.settings, "{what} is not saved");
}

fn overlap(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

#[test]
fn a_restored_queue_starts_by_itself_only_when_chosen() {
    let mut harness = section(fixtures::settings, "queue");
    let name = "Start Restored Queue Automatically";
    assert!(!harness.app.settings.resume_queue_on_start && !is_on(&harness, name));
    assert!(!offers(&mut harness, "reset-queue"));
    click_key(&mut harness, "queue-startup");
    assert!(harness.app.settings.resume_queue_on_start && is_on(&harness, name));
    click_key(&mut harness, "reset-queue");
    assert!(!harness.app.settings.resume_queue_on_start && !is_on(&harness, name));
    assert!(!offers(&mut harness, "reset-queue"));
}

#[test]
fn automatic_lyrics_and_embedding_are_chosen_apart_and_reset_together() {
    fn lyrics_off(s: &mut App) {
        fixtures::lyrics_settings(s);
        s.settings.lyrics = Default::default();
    }
    let (list, embed) = ("Automatically Get Lyrics", "Embed Lyrics in FLAC");
    let mut harness = section(lyrics_off, "downloads");
    assert_eq!(chosen(&harness, list), "Off");
    pick(&mut harness, "auto-lyrics", "Musixmatch");
    assert_eq!(harness.app.settings.lyrics.provider.as_deref(), Some("musixmatch"));
    assert_eq!(chosen(&harness, list), "Musixmatch");
    assert!(!harness.app.settings.lyrics.embed && !is_on(&harness, embed), "a provider leaves embedding alone");
    click_key(&mut harness, "embed-lyrics");
    assert!(harness.app.settings.lyrics.embed && is_on(&harness, embed));
    pick(&mut harness, "auto-lyrics", "Off");
    assert!(harness.app.settings.lyrics.provider.is_none());
    assert!(harness.app.settings.lyrics.embed && is_on(&harness, embed), "Off leaves embedding alone");

    click_key(&mut harness, "reset-download-settings");
    button(&mut harness, "Reset to Default");
    assert_eq!(harness.app.settings.lyrics, Default::default());
    assert!(!is_on(&harness, embed));

    // Without a lyrics extension there is nothing to choose, unless one was chosen before.
    let mut harness = section(fixtures::settings, "downloads");
    assert!(!offers(&mut harness, "auto-lyrics") && !offers(&mut harness, "embed-lyrics"));
    harness.app.settings.lyrics.provider = Some("lrclib".into());
    assert!(offers(&mut harness, "auto-lyrics"));
    assert_eq!(chosen(&harness, list), "Unavailable");
}

#[test]
fn automatic_tagging_is_off_until_enabled() {
    let mut harness = section(fixtures::auto_tag_available_settings, "downloads");
    let name = "Automatically Tag Downloads";
    assert!(!harness.app.settings.auto_tag && !is_on(&harness, name));
    click_key(&mut harness, "auto-tag");
    assert!(harness.app.settings.auto_tag && is_on(&harness, name));
    click_key(&mut harness, "auto-tag");
    assert!(!harness.app.settings.auto_tag && !is_on(&harness, name));
}

#[test]
fn the_tagging_switch_shows_only_with_an_extension_that_can_tag() {
    let mut harness = section(fixtures::settings, "downloads");
    assert!(!offers(&mut harness, "auto-tag"));

    let mut old = fixtures::installed("tidal-web");
    old.manifest.version = "1.0.0".into();
    harness.app.installed.push(old);
    assert!(!offers(&mut harness, "auto-tag"), "an outdated extension cannot tag");

    *harness.app.installed.last_mut().unwrap() = fixtures::installed("tidal-web");
    harness.frame();
    assert!(shows(&harness, "Uses a matching Web extension."));
    click_key(&mut harness, "auto-tag");
    assert!(harness.app.settings.auto_tag);

    harness.app.removing.insert("tidal-web".into());
    assert!(!offers(&mut harness, "auto-tag"), "nor can one being removed");
    assert!(harness.app.settings.auto_tag, "the choice stays for the next one");
}

#[test]
fn files_and_folders_are_named_as_chosen_in_the_chosen_folder() {
    let mut harness = section(fixtures::settings, "downloads");
    pick(&mut harness, "filename", "Title - Artist");
    pick(&mut harness, "folders", "Album Artist / Album");
    assert_eq!(harness.app.settings.layout, Layout { filename: Filename::TitleArtist, folders: Folders::ArtistAlbum, ..Default::default() });
    assert_eq!((chosen(&harness, "File Name"), chosen(&harness, "Folder Organization")), ("Title - Artist".into(), "Album Artist / Album".into()));

    // Cancelling the folder dialog keeps the folder.
    let before = harness.app.settings.output.clone();
    click_key(&mut harness, "change-output");
    answer_dialog(&mut harness, &[]);
    assert_eq!(harness.app.settings.output, before);

    let folder = PathBuf::from("C:/Music/Organized");
    click_key(&mut harness, "change-output");
    answer_dialog(&mut harness, std::slice::from_ref(&folder));
    assert_eq!(harness.app.settings.output, folder);
    assert!(harness.find(Role::Label, "C:/Music/Organized").is_some(), "the row shows the new folder");
    assert_eq!(Path::new(&preview(&harness)), folder.join("HUNTR_X").join("KPop Demon Hunters").join("Golden - HUNTR_X.flac"));
}

#[test]
fn a_custom_template_is_previewed_and_applied_only_when_valid() {
    let mut harness = section(fixtures::settings, "downloads");
    pick(&mut harness, "filename", "Custom Template");
    assert!(!offers(&mut harness, "folders"), "the template names the folders");
    let first = harness.app.settings.layout.template.clone();
    let retype = |harness: &mut Harness<App>, text: &str| {
        click_key(harness, "template-input");
        harness.shortcut(Shortcut::command('a'));
        harness.type_text(text);
        harness.frame();
    };

    retype(&mut harness, "{bad}");
    assert_eq!(harness.app.template_draft.text, "{bad}");
    let error = crate::output::template::preview("{bad}").unwrap_err();
    assert!(shows(&harness, &error), "the problem is named");
    assert_eq!(preview(&harness), "Fix the Template to Preview");
    assert!(!offers(&mut harness, "apply-template"), "an invalid template cannot be applied");
    harness.key(Key::Enter);
    assert_eq!(harness.app.settings.layout.template, first, "not by Enter either");
    // Enter says why in a message, too.
    button(&mut harness, "Dismiss");

    let template = "{disc:02}/{track:02} {title}";
    retype(&mut harness, template);
    assert!(!shows(&harness, &error));
    assert!(preview(&harness).ends_with("01 Golden.flac"), "{}", preview(&harness));
    assert_eq!(harness.app.settings.layout.template, first, "the preview comes before applying");
    click_key(&mut harness, "apply-template");
    assert_eq!(harness.app.settings.layout.template, template);
    assert!(preview(&harness).ends_with("01 Golden.flac"));
    assert!(!offers(&mut harness, "apply-template"), "nothing is left to apply");

    // Enter in the field applies too.
    retype(&mut harness, "{artist}/{title}");
    harness.key(Key::Enter);
    assert_eq!(harness.app.settings.layout.template, "{artist}/{title}");
}

#[test]
fn numbered_files_in_artist_and_album_folders_are_previewed_in_the_smallest_window() {
    let mut harness = section_at(fixtures::settings, "downloads", MIN_WINDOW);
    pick(&mut harness, "filename", "01.Artist - Title");
    pick(&mut harness, "folders", "Track Artist / Album");
    assert_eq!(harness.app.settings.layout, Layout { filename: Filename::NumberedArtistTitle, folders: Folders::TrackArtistAlbum, ..Default::default() });
    let example = harness.app.settings.output.join("HUNTR_X").join("KPop Demon Hunters").join("01.HUNTR_X - Golden.flac");
    assert_eq!(Path::new(&preview(&harness)), example);
}

#[test]
fn a_path_cut_off_in_the_smallest_window_is_read_in_full_on_hover() {
    fn long_paths(s: &mut App) {
        fixtures::numbered_output_settings(s);
        s.settings.output = PathBuf::from("C:/Users/you/Music").join("A Folder with a Long Name ".repeat(4).trim_end());
        s.settings.helpers.ffmpeg_dir = Some(s.settings.output.join("FFmpeg"));
    }
    let mut harness = section_at(long_paths, "downloads", MIN_WINDOW);
    let settings = harness.app.settings.clone();
    let example = preview(&harness);
    let folder = |path: &Path| path.to_string_lossy().into_owned();
    for (id, path) in [("downloads", example), ("downloads", folder(&settings.output)), ("helpers", folder(settings.helpers.ffmpeg_dir.as_ref().unwrap()))] {
        open(&mut harness, id);
        let shown = |harness: &Harness<App>| harness.all(Role::Label).into_iter().filter(|text| text.name() == Some(&path)).count();
        assert_eq!(shown(&harness), 1);
        harness.hover(Role::Label, &path);
        harness.advance(Duration::from_secs(2));
        assert_eq!(shown(&harness), 2, "a tooltip repeats {path} in full");
    }
}

#[test]
fn the_colour_mode_changes_the_window_at_once() {
    let mut harness = section(fixtures::settings, "appearance");
    // Light and Dark hold whatever the system uses; the first mode follows it.
    for system_dark in [true, false] {
        harness.ctx.set_system_dark(system_dark);
        for (segment, theme, dark) in [(1, Theme::Light, false), (2, Theme::Dark, true), (0, Theme::System, system_dark), (2, Theme::Dark, true), (0, Theme::System, system_dark)] {
            click_key(&mut harness, &format!("theme/segment{segment}"));
            assert_eq!(harness.app.settings.theme, theme);
            let page = pixel(&harness, (1100.0, 600.0));
            assert!(if dark { page < 80 } else { page > 200 }, "{theme:?} in a system with dark = {system_dark}: {page}");
        }
    }

    // The section for extensions is named in the menu, and has a row for link resolvers.
    assert!(shows(&harness, "Default Extensions"));
    open(&mut harness, "defaults");
    assert!(harness.find(Role::Label, "Link Resolver").is_some());
}

#[test]
fn the_helpers_say_how_to_get_ffmpeg_when_it_is_missing() {
    let mut harness = section(fixtures::settings_without_ffmpeg, "helpers");
    harness.click(Role::Link, "Downloads");
    harness.click(Role::Link, "Settings");
    open(&mut harness, "helpers");
    let row = helper_row(&mut harness, "browse-ffmpeg");
    let (status, help) = if store::CAN_DOWNLOAD_FFMPEG {
        ("On Demand", "Extensions that need FFmpeg download FFmpeg and ffprobe on first use.")
    } else {
        ("Missing", "Install FFmpeg and ffprobe and add them to PATH.")
    };
    assert!(has_text(&row, "FFmpeg") && has_text(&row, status) && has_text(&row, help), "{row:?}");
}

#[test]
fn helpers_show_their_status_beside_the_name_and_the_version_below() {
    let mut harness = harness(fixtures::home);
    harness.click(Role::Link, "Settings");
    open(&mut harness, "helpers");
    for (key, name, version, status) in [
        ("browse-ffmpeg", "FFmpeg", "9.0", "Ready"),
        ("browse-cloakbrowser", "CloakBrowser", "145.0.7632.159.7", "Installed"),
    ] {
        let row = helper_row(&mut harness, key);
        let rect = |text: &str| row.iter().find(|label| label.name() == Some(text)).unwrap_or_else(|| panic!("{text} is in the row of {name}")).rect();
        let (name, status, version, browse) = (rect(name), rect(status), rect(version), key_rect(&mut harness, key));
        assert!(status.x > name.x + name.w && browse.x > status.x + status.w);
        assert!((status.y + status.h / 2.0 - name.y - name.h / 2.0).abs() < 1.5, "{name:?} {status:?}");
        assert!(version.y >= name.y + name.h - 0.5 && (version.x - name.x).abs() < 0.5, "{name:?} {version:?}");
    }
}

#[test]
fn the_browser_shows_its_status_and_cannot_be_removed() {
    for (scene, status) in [(fixtures::settings as fn(&mut App), "Installed"), (fixtures::settings_without_browser, "On Demand")] {
        let mut harness = section(scene, "helpers");
        harness.click(Role::Link, "Downloads");
        harness.click(Role::Link, "Settings");
        open(&mut harness, "helpers");
        let row = helper_row(&mut harness, "browse-cloakbrowser");
        assert!(has_text(&row, status), "{status}: {row:?}");
        assert!(!keys(&mut harness).iter().any(|(key, _)| key.contains("remove")));
        assert!(!harness.all(Role::Button).iter().any(|button| button.name().is_some_and(|name| name.contains("Remove"))));
    }
}

#[test]
fn a_newer_helper_offers_an_update_that_shows_its_progress() {
    let mut harness = section(fixtures::settings_helper_updates, "helpers");
    let row = helper_row(&mut harness, "browse-ffmpeg");
    assert!(has_text(&row, "Update Available") && has_text(&row, "9.0 → 9.1"), "{row:?}");
    let row = helper_row(&mut harness, "browse-cloakbrowser");
    assert!(has_text(&row, "Update Available") && has_text(&row, "145.0.7632.159.7 → 159.0.8154.58.1"), "{row:?}");
    assert!(harness.all(Role::ProgressIndicator).is_empty());

    click_key(&mut harness, "update-browser");
    assert_eq!(harness.app.helper_installs.get(&Helper::Browser), Some(&0.0));
    assert!(!offers(&mut harness, "update-browser"));
    assert!(has_text(&helper_row(&mut harness, "browse-cloakbrowser"), "Updating 0%"));
    assert_eq!(harness.all(Role::ProgressIndicator).len(), 1);
    assert!(offers(&mut harness, "update-ffmpeg"), "the other helper can still be updated");
    harness.app.apply(Msg::HelperProgress(Helper::Browser, 0.42));
    let row = helper_row(&mut harness, "browse-cloakbrowser");
    assert!(has_text(&row, "Updating 42%") && has_text(&row, "159.0.8154.58.1"), "{row:?}");

    harness.app.apply(Msg::HelperInstalled(Helper::Browser, Ok("159.0.8154.58.1".into())));
    harness.frame();
    assert!(harness.app.helper_installs.is_empty());
    assert!(harness.all(Role::ProgressIndicator).is_empty());
    assert!(shows(&harness, "CloakBrowser 159.0.8154.58.1 is installed."));
}

#[test]
fn helpers_offer_an_install_but_leave_chosen_and_current_builds_alone() {
    fn missing(s: &mut App) {
        fixtures::settings_without_browser(s);
        s.helper_latest = Some(fixtures::settings_helper_updates_latest());
    }
    let mut harness = section(missing, "helpers");
    let row = helper_row(&mut harness, "browse-cloakbrowser");
    assert!(has_text(&row, "Not Installed") && has_text(&row, "159.0.8154.58.1 Available"), "{row:?}");
    click_key(&mut harness, "install-browser");
    assert_eq!(harness.app.helper_installs.get(&Helper::Browser), Some(&0.0));
    assert!(has_text(&helper_row(&mut harness, "browse-cloakbrowser"), "Installing 0%"));

    fn overridden(s: &mut App) {
        fixtures::settings_helper_overrides(s);
        s.helper_latest = Some(fixtures::settings_helper_updates_latest());
    }
    // Nothing is installed over a choice that stopped working.
    fn broken(s: &mut App) {
        overridden(s);
        let tools = s.tools.as_mut().unwrap();
        (tools.ffmpeg, tools.browser) = (None, None);
    }
    fn current(s: &mut App) {
        fixtures::settings(s);
        let mut latest = fixtures::settings_helper_updates_latest();
        latest.ffmpeg.as_mut().unwrap().version = "9.0".into();
        latest.browser.as_mut().unwrap().version = "145.0.7632.159.7".into();
        s.helper_latest = Some(latest);
    }
    // FFmpeg found on PATH is not Flacora's to update.
    fn on_path(s: &mut App) {
        fixtures::settings_helper_updates(s);
        s.tools.as_mut().unwrap().ffmpeg_managed = None;
    }
    for (name, scene, browser) in [("chosen", overridden as fn(&mut App), false), ("chosen and gone", broken, false), ("current", current, false), ("on PATH", on_path, true)] {
        let mut harness = section(scene, "helpers");
        let keys = keys(&mut harness);
        let offered = |key: &str| keys.iter().any(|(k, _)| k == key);
        assert!(!offered("update-ffmpeg") && !offered("install-ffmpeg"), "{name}");
        assert_eq!(offered("update-browser") || offered("install-browser"), browser, "{name}");
        assert!(offered("browse-ffmpeg") && offered("browse-cloakbrowser"), "{name}");
        for key in ["browse-ffmpeg", "browse-cloakbrowser"] {
            assert_eq!(has_text(&helper_row(&mut harness, key), "Unavailable"), name == "chosen and gone", "{name}: {key}");
        }
    }
}

#[test]
fn helpers_can_be_browsed_for_kept_and_reset() {
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("FFmpeg").join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let executable = |dir: &Path, name: &str| {
        let path = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&path, []).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    };
    executable(&bin, "ffmpeg");
    executable(&bin, "ffprobe");
    let browser = executable(root.path(), "chrome");

    let mut harness = section(fixtures::settings, "helpers");
    connect(&mut harness, &root.path().join("data"));
    assert!(!offers(&mut harness, "reset-helpers"));
    // Cancelling chooses nothing.
    click_key(&mut harness, "browse-ffmpeg");
    answer_dialog(&mut harness, &[]);
    assert_eq!(harness.app.settings.helpers, store::HelperPaths::default());

    // A folder is searched for its bin folder, too.
    click_key(&mut harness, "browse-ffmpeg");
    answer_dialog(&mut harness, &[root.path().join("FFmpeg")]);
    assert_eq!(harness.app.settings.helpers.ffmpeg_dir.as_ref(), Some(&bin));
    assert!(has_text(&helper_row(&mut harness, "browse-ffmpeg"), &bin.to_string_lossy()));
    assert_saved(&mut harness, "the FFmpeg folder");
    click_key(&mut harness, "browse-cloakbrowser");
    answer_dialog(&mut harness, std::slice::from_ref(&browser));
    assert_eq!(harness.app.settings.helpers.browser_executable.as_ref(), Some(&browser));
    assert!(has_text(&helper_row(&mut harness, "browse-cloakbrowser"), &browser.to_string_lossy()));
    assert_saved(&mut harness, "the browser");

    // A folder without FFmpeg says so and changes nothing.
    click_key(&mut harness, "browse-ffmpeg");
    answer_dialog(&mut harness, &[root.path().to_path_buf()]);
    assert_eq!(harness.app.settings.helpers.ffmpeg_dir.as_ref(), Some(&bin));
    assert!(harness.app.notice.is_some() && shows(&harness, "Choose a folder containing both"));

    // Without background work, as a reset looks for FFmpeg on PATH and runs it.
    harness.app.link = None;
    click_key(&mut harness, "reset-helpers");
    assert_eq!(harness.app.settings.helpers, store::HelperPaths::default());
    assert!(!offers(&mut harness, "reset-helpers"));
}

#[test]
fn long_sections_scroll_to_an_end_with_space_under_it() {
    fn everything(s: &mut App) {
        fixtures::lyrics_settings(s);
        s.settings.layout = Layout { filename: Filename::Custom, template: "{album}/{title}".into(), ..Default::default() };
        s.template_draft = crate::compat::TextEdit::new("{album}/{title}");
    }
    let bottom = MIN_WINDOW.1 - STATUS_BAR;
    let mut harness = section_at(everything, "downloads", MIN_WINDOW);
    let last = key_rect(&mut harness, "reset-download-settings");
    assert!(last.y + last.h > bottom, "the section is longer than the window: {last:?}");
    harness.scroll_at((900.0, 300.0), 0.0, 2000.0);
    harness.settle();
    let last = key_rect(&mut harness, "reset-download-settings");
    assert!((bottom - (last.y + last.h) - PAGE_PAD).abs() < 1.0, "ends at {} of {bottom}", last.y + last.h);
    // It can be used there, and the menu stayed.
    click_key(&mut harness, "reset-download-settings");
    assert!(harness.find(Role::Button, "Cancel").is_some());
    button(&mut harness, "Cancel");
    assert!(key_rect(&mut harness, "settings-nav-downloads").y > TOP_BAR);

    // Another section starts at its top.
    open(&mut harness, "storage");
    let keys = keys(&mut harness);
    let rect = |key: &str| keys.iter().find(|(k, _)| k == key).unwrap_or_else(|| panic!("no widget keyed {key}")).1;
    assert!(rect("clear-cover-cache").y > TOP_BAR && rect("settings-clear-history").y > rect("clear-cover-cache").y);
    assert!(!keys.iter().any(|(key, _)| key == "open-data"), "the data folder is not offered");
}

#[test]
fn every_section_fits_the_narrowest_window() {
    for (scene, id) in [
        (fixtures::finishing_settings as fn(&mut App), "downloads"),
        (fixtures::settings_matcha, "appearance"),
        (fixtures::settings_live_defaults, "defaults"),
        (fixtures::settings_helper_updates, "helpers"),
        (fixtures::settings_automation, "queue"),
        (fixtures::settings, "storage"),
        (fixtures::settings_update_available, "about"),
    ] {
        // As narrow as it gets, and high enough to show every row.
        let size = (MIN_WINDOW.0, 900.0);
        let mut harness = section_at(scene, id, size);
        let menu = key_rect(&mut harness, "settings-nav-about");
        let controls: Vec<_> = keys(&mut harness).into_iter().filter(|(_, rect)| rect.x > menu.x + menu.w && rect.y > TOP_BAR && rect.y < size.1 - STATUS_BAR).collect();
        assert!(!controls.is_empty(), "{id}");
        for (index, (key, rect)) in controls.iter().enumerate() {
            assert!(rect.x + rect.w <= MIN_WINDOW.0 - PAGE_PAD, "{key} is cut off: {rect:?}");
            for (other, at) in &controls[index + 1..] {
                assert!(!overlap(*rect, *at), "{key} {rect:?} covers {other} {at:?}");
            }
        }
        // No text runs under a control.
        for label in harness.all(Role::Label) {
            let text = label.rect();
            for (key, rect) in &controls {
                let inside = text.x >= rect.x && text.x + text.w <= rect.x + rect.w + 0.5;
                assert!(inside || !overlap(text, *rect), "{:?} {text:?} runs under {key} {rect:?}", label.name());
            }
        }
    }
}

#[test]
fn choices_that_need_it_explain_themselves() {
    let numbered = "Uses the file's track number when available.";
    let mut harness = section(fixtures::settings, "downloads");
    assert!(!shows(&harness, numbered));
    pick(&mut harness, "filename", "01.Artist - Title");
    assert!(shows(&harness, numbered));
    // The list still opens from its row.
    click_key(&mut harness, "filename");
    assert_eq!(options(&harness), Filename::ALL.map(Filename::label));
    harness.key(Key::Escape);

    open(&mut harness, "appearance");
    let gothic = "Gothic uses a dark palette in every mode.";
    assert!(!shows(&harness, gothic));
    click_key(&mut harness, "theme-preset-gothic");
    assert!(shows(&harness, gothic));
}

#[test]
fn a_default_extension_fits_beside_its_service_in_the_smallest_window() {
    let mut harness = section_at(fixtures::settings, "defaults", MIN_WINDOW);
    for (key, service) in [("default-qobuz", "Qobuz"), ("default-tidal", "Tidal"), ("default-amazon", "Amazon Music"), ("default-resolver", "Link Resolver")] {
        let (label, list) = (harness.get(Role::Label, service).rect(), key_rect(&mut harness, key));
        assert!(list.x >= label.x + label.w, "{service}: {label:?} {list:?}");
        assert!(list.x + list.w <= MIN_WINDOW.0 - PAGE_PAD, "{service} is cut off: {list:?}");
        if key != "default-resolver" {
            assert!((list.y + list.h / 2.0 - label.y - label.h / 2.0).abs() < 1.0, "{service}: {label:?} {list:?}");
        }
    }
}

#[test]
fn default_extension_lists_line_up_and_choose_a_link_resolver() {
    let mut harness = section(fixtures::settings, "defaults");
    let first = key_rect(&mut harness, "default-qobuz");
    for key in ["default-tidal", "default-deezer", "default-amazon", "default-resolver"] {
        let list = key_rect(&mut harness, key);
        assert!((list.x + list.w - first.x - first.w).abs() < 0.1, "{key}");
        assert_eq!((list.w, list.h), (first.w, first.h), "{key}");
    }
    assert!(options(&harness).is_empty(), "every list starts closed");
    assert!(shows(&harness, "For Spotify, Apple Music and YouTube links."));
    assert!(!offers(&mut harness, "reset-default-extensions"));

    click_key(&mut harness, "default-resolver");
    assert_eq!(options(&harness), ["Automatic", "Odesli", "Squigly"]);
    harness.click(Role::ListBoxOption, "Odesli");
    harness.advance(Duration::from_millis(500));
    assert!(options(&harness).is_empty());
    assert_eq!(harness.app.settings.preferred.get(RESOLVER_KEY).map(String::as_str), Some("odesli"));
    assert_eq!(chosen(&harness, "Link Resolver"), "Odesli");
    assert!(offers(&mut harness, "reset-default-extensions"));
    pick(&mut harness, "default-resolver", "Automatic");
    assert!(!harness.app.settings.preferred.contains_key(RESOLVER_KEY));
    assert!(!offers(&mut harness, "reset-default-extensions"));
}

#[test]
fn a_default_extension_list_closes_without_a_choice() {
    let mut harness = section(fixtures::settings_default_dropdown, "defaults");
    let kept = |harness: &Harness<App>| {
        assert_eq!(harness.app.settings.preferred.get("tidal").map(String::as_str), Some("nereus"));
        assert_eq!(chosen(harness, "Tidal"), "Nereus");
    };
    click_key(&mut harness, "default-tidal");
    assert!(!options(&harness).is_empty());
    harness.key(Key::Escape);
    harness.advance(Duration::from_millis(500));
    assert!(options(&harness).is_empty(), "Escape closes it");
    kept(&harness);

    click_key(&mut harness, "default-tidal");
    assert!(!options(&harness).is_empty());
    let outside = harness.get(Role::Label, "Tidal").center();
    harness.click_at(outside);
    harness.advance(Duration::from_millis(500));
    assert!(options(&harness).is_empty(), "so does a press beside it");
    kept(&harness);
    assert_eq!(harness.app.page, Page::Settings);
}

#[test]
fn default_extension_lists_follow_the_services_that_are_up() {
    let mut harness = section(fixtures::settings_live_defaults, "defaults");
    let preferred = |harness: &Harness<App>| harness.app.settings.preferred.get("tidal").cloned();
    pick(&mut harness, "default-tidal", "Athena");
    assert_eq!(preferred(&harness).as_deref(), Some("athena"));

    // Athena reports only Tidal as up.
    for key in ["default-qobuz", "default-deezer", "default-amazon"] {
        click_key(&mut harness, key);
        let listed = options(&harness);
        assert!(listed.len() > 1 && !listed.contains(&"Athena".to_owned()), "{key}: {listed:?}");
        harness.click(Role::ListBoxOption, "Automatic");
        harness.advance(Duration::from_millis(500));
    }

    // The open list follows a new status, and the choice comes back with the service.
    click_key(&mut harness, "default-tidal");
    for (check, services) in [(1, Vec::new()), (2, vec!["Tidal".to_owned()])] {
        harness.app.checking.insert("athena".into(), check);
        harness.app.apply(Msg::ExtensionStatus { id: "athena".into(), check, status: ExtensionStatus::Services(services) });
        harness.frame();
        assert_eq!(options(&harness).contains(&"Athena".to_owned()), check == 2);
        assert_eq!(chosen(&harness, "Tidal"), if check == 1 { "Automatic" } else { "Athena" });
        assert_eq!(preferred(&harness).as_deref(), Some("athena"));
    }
}

#[test]
fn default_extensions_stay_while_their_services_are_down() {
    let mut harness = section(fixtures::settings, "downloads");
    for id in ["apollo", "athena", "zeus"] {
        harness.app.extension_status.insert(id.into(), ExtensionStatus::Services(Vec::new()));
    }
    harness.frame();
    assert!(preview(&harness).ends_with("HUNTR_X - Golden.flac"));
    open(&mut harness, "defaults");
    click_key(&mut harness, "default-tidal");
    assert_eq!(options(&harness), ["Automatic", "Nereus"], "only extensions that are up are offered");
    harness.click(Role::ListBoxOption, "Nereus");
    harness.advance(Duration::from_millis(500));
    assert_eq!(harness.app.settings.preferred.get("tidal").map(String::as_str), Some("nereus"));

    // With none up the row stays and says so.
    harness.app.extension_status.insert("nereus".into(), ExtensionStatus::Services(Vec::new()));
    assert!(offers(&mut harness, "default-tidal"));
    assert!(shows(&harness, "No extension is available right now."));
    open(&mut harness, "helpers");
    key_center(&mut harness, "refresh-tools");
}

#[test]
fn resets_restore_only_their_section_and_go_once_nothing_is_changed() {
    let mut harness = section(fixtures::settings_customized, "downloads");
    let defaults = store::Settings::default();
    harness.app.settings.options.insert("nereus/quality".into(), "high".into());
    let mut expected = harness.app.settings.clone();
    let title = "Reset download settings?";

    click_key(&mut harness, "reset-download-settings");
    assert!(asks(&harness, title));
    assert_eq!(harness.app.settings, expected, "nothing changes before the answer");
    button(&mut harness, "Cancel");
    assert!(!asks(&harness, title));
    assert_eq!(harness.app.settings, expected);
    click_key(&mut harness, "reset-download-settings");
    harness.key(Key::Escape);
    harness.advance(Duration::from_millis(500));
    assert!(!asks(&harness, title));
    assert_eq!(harness.app.settings, expected);

    click_key(&mut harness, "reset-download-settings");
    button(&mut harness, "Reset to Default");
    expected.output = defaults.output;
    expected.layout = defaults.layout;
    expected.auto_tag = defaults.auto_tag;
    assert_eq!(harness.app.settings, expected);
    assert!(!asks(&harness, title));
    assert!(!offers(&mut harness, "reset-download-settings"));
    assert_eq!((chosen(&harness, "File Name"), chosen(&harness, "Folder Organization")), ("Keep Original".into(), "Single Folder".into()));

    open(&mut harness, "appearance");
    click_key(&mut harness, "reset-appearance");
    expected.theme_preset = defaults.theme_preset;
    expected.theme = defaults.theme;
    assert_eq!(harness.app.settings, expected);
    assert!(!offers(&mut harness, "reset-appearance"));

    open(&mut harness, "defaults");
    assert_eq!(chosen(&harness, "Qobuz"), "Zeus");
    click_key(&mut harness, "reset-default-extensions");
    expected.preferred.clear();
    assert_eq!(harness.app.settings, expected);
    assert!(!offers(&mut harness, "reset-default-extensions"));
    assert_eq!(chosen(&harness, "Qobuz"), "Automatic");

    open(&mut harness, "queue");
    click_key(&mut harness, "reset-queue");
    expected.max_concurrent_jobs = defaults.max_concurrent_jobs;
    assert_eq!(harness.app.settings, expected);
    assert!(!offers(&mut harness, "reset-queue"));
}

#[test]
fn every_change_of_a_section_offers_its_reset_and_is_taken_back() {
    type Change = fn(&mut store::Settings);
    let sections: [(&str, &str, &[Change]); 5] = [
        ("downloads", "reset-download-settings", &[
            |s| s.output = "C:/Music".into(),
            |s| s.layout.filename = Filename::TitleArtist,
            |s| s.layout.folders = Folders::Artist,
            |s| s.auto_tag = true,
            |s| s.lyrics.provider = Some("lrclib".into()),
            |s| s.lyrics.embed = true,
            |s| s.finishing.gain = crate::finishing::Gain::Track,
            |s| s.finishing.cover_side = Some(800),
        ]),
        ("appearance", "reset-appearance", &[|s| s.theme = Theme::Dark, |s| s.theme_preset = crate::preset::ThemePreset::Stone]),
        ("defaults", "reset-default-extensions", &[|s| _ = s.preferred.insert("tidal".into(), "nereus".into())]),
        ("helpers", "reset-helpers", &[|s| s.helpers.ffmpeg_dir = Some("C:/Tools".into()), |s| s.helpers.browser_executable = Some("C:/Tools/chrome.exe".into())]),
        ("queue", "reset-queue", &[
            |s| s.max_concurrent_jobs = 2,
            |s| s.resume_queue_on_start = true,
            |s| s.resolver_failover = false,
            |s| s.downloader_failover = true,
            |s| s.retry_limit = 5,
            |s| s.job_timeout_seconds = 60,
            |s| s.destination_services = vec!["qobuz".into()],
            |s| s.force_destination = true,
        ]),
    ];
    for (id, reset, changes) in sections {
        let mut harness = section(fixtures::settings, id);
        let mut defaults = store::Settings::default();
        defaults.options.insert("nereus/quality".into(), "high".into());
        for (index, change) in changes.iter().enumerate() {
            harness.app.settings = defaults.clone();
            assert!(!offers(&mut harness, reset), "{id}: nothing to reset");
            change(&mut harness.app.settings);
            assert!(offers(&mut harness, reset), "{id}: change {index} offers no reset");
            click_key(&mut harness, reset);
            if id == "downloads" {
                button(&mut harness, "Reset to Default");
            }
            assert!(harness.app.settings == defaults, "{id}: change {index} is not taken back");
        }
    }
}

#[test]
fn every_change_is_saved_at_once() {
    let root = tempfile::tempdir().unwrap();
    let mut harness = section(fixtures::lyrics_settings, "downloads");
    connect(&mut harness, root.path());
    for (list, option) in [
        ("filename", "Title - Artist"),
        ("folders", "Album Artist / Album"),
        ("auto-lyrics", "Musixmatch"),
        ("gain", crate::finishing::Gain::ALL[1].1),
        ("cover-side", crate::finishing::COVER_SIDES[1].1),
    ] {
        let before = harness.app.settings.clone();
        pick(&mut harness, list, option);
        assert!(harness.app.settings != before, "{list} changes nothing");
        assert_saved(&mut harness, list);
    }
    let press = |harness: &mut Harness<App>, key: &str| {
        let before = harness.app.settings.clone();
        click_key(harness, key);
        assert!(harness.app.settings != before, "{key} changes nothing");
        assert_saved(harness, key);
    };
    for key in ["disc-folders", "cover-file", "auto-tag", "embed-lyrics"] {
        press(&mut harness, key);
    }
    click_key(&mut harness, "change-output");
    answer_dialog(&mut harness, &[root.path().join("Music")]);
    assert_eq!(harness.app.settings.output, root.path().join("Music"));
    assert_saved(&mut harness, "the download folder");
    pick(&mut harness, "filename", "Custom Template");
    assert_saved(&mut harness, "the custom template");
    harness.app.template_draft = crate::compat::TextEdit::new("{artist}/{title}");
    harness.frame();
    press(&mut harness, "apply-template");
    click_key(&mut harness, "reset-download-settings");
    button(&mut harness, "Reset to Default");
    assert_saved(&mut harness, "the reset of Downloads");

    open(&mut harness, "appearance");
    for key in ["theme/segment2", "theme-preset-stone", "reset-appearance"] {
        press(&mut harness, key);
    }
    open(&mut harness, "defaults");
    pick(&mut harness, "default-tidal", "Nereus");
    assert_saved(&mut harness, "a default extension");
    press(&mut harness, "reset-default-extensions");

    open(&mut harness, "queue");
    pick(&mut harness, "resolved-destination", "Qobuz");
    assert_saved(&mut harness, "the service after resolving");
    for key in [
        "concurrent-jobs/segment2",
        "queue-startup",
        "destination-fallback-tidal",
        "force-destination",
        "resolver-failover",
        "downloader-failover",
        "retry-limit/segment4",
        "reset-queue",
    ] {
        press(&mut harness, key);
    }
}

#[test]
fn the_keyboard_goes_on_from_the_download_folder_after_a_reset() {
    let mut harness = section(fixtures::settings_customized, "downloads");
    click_key(&mut harness, "reset-download-settings");
    button(&mut harness, "Reset to Default");
    assert!(!offers(&mut harness, "reset-download-settings"));
    assert_eq!(harness.focused().and_then(|focused| focused.name().map(str::to_owned)).as_deref(), Some("Change…"));
}

#[test]
fn concurrent_downloads_and_the_cover_cache_have_controls() {
    let mut harness = section(fixtures::settings, "queue");
    assert_eq!(harness.app.settings.max_concurrent_jobs, 1);
    click_key(&mut harness, "concurrent-jobs/segment2");
    assert_eq!(harness.app.settings.max_concurrent_jobs, 3);

    open(&mut harness, "storage");
    click_key(&mut harness, "clear-cover-cache");
    assert!(harness.app.info.as_ref().is_some_and(|note| note.message.contains("cover artwork")));
    assert!(shows(&harness, "Cleaned unused cached cover artwork."), "a message says it is done");

    let tracks = harness.app.history.len();
    assert!(shows(&harness, &format!("{tracks} tracks in the Library.")));
    click_key(&mut harness, "settings-clear-history");
    assert!(harness.app.history.is_empty() && !offers(&mut harness, "settings-clear-history"));
    button(&mut harness, "Undo");
    assert_eq!(harness.app.history.len(), tracks);
}

#[test]
fn alternative_services_keep_the_order_of_the_clicks() {
    let mut harness = section(fixtures::settings_automation, "queue");
    let named = |harness: &Harness<App>, name: &str| harness.find(Role::Button, name).is_some();
    assert_eq!(chosen(&harness, "Service After Resolving"), "Qobuz");
    assert!(named(&harness, "1. Qobuz") && named(&harness, "2. Tidal") && named(&harness, "3. Deezer"));
    assert!(!offers(&mut harness, "destination-fallback-qobuz"), "the chosen service is not an alternative");
    click_key(&mut harness, "destination-fallback-deezer");
    assert_eq!(harness.app.settings.destination_services, ["qobuz", "tidal"]);
    assert!(named(&harness, "Deezer"));
    click_key(&mut harness, "destination-fallback-amazon");
    assert_eq!(harness.app.settings.destination_services, ["qobuz", "tidal", "amazon"]);
    assert!(named(&harness, "3. Amazon Music"));

    click_key(&mut harness, "downloader-failover");
    assert!(!harness.app.settings.downloader_failover && !is_on(&harness, "Try Another Downloader"));
    click_key(&mut harness, "force-destination");
    assert!(!harness.app.settings.force_destination && !is_on(&harness, "Resolve All Links to Selected Service"));
}

#[test]
fn the_exit_and_cleanup_dialogs_keep_the_users_decisions() {
    let mut harness = self::harness(fixtures::queue_close);
    harness.advance(Duration::from_millis(500));
    assert!(harness.find(Role::Button, "Save and Exit").is_some());
    button(&mut harness, "Keep App Open");
    assert!(harness.app.confirm_action.is_none());
    assert_eq!(harness.app.jobs.len(), 5, "the queue stays as it was");

    let mut harness = self::harness(fixtures::queue_cleanup);
    harness.advance(Duration::from_millis(500));
    button(&mut harness, "Keep Jobs");
    assert!(harness.app.confirm_action.is_none());
    assert_eq!(harness.app.jobs.len(), 5);

    let mut harness = self::harness(fixtures::queue_cleanup);
    harness.advance(Duration::from_millis(500));
    button(&mut harness, "Remove Jobs");
    assert!(harness.app.confirm_action.is_none());
    assert_eq!(harness.app.jobs.len(), 4);
    button(&mut harness, "Undo");
    assert_eq!(harness.app.jobs.len(), 5, "Undo brings the removed job back");
}
