//! Dialogs over the library: the track inspector sheet, the lookup picker, and the clear and
//! upgrade confirmations. Each follows the app state: it opens while its state is set and
//! clears the state when the user dismisses it.

use super::{Acts, PENCIL, source_icon, want_cover};
use crate::app::{App, LibraryStatusFilter, Page};
use crate::compat::TextEdit;
use crate::extensions::Kind;
use crate::jobs::Status;
use crate::library::Entry;
use crate::ui::icons::{self, Lucide};
use crate::ui::kit::{self, Tone, Variant, pal};
use cpui::Ui;
use std::cell::Cell;

thread_local! {
    static CLEAR: Cell<bool> = const { Cell::new(false) };
}

/// Asks before clearing the whole library.
pub(super) fn ask_clear() {
    CLEAR.with(|c| c.set(true));
}

pub(super) fn show(s: &mut App, ui: &mut Ui<'_>, acts: &mut Acts) {
    let clearing = CLEAR.with(Cell::get) && !s.history.is_empty();
    let count = s.history.len();
    let detail = format!(
        "Removes {count} track{} from the library. The files stay on disk, and Undo brings the list back.",
        if count == 1 { "" } else { "s" }
    );
    match kit::confirm(ui, "clear-library", clearing, "Clear the Library?", &detail, "Cancel", "Clear Library", true) {
        Some(true) => {
            CLEAR.with(|c| c.set(false));
            s.clear_history();
        }
        Some(false) => CLEAR.with(|c| c.set(false)),
        None => {}
    }

    lookup_picker(s, ui, acts);
    lookup_details(s, ui, acts);
    inspector(s, ui, acts);

    // Asked from the details panel, so it draws after it, on top.
    let detail = s.browse.upgrade.as_ref().map(|plan| {
        format!(
            "Replace {} with {} including its tags and artwork? The original will be saved as {}. The higher-resolution copy stays in place.",
            plan.target,
            plan.source,
            plan.backup().display()
        )
    });
    match kit::confirm(ui, "upgrade", detail.is_some(), "Upgrade this 16-bit FLAC?", detail.as_deref().unwrap_or(""), "Keep Original", "Replace FLAC", true) {
        Some(true) => s.confirm_upgrade(),
        Some(false) => s.browse.upgrade = None,
        None => {}
    }
}

fn find(s: &App, target: &Option<(u64, String)>) -> Option<usize> {
    let (date, file) = target.as_ref()?;
    s.history
        .iter()
        .position(|e| e.date == *date && (e.main_file() == Some(file.as_str()) || e.files.iter().any(|f| f == file)))
}

/// Cover, title and artist of the track a dialog is about.
fn track_head(s: &App, ui: &mut Ui<'_>, acts: &mut Acts, entry: &Entry, size: f32) {
    let p = pal();
    want_cover(s, acts, entry);
    ui.row().w_fill().gap(12).items_center().children(|ui| {
        kit::cover(ui, s.image(entry.cover.as_deref()), size);
        ui.column().w_fill().min_w(0).gap(3).children(|ui| {
            ui.text(&entry.title).font_semibold().text_color(p.text).truncate();
            let mut line = vec![entry.artist.as_str()];
            if !entry.album.is_empty() {
                line.push(&entry.album);
            }
            line.retain(|t| !t.is_empty());
            if !line.is_empty() {
                ui.text(line.join(" · ")).text_sm().text_color(p.text_muted).truncate();
            }
            ui.row().gap(6).items_center().children(|ui| {
                source_icon(s, ui, entry, 14.0);
                if !entry.quality.is_empty() {
                    kit::pill(ui, &entry.quality, Tone::Neutral);
                }
                if entry.favorite {
                    kit::pill_icon(ui, icons::HEART, "Favorite", Tone::Success);
                }
            });
        });
    });
}

