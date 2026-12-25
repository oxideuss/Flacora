//! The Verifier: a drop zone and file picker for local FLAC files, per-file results, and the
//! spectrogram of a single file or of one opened in the details dialog.

mod spectrum;

use super::icons::{self, Lucide};
use super::kit::{self, Tone, Variant, pal};
use super::theme;
use crate::app::App;
use crate::compat::{FileDialogOptions, Tx};
use crate::flac_checker::{EXTENSIONS, Entry, Preferences, Report};
use cpui::{Place, Shortcut, Ui};
use spectrum::{Change, View};
use std::path::PathBuf;

const AUDIO_LINES: Lucide = Lucide::new(
    "audio-lines",
    r#"<path d="M2 10v3"/><path d="M6 6v11"/><path d="M10 3v18"/><path d="M14 8v7"/><path d="M18 5v13"/><path d="M22 10v3"/>"#,
);

const SPECTRUM_MIN_HEIGHT: f32 = 220.0;
/// Everything above and below the plot of a single file.
const SPECTRUM_SURROUNDINGS: f32 = 360.0;
const DETAIL_DIALOG: &str = "flac-detail-overlay";

pub fn page(s: &mut App, ui: &mut Ui<'_>, tx: &mut Tx) {
    let running = s.flac_checker.running();
    let has_entries = !s.flac_checker.entries.is_empty();
    let status = has_entries.then(|| progress_label(s));
    let (mut cancel, mut clear, mut browse_now, mut pick) = (false, false, false, false);
    let (mut detail, mut change) = (None, None);
    let actions = |ui: &mut Ui<'_>| {
        if running {
            cancel = kit::button(ui, "flac-cancel", "Cancel", Some(icons::X), Variant::Outline).clicked();
        } else if has_entries {
            browse_now = kit::icon_button(ui, "flac-browse", icons::FOLDER, "Choose FLAC Files").clicked();
            clear = kit::icon_button_tinted(ui, "flac-clear", icons::TRASH_2, "Clear Results", pal().error).clicked();
        }
    };
    if s.flac_checker.entries.len() > 1 {
        ui.key("flac-checker-page", |ui| {
            ui.column().fill().children(|ui| {
                kit::fit_page(ui);
                kit::page_header(ui, status.as_deref(), actions);
                detail = batch(s, ui);
            });
        });
    } else {
        kit::page(ui, "flac-checker-page", status.as_deref(), actions, |ui| {
            if has_entries {
                change = single(s, ui);
            } else {
                let active = s.flac_drop_over;
                pick = kit::drop_zone(
                    ui,
                    &kit::DropZone {
                        key: "flac-empty",
                        glyph: icons::FILE_UP,
                        title: if active { DROP } else { "Drop FLAC Files" },
                        detail: "Drop them anywhere in this window, or click to browse.",
                        browse: ("flac-browse", "Choose FLAC Files…"),
                        active,
                        busy: false,
                    },
                );
            }
        });
    }
    if !running && s.flac_checker.detail.is_none() && ui.shortcut_pressed(Shortcut::command('o')) {
        browse_now = true;
    }
    if ui.shortcut_pressed(Shortcut::command('s')) {
        change = Some(Change::Save);
    }
    if let Some(index) = detail {
        let waker = s.waker.clone();
        s.flac_checker.open_detail(index, waker);
        kit::request_focus("flac-close-detail");
    }
    change = details_dialog(s, ui).or(change);
    if let Some(change) = change {
        apply(s, change, tx);
    }
    if cancel {
        s.flac_checker.cancel();
    }
    if clear {
        s.flac_checker.clear();
    }
    if browse_now || pick {
        browse(s, tx);
    }
}

/// Shown while files are over the Verifier.
pub const DROP: &str = "Drop to Check";

pub fn is_flac(path: &std::path::Path) -> bool {
    path.extension().is_some_and(|ext| EXTENSIONS.iter().any(|e| ext.eq_ignore_ascii_case(e)))
}

/// Files dropped on the window while the Verifier shows, extension packages aside.
pub fn drop_files(s: &mut App, files: Vec<PathBuf>) {
    if !files.iter().any(|path| is_flac(path)) {
        s.warn("Choose or drop one or more FLAC files.");
        return;
    }
    start(s, files);
}

