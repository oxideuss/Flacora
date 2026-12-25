//! The window in Winc's layout: a frame with a top bar, a sidebar island and a page island side
//! by side, and a status bar along the bottom. Pages live in their own modules.

mod catalog;
mod checker;
pub mod chrome;
mod downloads;
mod extensions;
pub mod icons;
pub mod kit;
mod library;
mod settings;
pub mod theme;
mod now_playing;
mod traffic_lights;

use crate::app::{App, ConfirmAction, NotificationKind, Page, Step};
use crate::compat::{self, DialogKind, Effect, FileDialogOptions, Tx};
use crate::jobs::Status;
use crate::store;
use cpui::{Appearance, FileDialog, FileDialogOutcome, Keymap, Place, Ui};
use icons::Lucide;
use kit::{As, Tone, Variant, pal};
use std::collections::BTreeMap;
use std::time::Duration;
use theme::Palette;

cpui::actions! {
    /// Window-wide commands and their keys.
    pub enum Command {
        Downloads = "downloads",
        Catalog = "catalog",
        Library = "library",
        Extensions = "extensions",
        Settings = "settings",
        Verifier = "verifier",
        PasteLink = "paste-link",
        Search = "search",
        Undo = "undo",
        Back = "back",
        Next = "next",
        Dismiss = "dismiss",
    }
}

pub fn keymap() -> Keymap {
    Keymap::new()
        .bind("mod-1", Command::Downloads)
        .bind("mod-2", Command::Catalog)
        .bind("mod-3", Command::Library)
        .bind("mod-4", Command::Extensions)
        .bind("mod-5", Command::Settings)
        .bind("mod-6", Command::Verifier)
        .bind("mod-l", Command::PasteLink)
        .bind("mod-f", Command::Search)
        .bind("mod-z", Command::Undo)
        .bind("alt-left", Command::Back)
        .bind("alt-right", Command::Next)
        .bind("escape", Command::Dismiss)
}

struct Project {
    id: &'static str,
    name: &'static str,
    website: &'static str,
    status: &'static str,
    logo: &'static [u8],
}

const PROJECTS: [Project; 2] = [
    Project {
        id: "spotbye",
        name: "SpotBye",
        website: "https://spotbye.vip/",
        status: "https://status.spotbye.vip/",
        logo: include_bytes!("../../assets/projects/spotbye.svg"),
    },
    Project {
        id: "stream-hoarder",
        name: "Stream Hoarder",
        website: "https://streamhoarder.app/",
        status: "https://status.streamhoarder.app/",
        logo: include_bytes!("../../assets/projects/stream-hoarder.svg"),
    },
];

pub fn project_logos(cache: &compat::ImageCache) -> [compat::Image; 2] {
    PROJECTS.map(|project| cache.svg(project.logo, 18.0, 3.0))
}

/// Interface state that the application logic never reads.
#[derive(Default)]
pub struct Shell {
    started: bool,
    themes: Option<(crate::preset::ThemePreset, store::Theme)>,
    dialogs: Vec<(u64, Pending)>,
    next_dialog: u64,
    /// The jobs of the last frame, and whether each had failed.
    failed: BTreeMap<u64, bool>,
    /// The time of the first frame, for the logic's clock.
    epoch: Option<std::time::Instant>,
    /// The window's size, kept for the next launch; not in headless runs.
    window: Option<crate::window_state::Memory>,
}

enum Pending {
    One(compat::DialogCallback),
    Many(compat::FilesCallback),
}

thread_local! {
    /// Answers a `--script` or a test gives to file dialogs, oldest first: chosen paths, or `None` to cancel.
    static SCRIPTED_DIALOGS: std::cell::RefCell<Vec<Option<Vec<std::path::PathBuf>>>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Answers the oldest open file dialog in a `--script` run, where no system dialog shows.
pub fn answer_file_dialog(paths: Option<Vec<std::path::PathBuf>>) {
    SCRIPTED_DIALOGS.with(|d| d.borrow_mut().push(paths));
}

/// Whether file dialogs are answered by [`answer_file_dialog`] and none is shown.
fn answers_dialogs() -> bool {
    crate::scripted() || cfg!(test)
}

/// Whether a file dialog waits for an answer.
pub fn file_dialog_open(s: &App) -> bool {
    !s.shell.dialogs.is_empty()
}

impl cpui::App for App {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        frame(self, ui);
    }

    fn close_requested(&mut self, _window: cpui::Window) -> bool {
        close_request(self)
    }
}