/// A button with a tooltip that can be disabled.
fn action(ui: &mut Ui<'_>, key: &str, label: &str, lead: Option<Lucide>, enabled: bool, help: &str) -> bool {
    let bitmap = lead.map(|g| kit::glyph(ui, g, pal().text));
    kit::keyed(ui, key, |ui| {
        let mut b = ui.button(label).outline();
        if let Some(bitmap) = &bitmap {
            b = b.icon(bitmap);
        }
        let r = b.disabled(!enabled).response();
        if !help.is_empty() {
            crate::ui::kit::tip(ui, &r, help);
        }
        r
    })
    .clicked()

}

fn lookup_picker(s: &mut App, ui: &mut Ui<'_>, acts: &mut Acts) {
    const KEY: &str = "lookup-picker";
    let index = find(s, &s.lookup_picker);
    if s.lookup_picker.is_some() && index.is_none() {
        s.lookup_picker = None;
    }
    kit::sync_dialog(ui, KEY, index.is_some());
    let app: &App = s;
    let mut close = false;
    ui.dialog(KEY).title("Lyrics & Metadata").children(|ui| {
        let Some(index) = index else { return };
        let Some(entry) = app.history.get(index) else { return };
        let p = pal();
        let mut lyrics = Vec::new();
        let mut tags = Vec::new();
        let mut json = Vec::new();
        let mut metadata = Vec::new();
        let mut updates = Vec::new();
        for item in app.enabled_extensions().filter(|item| item.manifest.supports_lookup()) {
            let id = item.manifest.id.clone();
            let label = item.manifest.name.strip_suffix(" Web").unwrap_or(&item.manifest.name).to_owned();
            let (group, help) = if item.manifest.kind == Kind::Lyrics {
                (&mut lyrics, format!("Get Lyrics from {label}"))
            } else if let Some(message) = item.manifest.tag_writer_update() {
                (&mut updates, message)
            } else if item.manifest.can_write_tags() {
                (&mut tags, format!("Write {label} Metadata to This FLAC"))
            } else if id == "musicbrainz" {
                (&mut json, "Export MusicBrainz Metadata as a JSON File".to_owned())
            } else {
                (&mut metadata, format!("Export {label} Metadata"))
            };
            let enabled = app.importing == 0 && !app.removing.contains(&id);
            group.push((id, label, help, enabled));
        }
        ui.column().w_fill().gap(14).children(|ui| {
            track_head(app, ui, acts, entry, 44.0);
            let sections = [
                ("Get Lyrics", icons::MIC_VOCAL, lyrics),
                ("Tag FLAC", icons::TAG, tags),
                ("Export JSON", icons::FILE_UP, json),
                ("Export Metadata", icons::FILE_UP, metadata),
                ("Update Required", icons::TRIANGLE_ALERT, updates),
            ];
            kit::group(ui, |ui| {
                let mut first = true;
                for (title, glyph, buttons) in sections {
                    if buttons.is_empty() {
                        continue;
                    }
                    if !first {
                        kit::separator(ui);
                    }
                    first = false;
                    let warn = title == "Update Required";
                    ui.column().w_fill().px(14).py(10).gap(8).children(|ui| {
                        ui.row().gap(6).items_center().children(|ui| {
                            kit::icon(ui, glyph, 14.0, if warn { p.warning } else { p.text_muted });
                            ui.text(title).text_sm().font_semibold().text_color(if warn { p.warning } else { p.text_muted });
                        });
                        if warn {
                            for (_, _, message, _) in &buttons {
                                ui.text(message).text_sm().text_color(p.text_muted);
                            }
                        }
                        ui.flow().w_fill().gap(6).children(|ui| {
                            for (id, label, help, enabled) in buttons {
                                if action(ui, &format!("lookup-{index}-{id}"), &label, None, enabled, &help) {
                                    acts.push(move |s, _| s.enqueue_lookup(index, &id));
                                }
                            }
                        });
                    });
                }
                if first {
                    kit::group_row(ui, |ui| {
                        ui.text("No lookup extensions are enabled.").text_sm().text_color(p.text_muted);
                    });
                }
            });
            ui.row().w_fill().justify_end().children(|ui| {
                if kit::button(ui, "lookup-close", "Done", None, Variant::Outline).clicked() {
                    close = true;
                }
            });
        });
    });
    if close || ui.dialog_dismissed(KEY) {
        let focus = index.map(|i| format!("entry-more-{i}"));
        acts.push(move |s, tx| {
            s.lookup_picker = None;
            if let Some(key) = focus {
                tx.focus_when_shown(key, false);
            }
        });
    }
}

