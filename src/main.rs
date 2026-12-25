//! Flacora: a CPUI desktop app for music downloaders that install as extensions.
//! `cargo run` opens the window; `-- --snap out.png --scene queue` renders a scene without a
//! window (`--list-scenes` lists them). Scenes show fixed data; set `FLACORA_HEADLESS_LIVE=1`
//! to load locally installed extensions instead. `--script script.json` drives the app from
//! timed input events (see `script.rs`); `--list-keys` prints the keys a scene's widgets answer to.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod automation;
mod catalog;
mod compat;
mod extensions;
mod extension_updates;
mod management;
mod finishing;
mod fixtures;
mod flac_checker;
mod helpers;
mod jobs;
mod library;
mod lyrics;
mod migration;
mod output;
mod player;
mod preset;
mod protocol;
mod queue;
mod recovery;
mod resume;
mod runner;
mod script;
mod services;
mod store;
mod track_links;
mod ui;
mod updates;
mod workflow;
mod destination;
mod window_state;


use app::App;
use cpui::{FontSet, FontSpec, Options};
use std::sync::atomic::{AtomicBool, Ordering};

/// Flacora's icon (1024 px PNG): the window and taskbar icon and the top bar logo.
pub const LOGO: &[u8] = include_bytes!("../assets/appicon.png");
/// Figtree, the interface font (variable weight).
pub const FIGTREE: &[u8] = include_bytes!("../assets/fonts/Figtree.ttf");

static HEADLESS: AtomicBool = AtomicBool::new(false);

static SCRIPTED: AtomicBool = AtomicBool::new(false);

/// True while rendering scenes without a window.
pub fn headless() -> bool {
    HEADLESS.load(Ordering::Relaxed)
}

/// True while a `--script` drives the app, which answers file dialogs and drags files itself.
pub fn scripted() -> bool {
    SCRIPTED.load(Ordering::Relaxed)
}