/// Whether the window may close now; otherwise asks first.
pub fn close_request(s: &mut App) -> bool {
    if s.active_jobs() > 0 || s.queue_error.is_some() || !s.pending_writes.is_empty() || s.is_finishing() {
        s.confirm_action = Some(ConfirmAction::Exit);
        false
    } else if s.link.is_some() && let Err(error) = s.save_queue_before_exit() {
        s.queue_error = Some(error);
        s.confirm_action = Some(ConfirmAction::Exit);
        false
    } else {
        if let Some(memory) = &mut s.shell.window {
            memory.flush(&s.paths);
        }
        true
    }
}

fn clock(s: &mut App) -> f64 {
    s.shell.epoch.get_or_insert_with(std::time::Instant::now).elapsed().as_secs_f64()
}

fn frame(s: &mut App, ui: &mut Ui<'_>) {
    if !s.shell.started {
        s.shell.started = true;
        let waker = compat::waker(ui.waker());
        s.images(waker.clone());
        s.waker = Some(waker.clone());
        // Tests stay offline even where the variable is set for a scripted run.
        if !crate::headless() || !cfg!(test) && std::env::var("FLACORA_HEADLESS_LIVE").is_ok_and(|v| v == "1") {
            s.connect(waker);
        }
    }
    if !crate::headless() {
        let memory = s.shell.window.get_or_insert_with(|| {
            crate::window_state::Memory::new(crate::window_state::WindowState::load(&s.paths))
        });
        let now = std::time::Instant::now();
        if let Some(wait) = memory.track(&s.paths, ui.window_size(), ui.window_maximized(), now) {
            ui.request_repaint_after(wait);
        }
    }
    let now = clock(s);
    let mut tx = Tx::new();

    finish_dialogs(s, ui, &mut tx);
    s.drain_with(now, &mut tx);
    s.flac_checker.poll();
    s.poll_player(now, &mut tx);
    s.poll_workflow(now, &mut tx);
    s.poll_lookups();
    s.poll_finishing();
    // A drag is saved once, as it ends.
    if s.volume_unsaved && !ui.input().down {
        s.volume_unsaved = false;
        s.save_settings();
    }
    s.poll_automation(now, &mut tx);
    s.tick_notifications(now, &mut tx);

    apply_theme(s, ui);
    let palette = Palette::new(s.settings.theme_preset, ui.theme().is_dark());
    kit::set_palette(palette);

    commands(s, ui, &mut tx);
    files(s, ui);
    s.record_place();

    ui.column().fill().bg(palette.frame).children(|ui| {
        top_bar(s, ui);
        if s.player_full && s.player.is_some() {
            ui.row().fill().px(theme::ISLAND_GAP).children(|ui| {
                ui.stack().fill().children(|ui| {
                    ui.column().fill().bg(palette.card).rounded(theme::RADIUS_ISLAND).overflow_hidden().children(|ui| now_playing::view(s, ui));
                    toasts(s, ui);
                });
            });
        } else {
            ui.row().fill().px(theme::ISLAND_GAP).gap(theme::ISLAND_GAP).children(|ui| {
                sidebar(s, ui, &mut tx);
                main_island(s, ui, &mut tx);
            });
        }
        status_bar(s, ui, &mut tx);
    });
    // An empty Verifier or Extensions page has its own place to drop files.
    if s.page == Page::FlacChecker {
        if s.flac_drop_over && !s.flac_checker.entries.is_empty() {
            drop_overlay(ui, icons::FILE_UP, checker::DROP, "FLAC Files");
        }
    } else if s.drop_over && !(s.loaded && s.installed.is_empty()) {
        drop_overlay(ui, icons::PACKAGE_PLUS, "Drop to Install", &format!("Flacora Extension Packages (.{})", store::PACKAGE));
    }
    exit_dialog(s, ui, &mut tx);

    apply(s, ui, tx, now);
    announce(s, ui);
    kit::end_frame(ui);
}