/// What a track's lookup reported: its error and its log.
fn lookup_details(s: &mut App, ui: &mut Ui<'_>, acts: &mut Acts) {
    const KEY: &str = "lookup-details";
    let job = s.lookup_details.and_then(|id| s.jobs.iter().find(|job| job.id == id));
    kit::sync_dialog(ui, KEY, job.is_some());
    let (mut close, mut copy) = (job.is_none(), false);
    ui.dialog(KEY).title("Lookup Details").children(|ui| {
        let Some(job) = job else { return };
        let p = pal();
        let (id, manifest) = (job.id, &job.extension.manifest);
        ui.column().w_fill().gap(14).children(|ui| {
            ui.column().w_fill().gap(2).children(|ui| {
                ui.text(job.title.as_deref().unwrap_or("Track")).w_fill().font_medium().text_color(p.text).truncate();
                let what = if manifest.kind == Kind::Lyrics { "Lyrics" } else { "Tags" };
                ui.text(format!("{what} from {}", manifest.name)).text_sm().text_color(p.text_muted);
            });
            match &job.status {
                Status::Failed(reason) => kit::banner(ui, "lookup-error", Tone::Error, "Lookup Failed", reason, |_| {}),
                Status::Interrupted => kit::banner(ui, "lookup-error", Tone::Warning, "Lookup Interrupted", "Flacora closed before it finished.", |_| {}),
                _ => {}
            }
            if job.log.is_empty() {
                ui.text("The extension has not reported anything.").text_sm().text_color(p.text_muted);
            } else {
                copy = crate::ui::downloads::queue::log(ui, job);
            }
            ui.row().w_fill().gap(8).justify_end().children(|ui| {
                if job.options_need_review && kit::button(ui, "lookup-review", "Review Extension Settings", Some(icons::SETTINGS), Variant::Outline).clicked() {
                    close = true;
                    let extension = manifest.id.clone();
                    acts.push(move |s, _| {
                        s.page = Page::Extensions;
                        s.extension_settings = Some(extension);
                    });
                }
                if job.is_finished() && kit::button(ui, "lookup-retry", "Try Again", Some(icons::REFRESH_CW), Variant::Outline).clicked() {
                    close = true;
                    acts.push(move |s, _| s.retry_lookup(id));
                }
                if kit::button(ui, "lookup-details-close", "Done", None, Variant::Outline).clicked() {
                    close = true;
                }
            });
        });
    });
    if copy && let Some(job) = job {
        ui.copy_text(job.log.join("\n"));
        acts.push(|s, _| s.success("Copied lookup log to clipboard."));
    }
    if close || ui.dialog_dismissed(KEY) {
        s.lookup_details = None;
    }
}

fn spec_row(ui: &mut Ui<'_>, label: &str, value: &str) {
    let p = pal();
    ui.row().w_fill().px(14).py(8).gap(12).items_start().children(|ui| {
        ui.row().w(110).children(|ui| {
            ui.text(label).text_sm().font_medium().text_color(p.text_muted);
        });
        ui.column().w_fill().min_w(0).children(|ui| {
            ui.text(value).text_sm().text_color(p.text);
        });
    });
}

/// Rows of a details table, separated by lines.
fn spec_group(ui: &mut Ui<'_>, rows: &[(String, String)]) {
    if rows.is_empty() {
        return;
    }
    kit::group(ui, |ui| {
        for (i, (label, value)) in rows.iter().enumerate() {
            if i > 0 {
                kit::separator(ui);
            }
            if label == "Lyrics" {
                ui.key("embedded-lyrics", |ui| spec_row(ui, label, value));
            } else {
                spec_row(ui, label, value);
            }
        }
    });
}