fn browse(s: &mut App, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Choose FLAC Files".into(),
        directory: s.flac_checker.entries.first().and_then(|entry| entry.path.parent()).map(std::path::Path::to_path_buf),
        ..Default::default()
    }
    .filter("FLAC", EXTENSIONS);
    tx.open_files(options, |s, files| {
        if !files.is_empty() {
            start(s, files);
        }
    });
}

fn start(s: &mut App, paths: Vec<PathBuf>) {
    let waker = s.waker.clone();
    if let Err(error) = s.flac_checker.start(paths, waker) {
        s.warn(error);
    }
}

fn progress_label(s: &App) -> String {
    let entries = &s.flac_checker.entries;
    let done = entries.iter().filter(|entry| entry.result.is_some()).count();
    if s.flac_checker.running() {
        format!("Checked {done} of {}", entries.len())
    } else if done == 1 {
        "1 File Checked".into()
    } else {
        format!("{done} Files Checked")
    }
}

/// The share of files checked, while a check runs.
fn checking(s: &App) -> Option<usize> {
    s.flac_checker.running().then(|| s.flac_checker.entries.iter().filter(|e| e.result.is_some()).count())
}

fn progress(ui: &mut Ui<'_>, done: usize, count: usize) {
    ui.column().w_fill().children(|ui| kit::progress(ui, Some(done as f32 / count.max(1) as f32)));
}

fn note(ui: &mut Ui<'_>) {
    let p = pal();
    ui.row().w_fill().gap(6).items_center().children(|ui| {
        kit::icon(ui, icons::CIRCLE_INFO, 13.0, p.text_dim);
        ui.text("Source findings are estimates based on frequency cutoffs and sample padding.").text_sm().text_color(p.text_muted);
    });
}

/// The result of the only file and its spectrogram, as tall as the window allows.
fn single(s: &App, ui: &mut Ui<'_>) -> Option<Change> {
    let p = pal();
    let entry = s.flac_checker.entries.first()?;
    let checking = checking(s);
    let window = ui.window_size();
    let height = (window.1 - SPECTRUM_SURROUNDINGS - spectrum::options_height(view(s), window.0)).max(SPECTRUM_MIN_HEIGHT);
    let mut change = None;
    ui.key("flac-results", |ui| {
        ui.column().w_fill().gap(14).children(|ui| {
            if let Some(done) = checking {
                progress(ui, done, 1);
            }
            ui.key("flac-rows", |ui| kit::group(ui, |ui| result_row(ui, entry, 0, checking, false)));
            if let Some(Ok(report)) = &entry.result
                && let Some(spectrum) = report.spectrogram.as_deref()
            {
                ui.key("flac-spectrum-card", |ui| {
                    ui.column().w_fill().p(14).bg(p.group).border(1, p.separator).rounded(theme::RADIUS_GROUP).children(|ui| {
                        change = spectrum::show(ui, report, spectrum, view(s), height);
                    });
                });
            }
            note(ui);
        });
    });
    change
}

/// The results of several files. Only the rows on screen are drawn, so a whole library can be
/// checked. Returns the entry whose details were asked for.
fn batch(s: &App, ui: &mut Ui<'_>) -> Option<usize> {
    let entries = &s.flac_checker.entries;
    let checking = checking(s);
    let mut detail = None;
    ui.key("flac-results", |ui| {
        if let Some(done) = checking {
            ui.column().w_fill().px(kit::page_side()).pb(14).children(|ui| progress(ui, done, entries.len()));
        }
        ui.list(entries.len() + 1).estimated_row_height(theme::ROW_TALL).fill().row_key(|row| format!("flac-result-{row}")).show(|ui, row| {
            if let Some(entry) = entries.get(row) {
                super::library::slice(ui, row == 0, row + 1 == entries.len(), |ui| {
                    if result_row(ui, entry, row, checking, true) {
                        detail = Some(row);
                    }
                });
            } else {
                ui.column().w_fill().px(kit::page_side()).pt(14).pb(theme::PAGE_PAD).children(note);
            }
        });
    });
    detail
}

fn file_name(entry: &Entry) -> String {
    entry.path.file_name().unwrap_or(entry.path.as_os_str()).to_string_lossy().into_owned()
}