/// Has screen readers say new notices, and the downloads that failed since the last frame.
fn announce(s: &mut App, ui: &mut Ui<'_>) {
    for (urgent, text) in std::mem::take(&mut s.unsaid) {
        kit::say(ui, urgent, &text);
    }
    let failed: BTreeMap<u64, bool> = s.jobs.iter().map(|job| (job.id, matches!(job.status, Status::Failed(_)))).collect();
    for job in &s.jobs {
        if let Status::Failed(error) = &job.status
            && s.shell.failed.get(&job.id) == Some(&false)
        {
            let title = job.title.as_deref().unwrap_or("A download");
            kit::say(ui, true, &format!("{title} failed. {error}"));
        }
    }
    s.shell.failed = failed;
}

fn apply_theme(s: &mut App, ui: &mut Ui<'_>) {
    let key = (s.settings.theme_preset, s.settings.theme);
    if s.shell.themes == Some(key) {
        return;
    }
    s.shell.themes = Some(key);
    let preset = s.settings.theme_preset;
    ui.set_themes(Palette::new(preset, false).theme(), Palette::new(preset, true).theme());
    ui.set_appearance(match s.settings.theme {
        store::Theme::System => Appearance::System,
        store::Theme::Light => Appearance::Light,
        store::Theme::Dark => Appearance::Dark,
    });
}

/// Applies what the frame's actions asked for.
fn apply(s: &mut App, ui: &mut Ui<'_>, tx: Tx, now: f64) {
    for effect in tx.effects {
        match effect {
            Effect::Dialog(kind, options, done) => {
                let id = s.shell.next_dialog;
                s.shell.next_dialog += 1;
                if !answers_dialogs() {
                    ui.show_file_dialog(("file", id), dialog(kind, &options));
                }
                s.shell.dialogs.push((id, Pending::One(done)));
            }
            Effect::Files(options, done) => {
                let id = s.shell.next_dialog;
                s.shell.next_dialog += 1;
                if !answers_dialogs() {
                    ui.show_file_dialog(("file", id), dialog(DialogKind::OpenFiles, &options));
                }
                s.shell.dialogs.push((id, Pending::Many(done)));
            }
            Effect::Focus(key) => kit::request_focus(key),
            Effect::CloseWindow => ui.quit(),
        }
    }
    if let Some(at) = tx.wake {
        ui.request_repaint_after(Duration::from_secs_f64((at - now).clamp(0.0, 3600.0)));
    }
    if s.active_jobs() > 0 || s.importing > 0 || s.scanning || s.catalog.busy() {
        // Keep progress, spinners and elapsed times moving.
        ui.request_repaint_after(Duration::from_millis(500));
    }
}

fn dialog(kind: DialogKind, options: &FileDialogOptions) -> FileDialog {
    let mut dialog = match kind {
        DialogKind::OpenFile => FileDialog::open_file(),
        DialogKind::OpenFiles => FileDialog::open_files(),
        DialogKind::OpenFolder => FileDialog::open_folder(),
        DialogKind::SaveFile => FileDialog::save_file(),
    };
    if !options.title.is_empty() {
        dialog = dialog.title(options.title.clone());
    }
    if let Some(directory) = &options.directory {
        dialog = dialog.directory(directory.clone());
    }
    if let Some(name) = &options.file_name {
        dialog = dialog.file_name(name.clone());
    }
    for (name, extensions) in &options.filters {
        let extensions: Vec<&str> = extensions.iter().map(String::as_str).collect();
        dialog = dialog.filter(name.clone(), &extensions);
    }
    dialog
}