fn inspector(s: &mut App, ui: &mut Ui<'_>, acts: &mut Acts) {
    const KEY: &str = "track-inspector";
    let index = find(s, &s.track_inspector);
    if s.track_inspector.is_some() && index.is_none() {
        s.track_inspector = None;
    }
    kit::sync_dialog(ui, KEY, index.is_some());
    let app: &App = s;
    let file = app.track_inspector.as_ref().map(|(_, f)| f.clone()).unwrap_or_default();
    ui.sheet(KEY).title("Track Details").size(440).children(|ui| {
        let Some(index) = index else { return };
        let Some(entry) = app.history.get(index) else { return };
        ui.scroll().w_fill().h_fill().children(|ui| {
            ui.column().w_fill().pr(4).gap(14).children(|ui| {
                track_head(app, ui, acts, entry, 64.0);
                inspector_body(app, ui, acts, index, entry, &file);
            });
        });
    });
    if ui.dialog_dismissed(KEY) {
        let focus = index.map(|i| format!("entry-more-{i}"));
        acts.push(move |s, tx| {
            s.track_inspector = None;
            if let Some(key) = focus {
                tx.focus_when_shown(key, false);
            }
        });
    }
}

fn inspector_body(s: &App, ui: &mut Ui<'_>, acts: &mut Acts, index: usize, entry: &Entry, file: &str) {
    let p = pal();
    // Lyrics files beside the FLAC that can be embedded, once its tags show none are.
    let sidecars: Vec<(String, String)> = match (s.track_specs.get(file), s.library_files.get(file)) {
        (Some(Some(specs)), Some(info)) if !specs.embedded_lyrics && entry.flac_file() == Some(file) => info
            .sidecars
            .iter()
            .filter(|(format, _)| matches!(format.as_str(), "LRC" | "TTML" | "TXT"))
            .cloned()
            .collect(),
        _ => Vec::new(),
    };
    let busy = std::path::absolute(file).is_ok_and(|path| s.pending_writes.contains(&path));
    ui.flow().w_fill().gap(6).children(|ui| {
        track_actions(s, ui, acts, index, entry);
        for (format, path) in &sidecars {
            let key = format!("embed-{index}-{}", format.to_lowercase());
            if action(ui, &key, &format!("Embed {format}"), Some(icons::MIC_VOCAL), !busy, "Copy lyrics into the FLAC and keep the separate file.") {
                let (audio, lyrics) = (file.to_owned(), path.clone());
                acts.push(move |s, _| s.embed_local_lyrics(&audio, &lyrics));
            }
        }
    });

    let mut rows: Vec<(String, String)> = vec![("File".into(), file.to_owned())];
    if let Some(summary) = &entry.verification {
        rows.push(("Verification".into(), summary.clone()));
    }
    if let Some(progress) = s.album_progress().remove(&entry.album_key()) {
        rows.push(("Album Progress".into(), progress));
    }
    let mut tags: Vec<(String, String)> = Vec::new();
    let mut reading = false;
    match s.track_specs.get(file) {
        None => reading = true,
        Some(None) => {
            if !entry.quality.is_empty() {
                rows.push(("Quality".into(), entry.quality.clone()));
            }
            if !entry.extension.is_empty() {
                rows.push(("Downloaded With".into(), entry.extension.clone()));
            }
        }
        Some(Some(specs)) => {
            let mut parts = Vec::new();
            if let (Some(bits), Some(rate)) = (specs.bits_per_sample, specs.sample_rate) {
                let khz = rate as f64 / 1000.0;
                let khz = if khz.fract().abs() < 1e-6 { format!("{khz:.0}") } else { format!("{khz:.1}") };
                parts.push(format!("{bits}-bit / {khz} kHz"));
            }
            if let Some(ch) = specs.channels {
                parts.push(match ch {
                    1 => "Mono".into(),
                    2 => "Stereo".into(),
                    n => format!("{n} ch"),
                });
            }
            if let Some(secs) = specs.duration_secs {
                parts.push(format!("{}:{:02}", secs / 60, secs % 60));
            }
            parts.push(format!("{:.2} MB", specs.size_bytes as f64 / (1024.0 * 1024.0)));
            rows.push(("Audio".into(), parts.join(" · ")));
            if let Some(cover) = &specs.cover_summary {
                rows.push(("Artwork".into(), cover.clone()));
            }
            if specs.embedded_lyrics {
                rows.push(("Lyrics".into(), "Embedded in FLAC".into()));
            } else if !sidecars.is_empty() {
                let formats: Vec<&str> = sidecars.iter().map(|(format, _)| format.as_str()).collect();
                let noun = if formats.len() == 1 { "file" } else { "files" };
                rows.push(("Lyrics".into(), format!("Separate {} {noun}", formats.join(", "))));
            }
            if !entry.extension.is_empty() {
                rows.push(("Downloaded With".into(), entry.extension.clone()));
            }
            tags = specs.tags.clone();
        }
    }
    kit::section_label(ui, "File");
    spec_group(ui, &rows);
    if reading {
        ui.row().gap(8).items_center().children(|ui| {
            ui.spinner();
            ui.text("Reading FLAC Tags…").text_sm().text_color(p.text_muted);
        });
    }
    if !tags.is_empty() {
        kit::section_label(ui, "Tags");
        spec_group(ui, &tags);
    }
}