/// One file: name, findings and status. Returns true when Details was clicked.
fn result_row(ui: &mut Ui<'_>, entry: &Entry, index: usize, checking: Option<usize>, batch: bool) -> bool {
    let p = pal();
    let (detail, status, glyph, tone) = match &entry.result {
        Some(Ok(report)) if report.padded_from.is_some() || report.cutoff_hz.is_some() => {
            (format_report(report), "Review Source", icons::TRIANGLE_ALERT, Tone::Warning)
        }
        Some(Ok(report)) if report.md5_verified => (format_report(report), "Integrity OK", icons::CIRCLE_CHECK, Tone::Success),
        Some(Ok(report)) => (format_report(report), "Decoded", icons::CIRCLE_INFO, Tone::Neutral),
        Some(Err(error)) => (error.clone(), "Check Failed", icons::CIRCLE_X, Tone::Error),
        None if checking == Some(index) => ("Analyzing Audio".into(), "Checking…", icons::ACTIVITY, Tone::Accent),
        None if checking.is_some() => ("Waiting for Analysis".into(), "Pending", icons::CLOCK, Tone::Neutral),
        None => ("Check Cancelled".into(), "Cancelled", icons::MINUS, Tone::Neutral),
    };
    let name = file_name(entry);
    let mut open = false;
    ui.key(format!("flac-file-{index}"), |ui| {
        kit::list_row(ui, |ui| {
            kit::icon_tile(ui, (checking != Some(index)).then_some(AUDIO_LINES), tone.color());
            ui.column().w_fill().gap(2).layout_priority(0.5).children(|ui| {
                kit::line(ui, entry.path.display(), |ui| {
                    ui.text(&name).font_medium().text_color(p.text).truncate();
                });
                kit::line(ui, &detail, |ui| {
                    ui.text(&detail).text_sm().text_color(p.text_muted).truncate();
                });
            });
            kit::pill_icon(ui, glyph, status, tone);
            if batch && entry.result.is_some() {
                open = kit::icon_button(ui, &format!("flac-detail-{index}"), icons::CIRCLE_INFO, &format!("Details for {name}")).clicked();
            }
        });
    });
    open
}

/// The details of one file over the window, closed with Close, Escape or a click beside it.
fn details_dialog(s: &mut App, ui: &mut Ui<'_>) -> Option<Change> {
    kit::sync_dialog(ui, DETAIL_DIALOG, s.flac_checker.detail.is_some());
    let p = pal();
    let view = view(s);
    let detail = s.flac_checker.detail.as_ref()?;
    let entry = s.flac_checker.entries.get(detail.index)?;
    let name = file_name(entry);
    let window = ui.window_size();
    let height = (window.1 - 220.0 - spectrum::options_height(view, window.0)).clamp(200.0, 700.0);
    // Wide for a spectrogram; an error needs only its text.
    let failed = matches!(detail.report, Some(Err(_)));
    let width = if failed { 480.0 } else { 1100.0 };
    let mut close = false;
    let mut change = None;
    // CPUI's dialogs are narrow: this one only keeps the keyboard, unseen under the wide panel.
    let theme = ui.theme();
    let clear = cpui::Color::hex(0).alpha(0.0);
    let unseen = cpui::Theme { surface: clear, border: clear, shadow: clear, scrim: clear, ..theme };
    ui.with_theme(unseen, |ui| ui.dialog(DETAIL_DIALOG).children(|ui| ui.with_theme(theme, |ui| {
        let (panel, beside) = ui.overlay(Place::Fill).p(24).bg(p.scrim).center().children_with_response(|ui| {
            ui.column()
                .w_fill()
                .max_w(width)
                .p(18)
                .gap(12)
                .bg(p.popup)
                .border(1, p.border)
                .rounded(theme::RADIUS_ISLAND)
                .shadow(24, 6, cpui::Color::hex(0x000000).alpha(0.35))
                .children_with_response(|ui| {
                    ui.row().w_fill().gap(10).items_center().children(|ui| {
                        kit::icon(ui, AUDIO_LINES, 18.0, p.accent);
                        ui.column().w_fill().gap(2).layout_priority(0.5).children(|ui| {
                            kit::line(ui, entry.path.display(), |ui| {
                                ui.text(format!("Details for {name}")).text_size(15).font_semibold().text_color(p.text).truncate();
                            });
                            if let Some(Ok(report)) = detail.report.as_ref() {
                                ui.text(format_report(report)).text_sm().text_color(p.text_muted);
                            }
                        });
                        close |= kit::button(ui, "flac-close-detail", "Close", None, Variant::Outline).clicked();
                    });
                    match detail.report.as_ref() {
                        Some(Ok(report)) => {
                            if let Some(spectrum) = report.spectrogram.as_deref() {
                                change = spectrum::show(ui, report, spectrum, view, height);
                            }
                        }
                        Some(Err(error)) => kit::banner(ui, "flac-detail-error", Tone::Error, "Check Failed", error, |_| {}),
                        None => {
                            ui.key("flac-spectrum-loading", |ui| {
                                ui.row().w_fill().h(height).center().gap(8).children(|ui| {
                                    ui.spinner().size(14);
                                    ui.text("Building Spectrogram…").text_color(p.text_muted);
                                });
                            });
                        }
                    }
                })
                .1
        });
        close |= beside.clicked() && !panel.hovered();
    })));
    close |= ui.dialog_dismissed(DETAIL_DIALOG);
    if close {
        let index = detail.index;
        s.flac_checker.detail = None;
        kit::request_focus(format!("flac-detail-{index}"));
    }
    change
}