fn finish_dialogs(s: &mut App, ui: &mut Ui<'_>, tx: &mut Tx) {
    let mut finished = Vec::new();
    if answers_dialogs() && !s.shell.dialogs.is_empty() {
        let answer = SCRIPTED_DIALOGS.with(|d| {
            let mut d = d.borrow_mut();
            (!d.is_empty()).then(|| d.remove(0))
        });
        if let Some(answer) = answer {
            finished.push((0, Ok(answer.unwrap_or_default())));
        }
    }
    for (i, (id, _)) in s.shell.dialogs.iter().enumerate().filter(|_| !answers_dialogs()) {
        let outcome = match ui.file_dialog_outcome(("file", *id)) {
            Some(FileDialogOutcome::Chosen(paths)) => Some(Ok(paths.to_vec())),
            Some(FileDialogOutcome::Cancelled) => Some(Ok(Vec::new())),
            Some(_) => Some(Err("The system file dialog is unavailable.".to_owned())),
            None => None,
        };
        if let Some(outcome) = outcome {
            finished.push((i, outcome));
        }
    }
    for (i, outcome) in finished.into_iter().rev() {
        let (_, pending) = s.shell.dialogs.remove(i);
        match pending {
            Pending::One(done) => done(s, outcome.map(|paths| paths.into_iter().next()), tx),
            Pending::Many(done) => {
                let files = outcome.unwrap_or_else(|error| {
                    s.error(error);
                    Vec::new()
                });
                if files.is_empty() {
                    s.browsing_packages = false;
                } else {
                    done(s, files);
                }
            }
        }
    }
}

fn go(s: &mut App, page: Page) {
    match page {
        Page::Catalog => {
            s.catalog.shelf.open = false;
            s.show_catalog();
        }
        Page::Settings => s.show_settings(),
        _ => {
            s.page = page;
            s.dismiss_page_overlays();
            if page == Page::Library {
                s.refresh_library_files();
            }
        }
    }
}

fn commands(s: &mut App, ui: &mut Ui<'_>, tx: &mut Tx) {
    for (command, page) in [
        (Command::Downloads, Page::Downloads),
        (Command::Catalog, Page::Catalog),
        (Command::Library, Page::Library),
        (Command::Extensions, Page::Extensions),
        (Command::Settings, Page::Settings),
        (Command::Verifier, Page::FlacChecker),
    ] {
        if ui.action(command) {
            go(s, page);
        }
    }
    if ui.action(Command::PasteLink) {
        s.player_full = false;
        go(s, Page::Downloads);
        tx.focus_when_shown("url", false);
    }
    if ui.action(Command::Search) {
        s.dismiss_page_overlays();
        // What covers the search.
        s.player_full = false;
        s.catalog.shelf.open = false;
        if s.page == Page::Library && !s.history.is_empty() {
            tx.focus_when_shown("search", false);
        } else if s.catalog_providers().next().is_some() {
            s.page = Page::Catalog;
            s.load_catalog_home_if_idle();
            tx.focus_when_shown("catalog-input", false);
        } else if !s.history.is_empty() {
            go(s, Page::Library);
            tx.focus_when_shown("search", false);
        } else {
            go(s, Page::Downloads);
            tx.focus_when_shown("url", false);
        }
    }
    ui.set_action_enabled(Command::Undo, s.undo.is_some() && !s.url.focused && !s.search.focused && !s.catalog.input.focused);
    if ui.action(Command::Undo) {
        s.undo_last();
    }
    for (command, step) in [(Command::Back, Step::Back), (Command::Next, Step::Next)] {
        ui.set_action_enabled(command, s.can_step(step));
        if ui.action(command) {
            s.step(step);
        }
    }
    if ui.action(Command::Dismiss) {
        dismiss(s);
    }
}

/// Escape: closes the innermost panel, selection or mode.
fn dismiss(s: &mut App) {
    if std::mem::take(&mut s.player_full) || std::mem::take(&mut s.queue_menu_open) || s.library_menu.take().is_some() || s.confirm_action.take().is_some() {
        return;
    }
    if s.track_inspector.take().is_some() || s.lookup_picker.take().is_some() || s.lookup_details.take().is_some() || s.extension_settings.take().is_some() {
        return;
    }
    if s.page == Page::Library && std::mem::take(&mut s.library_batch_lookup_open) {
        return;
    }
    if s.page == Page::Library && s.library_select_mode {
        s.library_select_mode = false;
        s.library_selected.clear();
        return;
    }
    if s.page == Page::Catalog && !s.catalog.selected.is_empty() {
        s.catalog.selected.clear();
    }
}