type Scene = (&'static str, fn(&mut App));

const SCENES: &[Scene] = &[
            ("home", fixtures::home),
            ("qobuz-downloaders", fixtures::qobuz_downloaders),
            ("downloads-batch-input", fixtures::downloads_batch_input),
            ("queue", fixtures::queue),
            ("queue-schedule", fixtures::queue_schedule),
            ("queue-alternatives", fixtures::queue_alternatives),
            ("queue-long-log", fixtures::queue_long_log),
            ("queue-actions", fixtures::queue_actions),
            ("queue-cancel-confirmation", fixtures::queue_cancel_confirmation),
            ("queue-indeterminate", fixtures::queue_indeterminate),
            ("downloader-names", fixtures::downloader_names),
            ("queue-recovered", fixtures::queue_recovered),
            ("queue-recovery-error", fixtures::queue_recovery_error),
            ("queue-retrying", fixtures::queue_retrying),
            ("queue-save-recovery", fixtures::queue_save_recovery),
            ("queue-close", fixtures::queue_close),
            ("queue-cleanup", fixtures::queue_cleanup),
            ("settings-automation", fixtures::settings_automation),
            ("choose", fixtures::choose),
            ("choose-ambiguous", fixtures::choose_ambiguous),
            ("downloads-batch-policy", fixtures::downloads_batch_policy),
            ("resolvers", fixtures::resolvers),
            ("light", fixtures::light),
            ("missing", fixtures::missing),
            ("spotify", fixtures::spotify),
            ("fresh", fixtures::fresh),
            ("library", fixtures::library),
            ("library-row-menu", fixtures::library_row_menu),
            ("library-scanning", fixtures::library_scanning),
            ("library-albums", fixtures::library_albums),
            ("library-upgrade", fixtures::library_upgrade),
            ("library-hires", fixtures::library_hires),
            ("library-grid", fixtures::library_grid),
            ("mini-player", fixtures::mini_player),
            ("full-player", fixtures::full_player),
            ("mini-player-queue", fixtures::mini_player_queue),
            ("full-player-light", fixtures::full_player_light),
            ("full-player-plain", fixtures::full_player_plain),
            ("full-player-no-lyrics", fixtures::full_player_no_lyrics),
            ("tag-editor",fixtures::tag_editor),
            ("batch-tag-editor",fixtures::batch_tag_editor),
            ("art-editor",fixtures::art_editor),
            ("gain-editor",fixtures::gain_editor),
            ("library-local-lyrics", fixtures::library_local_lyrics),
            ("library-search", fixtures::library_search),
            ("library-sources", fixtures::library_sources),
            ("library-single", fixtures::library_single),
            ("library-overflow", fixtures::library_overflow),
            ("library-batch", fixtures::library_batch),
            ("lookup-picker", fixtures::lookup_picker),
            ("library-outdated-metadata", fixtures::library_outdated_metadata),
            ("catalog", fixtures::catalog_results),
            ("catalog-platforms", fixtures::catalog_platforms),
            ("catalog-collection", fixtures::catalog_collection),
            ("catalog-saved", fixtures::catalog_saved),
            ("catalog-feed", fixtures::catalog_feed),
            ("catalog-spotify-feed", fixtures::catalog_spotify_feed),
            ("catalog-idle", fixtures::catalog_idle),
            ("catalog-loading-home", fixtures::catalog_loading_home),
            ("catalog-loading-search", fixtures::catalog_loading_search),
            ("catalog-loading-link", fixtures::catalog_loading_link),
            ("catalog-resolver-sources", fixtures::catalog_with_resolver_sources),
            ("catalog-batch", fixtures::catalog_batch),
            ("catalog-empty", fixtures::catalog_empty),
            ("catalog-link", fixtures::catalog_link),
            ("catalog-overflow", fixtures::catalog_overflow),
            ("catalog-missing-extension", fixtures::catalog_missing_extension),
            ("library-lookup-details", fixtures::library_lookup_details),
            ("library-lookup-status", fixtures::library_lookup_status),
            ("extensions", fixtures::extensions_page),
            ("extension-identity-migration", fixtures::extension_identity_migration),
            ("required-extension-updates", fixtures::required_extension_updates_list),
            ("downloads-required-extension-updates", fixtures::required_extension_updates),
            ("extension-badges", fixtures::extension_badges),
            ("extension-lyrics", fixtures::extension_lyrics),
            ("extension-metadata-badges", fixtures::extension_metadata_badges),
            ("extension-status", fixtures::extension_status),
            ("extension-offline-order", fixtures::extension_offline_order),
            ("extension-offline-details", fixtures::extension_offline_details),
            ("extension-options", fixtures::extension_options),
            ("extension-details",fixtures::extension_details),
            ("cover-art-size", fixtures::cover_art_size),
            ("extension-updates", fixtures::extension_updates_available),
            ("extension-updates-light", fixtures::extension_updates_light),
            ("extension-updates-current", fixtures::extension_updates_current),
            ("extension-updates-failed", fixtures::extension_updates_failed),
            ("extension-updates-checking", fixtures::extension_updates_checking),
            ("extensions-empty", fixtures::extensions_empty),
            ("extensions-remove-confirmation", fixtures::extensions_remove_confirmation),
            ("extensions-drop", fixtures::extensions_dropping),
            ("extensions-installing", fixtures::extensions_installing),
            ("imported", fixtures::imported),
            ("notifications", fixtures::notifications),
            ("settings", fixtures::settings),
            ("settings-default-dropdown", fixtures::settings_default_dropdown),
            ("settings-live-defaults", fixtures::settings_live_defaults),
            ("settings-customized", fixtures::settings_customized),
            ("settings-reset-downloads", fixtures::settings_reset_downloads),
            ("settings-matcha", fixtures::settings_matcha),
            ("settings-update-available", fixtures::settings_update_available),
            ("output-settings", fixtures::output_settings),
            ("settings-numbered-output", fixtures::numbered_output_settings),
            ("settings-template", fixtures::template_settings),
            ("settings-auto-tag-available", fixtures::auto_tag_available_settings),
            ("settings-finishing", fixtures::finishing_settings),
            ("settings-auto-tag", fixtures::auto_tag_settings),
            ("settings-lyrics", fixtures::lyrics_settings),
            ("settings-without-ffmpeg", fixtures::settings_without_ffmpeg),
            ("settings-without-browser", fixtures::settings_without_browser),
            ("settings-helper-overrides", fixtures::settings_helper_overrides),
            ("settings-helper-updates", fixtures::settings_helper_updates),
            ("settings-helper-updating", fixtures::settings_helper_updating),
            ("flac-checker", fixtures::flac_checker_empty),
            ("flac-checker-dragging", fixtures::flac_checker_dragging),
            ("flac-checker-results", fixtures::flac_checker_results),
            ("verifier-single-spectrum", fixtures::flac_checker_single_spectrum),
            ("verifier-options", fixtures::flac_checker_options),
            ("verifier-detail", fixtures::flac_checker_detail),
            ("loading", fixtures::loading),
            ("update-available", fixtures::update_available),
            ("update-checking", fixtures::update_checking),
            ("update-current", fixtures::update_current),
            ("update-failed", fixtures::update_failed),
            ("queue-low-space", fixtures::queue_low_space),
            ("queue-finished", fixtures::queue_finished),
            ("queue-cancelled", fixtures::queue_cancelled),
            ("queue-removed", fixtures::queue_removed),
            ("extension-remove-confirmation", fixtures::extension_remove_confirmation),
            ("extensions-checking", fixtures::extensions_checking),
            ("extensions-removing", fixtures::extensions_removing),
            ("extensions-remove-blocked", fixtures::extensions_remove_blocked),
            ("extensions-restore", fixtures::extensions_restore),
            ("library-empty", fixtures::library_empty),
            ("library-no-match", fixtures::library_no_match),
            ("library-missing", fixtures::library_missing),
            ("library-removed", fixtures::library_removed),
            ("library-loading", fixtures::library_loading),
            ("library-unavailable", fixtures::library_unavailable),
            ("catalog-error", fixtures::catalog_error),
            ("catalog-update-required", fixtures::catalog_update_required),
            ("verifier-checking", fixtures::verifier_checking),
            ("verifier-building", fixtures::verifier_building),
            ("verifier-failed", fixtures::verifier_failed),
            ("playback-failed", fixtures::playback_failed),
        ];

fn fonts() -> FontSet {
    let mut fonts = FontSet::default();
    fonts.ui = vec![FontSpec::Bytes(FIGTREE)];
    fonts
}

fn options() -> Options {
    let (w, h) = ui::theme::MIN_WINDOW;
    // The size the user left the window at, else the default.
    let kept = window_state::WindowState::load(&store::Paths::detect());
    let (width, height) = kept.map_or(window_state::DEFAULT, |kept| (kept.width, kept.height));
    let mut options = Options::new("Flacora")
        .size(width, height)
        .maximized(kept.is_some_and(|kept| kept.maximized))
        .min_size(w, h)
        .centered()
        .app_id("flacora")
        .font(FontSpec::Bytes(FIGTREE))
        .keymap(ui::keymap());
    if let Ok(icon) = cpui::Bitmap::from_png(LOGO) {
        options = options.icon(icon);
    }
    if cfg!(target_os = "macos") {
        options.integrated_title_bar(true)
    } else {
        options.decorations(false)
    }
}

/// Renders `scene` into a PNG without opening a window.
fn snap(scene: &str, out: &str, size: (f32, f32), scale: f32, theme: Option<store::Theme>) -> Result<(), String> {
    let Some((_, setup)) = SCENES.iter().find(|(name, _)| *name == scene) else {
        return Err(format!("unknown scene {scene}; see --list-scenes"));
    };
    HEADLESS.store(true, Ordering::Relaxed);
    let mut app = App::default();
    setup(&mut app);
    if let Some(theme) = theme {
        app.settings.theme = theme;
    }
    let mut target = cpui::Offscreen::with_fonts(size.0, size.1, scale, &fonts()).map_err(|e| e.to_string())?;
    let mut ctx = cpui::Context::new(cpui::Theme::dark());
    ctx.set_system_dark(true);
    ctx.set_keymap(ui::keymap());
    // Animations run on the wall clock: draw for a moment so dialogs finish fading in.
    let started = std::time::Instant::now();
    while started.elapsed() < std::time::Duration::from_millis(450) {
        ctx.frame(&mut target, &mut app);
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
    target.invalidate();
    ctx.frame(&mut target, &mut app);
    save_png(target.snapshot(), std::path::Path::new(out))
}

/// Writes a frame as a PNG.
pub fn save_png(snapshot: &cpui::Snapshot, out: &std::path::Path) -> Result<(), String> {
    let mut rgba = Vec::with_capacity(snapshot.pixels.len() * 4);
    for px in &snapshot.pixels {
        rgba.extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8, (px >> 24) as u8]);
    }
    image::save_buffer(out, &rgba, snapshot.width, snapshot.height, image::ExtendedColorType::Rgba8).map_err(|e| format!("{}: {e}", out.display()))
}