fn view(s: &App) -> View {
    let checker = &s.flac_checker;
    View { analysis: checker.analysis, look: checker.look, open: checker.options_open, redrawing: checker.redrawing() }
}

fn apply(s: &mut App, change: Change, tx: &mut Tx) {
    match change {
        Change::Analysis(analysis) => {
            let waker = s.waker.clone();
            s.flac_checker.set_analysis(analysis, waker);
            remember(s);
        }
        Change::Look(look) => {
            s.flac_checker.look = look;
            remember(s);
        }
        Change::Restore => {
            let (defaults, waker) = (Preferences::default(), s.waker.clone());
            s.flac_checker.look = defaults.look;
            s.flac_checker.set_analysis(defaults.analysis, waker);
            remember(s);
        }
        Change::Options => s.flac_checker.options_open ^= true,
        Change::Save => save_image(s, tx),
    }
}

/// Keeps the spectrogram settings for the next run.
fn remember(s: &mut App) {
    s.settings.verifier = Preferences { analysis: s.flac_checker.analysis, look: s.flac_checker.look };
    s.save_settings();
}

/// The file whose spectrogram is on screen: the one with its details open, or the only one.
fn shown(s: &App) -> Option<(&Entry, &Report)> {
    let checker = &s.flac_checker;
    let (entry, result) = match (&checker.detail, checker.entries.as_slice()) {
        (Some(detail), entries) => (entries.get(detail.index)?, detail.report.as_ref()?),
        (None, [entry]) => (entry, entry.result.as_ref()?),
        _ => return None,
    };
    let report = result.as_ref().ok()?;
    report.spectrogram.is_some().then_some((entry, report))
}

/// Saves the spectrogram on screen at `out`.
#[cfg(test)]
pub fn save_shown(s: &mut App, out: &std::path::Path) -> Result<(), String> {
    let (entry, report) = shown(s).ok_or("no spectrogram")?;
    spectrum::save(&file_name(entry), report, view(s), out)
}

fn save_image(s: &App, tx: &mut Tx) {
    let Some((entry, report)) = shown(s) else { return };
    let (name, report, view) = (file_name(entry), report.clone(), view(s));
    let options = FileDialogOptions {
        title: "Save Spectrogram".into(),
        directory: entry.path.parent().map(std::path::Path::to_path_buf),
        file_name: entry.path.file_stem().map(|stem| format!("{}.png", stem.to_string_lossy())),
        ..Default::default()
    }
    .filter("PNG", &["png"]);
    tx.save_file(options, move |s: &mut App, result, _| match result {
        Ok(Some(path)) => match spectrum::save(&name, &report, view, &path) {
            Ok(()) => s.success(format!("Saved {}", path.file_name().unwrap_or(path.as_os_str()).to_string_lossy())),
            Err(error) => s.error(format!("Could not save the spectrogram: {error}")),
        },
        Ok(None) => {}
        Err(error) => s.error(error),
    });
}

fn format_report(report: &Report) -> String {
    let rate = format!("{:.3}", f64::from(report.sample_rate) / 1000.0);
    let rate = rate.trim_end_matches('0').trim_end_matches('.');
    let checksum = if report.md5_verified { "MD5 Matches" } else { "No Stored MD5" };
    let mut detail = format!("{}-bit / {rate} kHz / {} ch  ·  {checksum}", report.bits, report.channels);
    if let Some(bits) = report.padded_from {
        detail.push_str(&format!("  ·  Samples Use {bits} Bits or Fewer"));
    }
    if let Some(cutoff) = report.cutoff_hz {
        detail.push_str(&format!("  ·  Sharp Cutoff Near {:.1} kHz", f64::from(cutoff) / 1000.0));
    }
    detail
}