/// Files dropped on the window: Extensions installs packages and the Verifier checks FLACs. The
/// other pages, and the full player over any of them, take none and say where the files go.
fn files(s: &mut App, ui: &mut Ui<'_>) {
    let hovering = ui.files_hovering();
    let covered = s.player_full && s.player.is_some();
    let extensions = s.page == Page::Extensions && !covered;
    let verifier = s.page == Page::FlacChecker && !covered;
    // Headless scenes set the hover flags themselves; scripts drag files like a window does.
    if !crate::headless() || crate::scripted() {
        s.drop_over = hovering && extensions;
        s.flac_drop_over = hovering && verifier;
    }
    let dropped = ui.dropped_files().to_vec();
    if dropped.is_empty() {
        return;
    }
    s.drop_over = false;
    s.flac_drop_over = false;
    let (packages, other): (Vec<_>, Vec<_>) = dropped
        .into_iter()
        .partition(|f| f.extension().is_some_and(|e| store::PACKAGE_EXTENSIONS.iter().any(|ext| e.eq_ignore_ascii_case(ext))));
    if extensions {
        if !packages.is_empty() {
            s.install_files(&packages);
        }
        if !other.is_empty() {
            s.reject_files(&other);
        }
        return;
    }
    if verifier && !other.is_empty() {
        checker::drop_files(s, other);
    } else if other.iter().any(|file| checker::is_flac(file)) {
        s.warn("Open the Verifier to check FLAC files.");
    }
    if !packages.is_empty() {
        s.warn("Open Extensions to install packages.");
    }
}

fn top_bar(s: &mut App, ui: &mut Ui<'_>) {
    let p = pal();
    let mac = cfg!(target_os = "macos");
    if mac {
        traffic_lights::place(theme::TOP_BAR);
    }
    let inset = if mac { ui.title_bar_insets().left.max(72.0) } else { 0.0 };
    // Window buttons sit 12 px from the window's edge, as in Winc.
    let edge = theme::ISLAND_GAP + 6.0;
    let layout = if mac { chrome::Layout { left: Vec::new(), right: Vec::new() } } else { chrome::layout() };
    let title = if s.player_full && s.player.is_some() { "Now Playing" } else { page_name(s.page) };
    let pl = if layout.left.is_empty() { 10.0 + inset } else { edge };
    let pr = if layout.right.is_empty() { 10.0 } else { edge };
    ui.row().w_fill().h(theme::TOP_BAR).pl(pl).pr(pr).gap(8).items_center().drag_window().children(|ui| {
        if !layout.left.is_empty() {
            chrome::buttons(ui, &layout.left);
            ui.row().w(4.0).children(|_| {});
        }
        // The name stands over the sidebar, Back and Next over the page.
        let brand = theme::ISLAND_GAP * 2.0 + theme::SIDEBAR - pl - 8.0 - if layout.left.is_empty() { 0.0 } else { left_width(layout.left.len()) };
        ui.row().w(brand).gap(8).items_center().children(|ui| {
            if !kit::logo(ui, s.logo.as_ref(), 20.0) {
                kit::icon(ui, icons::DISC, 18.0, p.accent);
            }
            ui.text("Flacora").font_semibold().text_color(p.text);
        });
        let mut taken = None;
        ui.row().gap(2).items_center().children(|ui| {
            let modifier = if mac { "⌥" } else { "Alt+" };
            for (step, key, glyph, label, arrow) in [
                (Step::Back, "go-back", icons::CHEVRON_LEFT, "Back", "←"),
                (Step::Next, "go-next", icons::CHEVRON_RIGHT, "Next", "→"),
            ] {
                if kit::icon_button_if(ui, key, glyph, &format!("{label} ({modifier}{arrow})"), p.text_muted, s.can_step(step)).clicked() {
                    taken = Some(step);
                }
            }
        });
        if let Some(step) = taken {
            s.step(step);
        }
        ui.text(title).text_color(p.text_muted);
        ui.spacer();
        chrome::buttons(ui, &layout.right);
    });
}

/// Room taken by `count` window buttons at the left and the space after them.
fn left_width(count: usize) -> f32 {
    count as f32 * (chrome::BUTTON + chrome::BUTTON_GAP) - chrome::BUTTON_GAP + 4.0 + 2.0 * 8.0
}

fn page_name(page: Page) -> &'static str {
    match page {
        Page::Downloads => "Downloads",
        Page::Catalog => "Catalog",
        Page::Library => "Library",
        Page::Extensions => "Extensions",
        Page::Settings => "Settings",
        Page::FlacChecker => "Verifier",
    }
}