/// Favorite, edit, compare and upgrade actions for one track.
fn track_actions(s: &App, ui: &mut Ui<'_>, acts: &mut Acts, index: usize, entry: &Entry) {
    let label = if entry.favorite { "Remove from Favorites" } else { "Add to Favorites" };
    if action(ui, &format!("favorite-{index}"), label, Some(icons::HEART), true, "") {
        acts.push(move |s, _| s.toggle_favorite(index));
    }
    if entry.flac_file().is_some() && action(ui, &format!("edit-entry-{index}"), "Edit FLAC", Some(PENCIL), true, "") {
        acts.push(move |s, _| {
            s.track_inspector = None;
            s.edit_tracks(Some(index));
        });
    }
    let copies = s
        .history
        .iter()
        .enumerate()
        .filter(|(i, e)| *i != index && !s.entry_is_missing(e) && entry.same_recording(e))
        .count();
    if copies > 0 && action(ui, &format!("compare-{index}"), &format!("Compare Copies ({})", copies + 1), Some(icons::COLUMNS_2), true, "") {
        acts.push(|s, _| {
            s.browse.clear();
            s.browse.duplicates = true;
            s.browse.open = true;
            s.browse.grid = false;
            s.library_service = None;
            s.library_status_filter = LibraryStatusFilter::All;
            s.search = TextEdit::default();
            s.track_inspector = None;
        });
    }
    if entry.audio.bits == 16
        && let Some(target) = entry.flac_file()
    {
        let mut matched = false;
        for (other, candidate) in s
            .history
            .iter()
            .enumerate()
            .filter(|(_, c)| c.audio.bits >= 24 && entry.same_recording(c) && !s.entry_is_missing(c))
        {
            let Some(source) = candidate.flac_file() else { continue };
            matched = true;
            let mut label = format!("Upgrade to {}-bit", candidate.audio.bits);
            let source_name = if candidate.service.is_empty() { &candidate.extension } else { &candidate.service };
            if !source_name.is_empty() {
                label.push_str(&format!(" · {source_name}"));
            }
            if action(ui, &format!("upgrade-{index}-{other}"), &label, Some(icons::ARROW_UP), true, source) {
                let plan = crate::library::upgrade::Upgrade { source: source.into(), target: target.into() };
                acts.push(move |s, _| s.browse.upgrade = Some(plan));
            }
        }
        if !matched && let Some(host) = crate::extensions::url_host(&entry.url) {
            let service = s.detect_service(&host).map(|v| v.name);
            for provider in s.candidates_for(&host).into_iter().filter(|item| s.upgrade_picks(item, service).is_some()) {
                let id = provider.manifest.id.clone();
                let key = format!("try-hires-{index}-{id}");
                let label = format!("Try 24-bit · {}", provider.manifest.name);
                if action(ui, &key, &label, Some(icons::CLOUD_DOWNLOAD), true, "Request a separate 24-bit copy if available. The current file stays in place.") {
                    acts.push(move |s, _| s.request_upgrade(index, &id));
                }
            }
        }
    }
}