fn fail(error: String) -> ! {
    eprintln!("{error}");
    std::process::exit(1);
}

/// What the app can be started with, and whether a value follows. Without any it opens its window.
const FLAGS: &[(&str, &str)] = &[
    ("--list-scenes", ""),
    ("--list-keys", ""),
    ("--scene", " <name>"),
    ("--snap", " <out.png>"),
    ("--size", " <width>x<height>"),
    ("--theme", " light|dark"),
    ("--scale", " <factor>"),
    ("--script", " <script.json>"),
    ("--marks", " <folder>"),
    ("--at", " mark:<name>"),
    ("--speed", " <factor>"),
];

/// The first argument that is not one of [`FLAGS`], where one is due.
fn unknown_flag(args: &[String]) -> Option<&str> {
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match FLAGS.iter().find(|(flag, _)| flag == arg) {
            Some((_, "")) => {}
            Some(_) => {
                args.next();
            }
            None if arg.starts_with("--") => return Some(arg),
            None => {}
        }
    }
    None
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // A mistyped option must not open the app on the user's own data.
    let flags: Vec<String> = FLAGS.iter().map(|(flag, value)| format!("  {flag}{value}")).collect();
    let usage = format!("Options for headless runs:\n{}", flags.join("\n"));
    if let Some(flag) = unknown_flag(&args) {
        if flag != "--help" {
            fail(format!("unknown option {flag}\n{usage}"));
        }
        println!("{usage}");
        return;
    }
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    if args.iter().any(|a| a == "--list-scenes") {
        for (name, _) in SCENES {
            println!("{name}");
        }
        return;
    }
    let size = value("--size")
        .and_then(|s| s.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))))
        .unwrap_or((1180.0, 760.0));
    let theme = value("--theme").map(|name| match name.as_str() {
        "light" => store::Theme::Light,
        "dark" => store::Theme::Dark,
        _ => fail(format!("unknown theme {name}\n{usage}")),
    });
    let scale = value("--scale").and_then(|s| s.parse().ok()).unwrap_or(1.0);
    if let Some(path) = value("--script") {
        HEADLESS.store(true, Ordering::Relaxed);
        SCRIPTED.store(true, Ordering::Relaxed);
        let options = script::Options {
            script: path.into(),
            snap: value("--snap").map(Into::into),
            marks: value("--marks").map(Into::into),
            at: value("--at"),
            size,
            scale,
            theme,
            scene: value("--scene"),
            speed: value("--speed").and_then(|s| s.parse().ok()).unwrap_or(4.0),
        };
        if let Err(error) = script::run(options, fonts(), ui::keymap(), SCENES) {
            fail(error);
        }
        // Extension processes still running are left to stop with the process.
        std::process::exit(0);
    }
    if args.iter().any(|a| a == "--list-keys") {
        HEADLESS.store(true, Ordering::Relaxed);
        let scene = value("--scene").unwrap_or_else(|| "home".into());
        let Some((_, setup)) = SCENES.iter().find(|(name, _)| *name == scene) else { fail(format!("unknown scene {scene}; see --list-scenes")) };
        let mut app = App::default();
        setup(&mut app);
        script::list_keys(app, size, fonts(), ui::keymap());
        return;
    }
    if let Some(out) = value("--snap") {
        let scene = value("--scene").unwrap_or_else(|| "home".into());
        if let Err(error) = snap(&scene, &out, size, scale, theme) {
            fail(error);
        }
        return;
    }
    // macOS may pass its own process number.
    if args.iter().any(|arg| !arg.starts_with("-psn_")) {
        fail(format!("nothing to do with {}\n{usage}", args.join(" ")));
    }
    if let Err(error) = cpui::run(options(), App::default()) {
        eprintln!("Flacora could not start: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_options_start_anything() {
        let unknown = |line: &str| unknown_flag(&line.split_whitespace().map(str::to_owned).collect::<Vec<_>>()).map(str::to_owned);
        assert_eq!(unknown(""), None);
        assert_eq!(unknown("--snap out.png --scene queue --size 1024x600"), None);
        assert_eq!(unknown("--list-keys --scene --odd-name"), None, "a value may look like an option");
        assert_eq!(unknown("--help").as_deref(), Some("--help"));
        assert_eq!(unknown("--scene queue --snapp out.png").as_deref(), Some("--snapp"));
    }
}