fn sidebar(s: &mut App, ui: &mut Ui<'_>, tx: &mut Tx) {
    let p = pal();
    let active = s.downloads().filter(|j| !j.is_finished()).count();
    let items: [(Page, Lucide, &str, &str, Option<String>); 6] = [
        (Page::Downloads, icons::DOWNLOAD, "Downloads", "1", (active > 0).then(|| active.to_string())),
        (Page::Catalog, icons::SEARCH, "Catalog", "2", None),
        (Page::Library, icons::LIBRARY, "Library", "3", (!s.history.is_empty()).then(|| s.history.len().to_string())),
        (Page::Extensions, icons::PUZZLE, "Extensions", "4", s.loaded.then(|| s.installed.len().to_string())),
        (Page::FlacChecker, icons::ACTIVITY, "Verifier", "6", None),
        (Page::Settings, icons::SETTINGS, "Settings", "5", None),
    ];
    let modifier = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl+" };
    ui.column().w(theme::SIDEBAR).h_fill().bg(p.card).rounded(theme::RADIUS_ISLAND).p(8).gap(2).children(|ui| {
        // Real sidebar links (keyboard and screen reader friendly) with Winc's accent selection.
        let nav = cpui::Theme { muted: p.selected, ..ui.theme() };
        let mut current = s.page;
        ui.with_theme(nav, |ui| {
            for (page, glyph, label, digit, badge) in items {
                let bitmap = icons::sized(ui, glyph, if current == page { p.accent } else { p.text_muted }, 16.0);
                let key = format!("nav-{}", label.to_ascii_lowercase());
                let response = kit::keyed(ui, &key, |ui| {
                    let mut item = ui.sidebar_item(&mut current, page, label).icon(&bitmap);
                    if let Some(badge) = &badge {
                        item = item.badge(badge);
                    }
                    let r = item.response();
                    ui.tooltip_with(&r, format!("{label} ({modifier}{digit})")).side(cpui::Side::Right).align(cpui::Align::Center);
                    r
                });
                if response.clicked() && page == s.page {
                    s.dismiss_page_overlays();
                    s.catalog.shelf.open = false;
                }
            }
        });
        if current != s.page {
            go(s, current);
        }
        ui.spacer();
        if let Some(release) = s.available_update.clone() {
            let response = kit::pressable(ui, "sidebar-update", As::Link, "Update Available", |ui| {
                kit::icon(ui, icons::CIRCLE_CHECK, 16.0, p.success);
                ui.text("Update Available").w_fill().font_medium().text_color(p.success);
            });
            crate::ui::kit::tip(ui, &response, format!("Open Flacora v{} on GitHub", release.version));
            if response.clicked() {
                open_url(s, tx, release.url.as_str());
            }
        }
        let coffee = kit::pressable(ui, "buy-me-a-coffee", As::Link, "Buy Me a Coffee", |ui| {
            kit::icon(ui, icons::COFFEE, 16.0, p.text_muted);
            ui.text("Buy Me a Coffee").w_fill().text_color(p.text_muted);
        });
        if coffee.clicked() {
            open_url(s, tx, "https://afkarxyz.gumroad.com/coffee");
        }
        ui.row().w_fill().h(1).mx(8).my(6).bg(p.separator).children(|_| {});
        ui.row().w_fill().px(8).pb(2).children(|ui| kit::section_label(ui, "Other Projects"));
        for (i, project) in PROJECTS.iter().enumerate() {
            ui.key(project.id, |ui| {
                ui.row().w_fill().gap(4).items_center().children(|ui| {
                    let logo = s.project_logos.as_ref().map(|logos| logos[i].clone());
                    let site = kit::pressable(ui, format_args!("{}-site", project.id), As::Link, project.name, |ui| {
                        if !kit::logo(ui, logo.as_ref(), 18.0) {
                            kit::icon(ui, icons::EXTERNAL_LINK, 16.0, p.text_muted);
                        }
                        ui.text(project.name).w_fill().truncate().text_color(p.text);
                    });
                    crate::ui::kit::tip(ui, &site, format!("Open {}", project.website));
                    if site.clicked() {
                        open_url(s, tx, project.website);
                    }
                    let status = kit::keyed(ui, format_args!("{}-status", project.id), |ui| { let r = ui.button("Status").ghost().small().response(); crate::ui::kit::tip(ui, &r, format!("{} Server Status", project.name)); r });
                    if status.clicked() {
                        open_url(s, tx, project.status);
                    }
                });
            });
        }
    });
}

pub(crate) fn open_url(s: &mut App, tx: &mut Tx, url: &str) {
    if let Err(error) = tx.open_url(url) {
        s.error(format!("Could not open website: {error}"));
    }
}

fn main_island(s: &mut App, ui: &mut Ui<'_>, tx: &mut Tx) {
    let p = pal();
    ui.stack().fill().children(|ui| {
        ui.column().fill().bg(p.card).rounded(theme::RADIUS_ISLAND).overflow_hidden().children(|ui| {
            ui.row().fill().children(|ui| {
                ui.column().fill().children(|ui| match s.page {
                    Page::Downloads => downloads::page(s, ui),
                    Page::Catalog => catalog::page(s, ui, tx),
                    Page::Library => library::page(s, ui, tx),
                    Page::Extensions => extensions::page(s, ui, tx),
                    Page::Settings => settings::page(s, ui, tx),
                    Page::FlacChecker => checker::page(s, ui, tx),
                });
                if s.player.is_some() && s.player_queue {
                    now_playing::side_queue(s, ui);
                }
            });
            if s.player.is_some() {
                now_playing::bar(s, ui);
            }
        });
        toasts(s, ui);
    });
}

fn toasts(s: &mut App, ui: &mut Ui<'_>) {
    let notes: Vec<(&'static str, String, NotificationKind, bool)> = [
        s.notice.as_ref().map(|n| ("notice", n.message.clone(), n.kind, false)),
        s.info.as_ref().map(|n| ("info", n.message.clone(), n.kind, s.undo.is_some())),
    ]
    .into_iter()
    .flatten()
    .collect();
    if notes.is_empty() {
        return;
    }
    ui.column().absolute().right(14).bottom(if s.player_full && s.player.is_some() { 118 } else if s.player.is_some() { 88 } else { 14 }).w(360).gap(8).children(|ui| {
        for (key, message, kind, undo) in notes {
            let response = toast(ui, key, &message, kind, undo, s);
            let hovered = response.hovered();
            if key == "notice" {
                s.notice_hovered = hovered;
            } else {
                s.info_hovered = hovered;
            }
        }
    });
}

fn toast(ui: &mut Ui<'_>, key: &str, message: &str, kind: NotificationKind, undo: bool, s: &mut App) -> cpui::Response {
    let p = pal();
    let (tone, glyph, name) = match kind {
        NotificationKind::Success => (Tone::Success, icons::CIRCLE_CHECK, "Success"),
        NotificationKind::Warning => (Tone::Warning, icons::TRIANGLE_ALERT, "Warning"),
        NotificationKind::Error => (Tone::Error, icons::CIRCLE_X, "Error"),
    };
    ui.key(key, |ui| {
        let (_, response) = ui
            .row()
            .w_fill()
            .px(12)
            .py(10)
            .gap(10)
            .items_center()
            .bg(p.popup)
            .border(1, p.border)
            .rounded(theme::RADIUS_GROUP)
            .shadow(16, 4, cpui::Color::hex(0).alpha(if p.dark { 0.45 } else { 0.14 }))
            .children_with_response(|ui| {
                kit::alert(ui, format_args!("{name}: {message}"));
                kit::icon(ui, glyph, 16.0, tone.color());
                ui.text(message).w_fill().text_color(p.text);
                if undo && kit::button(ui, "undo", "Undo", None, Variant::Outline).clicked() {
                    s.undo_last();
                }
                if kit::icon_button(ui, "dismiss", icons::X, "Dismiss").clicked() {
                    if key == "notice" {
                        s.notice = None;
                        s.notice_hovered = false;
                    } else {
                        s.info_hovered = false;
                        s.dismiss_info();
                    }
                }
            });
        response
    })
}

/// "850 MB", "3.42 GB" or "218 GB": two decimals only while they matter.
fn size_label(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    match mb {
        ..1024.0 => format!("{mb:.0} MB"),
        ..102_400.0 => format!("{:.2} GB", mb / 1024.0),
        ..1_048_576.0 => format!("{:.0} GB", mb / 1024.0),
        _ => format!("{:.2} TB", mb / 1_048_576.0),
    }
}

/// The space the Library's audio files take, its tracks, and the free space beside them; each
/// size shows once it has been looked up.
pub(super) fn library_storage(s: &App) -> String {
    let count = s.history.len();
    let known = s.loaded && (!s.library_files.is_empty() || s.history.is_empty());
    let used = known.then(|| size_label(s.library_files.values().map(|info| info.size).sum()));
    let tracks = format!("{count} Track{}", if count == 1 { "" } else { "s" });
    let free = s.free_space.map(|free| format!("{} Free", size_label(free)));
    [used, s.loaded.then_some(tracks), free].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// The Library's storage on the left, the app's version on the right.
fn status_bar(s: &mut App, ui: &mut Ui<'_>, tx: &mut Tx) {
    let p = pal();
    ui.row().w_fill().h(theme::STATUS_BAR).px(12).gap(16).items_center().text_sm().children(|ui| {
        let sizes = library_storage(s);
        if !sizes.is_empty() {
            let (_, storage) = ui.key("library-storage", |ui| {
                ui.row().gap(6).items_center().children_with_response(|ui| {
                    kit::icon(ui, icons::HARD_DRIVE, 13.0, p.text_muted);
                    ui.text(&sizes).tabular_nums(true).text_color(p.text_muted);
                })
            });
            crate::ui::kit::tip(ui, &storage, "Library Storage");
        }
        ui.spacer();
        if let Some(release) = s.available_update.clone() {
            let clicked = kit::keyed(ui, "status-update", |ui| ui.button(format!("v{} Available", release.version)).link().small().response());
            if clicked.clicked() {
                open_url(s, tx, release.url.as_str());
            }
        }
        let label = if s.checking_app_update { "Checking…".to_owned() } else { format!("v{}", env!("CARGO_PKG_VERSION")) };
        let check = kit::keyed(ui, "sidebar-version", |ui| {
            let area = ui.row().h(20).px(6).rounded(theme::RADIUS_ROW).items_center().hover(|st| st.bg(p.press));
            kit::press(area, As::Button, theme::RADIUS_ROW, format_args!("Check for Flacora Updates ({label})"), |ui| {
                ui.text(&label).text_color(p.text_muted);
            })
        });
        crate::ui::kit::tip(ui, &check, "Check for Flacora Updates");
        if check.clicked() {
            s.recheck_app_update();
        }
    });
}

fn drop_overlay(ui: &mut Ui<'_>, glyph: Lucide, title: &str, detail: &str) {
    let p = pal();
    // Over an open dialog too.
    ui.overlay(Place::Fill).p(18).bg(p.scrim).children(|ui| {
        ui.column().fill().center().gap(8).rounded(theme::RADIUS_ISLAND).bg(p.popup).border(2, p.accent).border_dashed().children(|ui| {
            kit::emblem(ui, Some(glyph), p.group, p.accent);
            ui.text(title).text_size(15).font_semibold().text_color(p.text);
            ui.text(detail).text_sm().text_color(p.text_muted);
        });
    });
}

fn exit_dialog(s: &mut App, ui: &mut Ui<'_>, tx: &mut Tx) {
    let open = s.confirm_action == Some(ConfirmAction::Exit);
    match kit::confirm(
        ui,
        "exit",
        open,
        "Save queue and exit?",
        "Unfinished work will stay in the queue. Transfers stop when the app exits; extensions without checkpoint support restart their transfer when retried.",
        "Keep App Open",
        "Save and Exit",
        false,
    ) {
        Some(true) => {
            s.confirm_action = None;
            if s.link.is_none() {
                return;
            }
            match s.save_queue_before_exit() {
                Ok(()) => tx.close_window(),
                Err(error) => s.error(format!("Could not save the queue: {error}")),
            }
        }
        Some(false) => s.confirm_action = None,
        None => {}
    }
}

#[cfg(test)]
mod tests;
