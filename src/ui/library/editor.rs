//! The FLAC editor sheet: tags, cover art and ReplayGain for one or more tracks.

use crate::app::App;
use crate::compat::Tx;
use crate::library::editor::{FIELDS, PER_TRACK};
use crate::ui::icons;
use crate::ui::kit::{self, Variant, pal};
use cpui::Ui;

const KEY: &str = "tag-editor";

pub(super) fn show(s: &mut App, ui: &mut Ui<'_>, tx: &mut Tx) {
    let open = !s.editor.files.is_empty();
    kit::sync_dialog(ui, KEY, open);
    let count = s.editor.files.len();
    let title = if count <= 1 { "Edit FLAC".to_owned() } else { format!("Edit {count} FLACs") };
    ui.sheet(KEY).title(title).size(480).children(|ui| {
        if s.editor.files.is_empty() {
            return;
        }
        body(s, ui, tx);
    });
    if ui.dialog_dismissed(KEY) && !(s.editor.saving || s.editor.loading) {
        s.editor = Default::default();
    }
}

fn note(ui: &mut Ui<'_>, text: &str) {
    ui.text(text).text_sm().text_color(pal().text_muted);
}

fn body(s: &mut App, ui: &mut Ui<'_>, tx: &mut Tx) {
    let p = pal();
    let busy = s.editor.saving || s.editor.loading;
    if busy {
        ui.key("edit-busy", |ui| {
            ui.row().w_fill().py(20).gap(10).items_center().children(|ui| {
                ui.spinner();
                note(ui, if s.editor.loading { "Reading Metadata…" } else { "Updating Files…" });
            });
        });
    } else {
        let mut tab = s.editor.tab;
        if kit::tabs(ui, "editor-tabs", "Edit", &mut tab, &[(0, "Metadata"), (1, "Cover Art"), (2, "ReplayGain")]) {
            s.editor.tab = tab;
        }
        ui.scroll().w_fill().h_fill().children(|ui| {
            ui.column().w_fill().pr(4).pt(6).gap(12).children(|ui| match s.editor.tab {
                0 => metadata(s, ui),
                1 => art(s, ui, tx),
                _ => gain(s, ui),
            });
            let tags_changed = s.editor.original.iter().zip(&s.editor.draft).any(|(a, b)| a != &b.text);
            let cover_changed = s.editor.art.as_ref().is_some_and(|a| Some(&a.key) != s.editor.old_cover.as_ref());
            ui.column().w_fill().pt(10).gap(4).children(|ui| {
                if s.editor.tab != 0 && tags_changed {
                    note(ui, "Your metadata edits will also be saved.");
                }
                if s.editor.tab != 1 && cover_changed {
                    note(ui, "Your replacement cover will also be saved.");
                }
            });
        });
    }
    ui.row().w_fill().h(1).bg(p.separator).children(|_| {});
    ui.row().w_fill().gap(8).justify_end().items_center().children(|ui| {
        if kit::button_if(ui, "close-editor", "Cancel", None, Variant::Ghost, !busy) {
            s.editor = Default::default();
        }
        let label = if s.editor.tab == 2 { "Analyze and Save" } else { "Save Changes" };
        if kit::button_if(ui, "save-editor", label, Some(icons::CHECK), Variant::Primary, !busy) {
            s.apply_edits();
        }
    });
}

fn metadata(s: &mut App, ui: &mut Ui<'_>) {
    let p = pal();
    let count = s.editor.files.len();
    let intro = if count == 1 {
        s.editor.files[0].clone()
    } else {
        "Only changed fields are applied; a field left blank keeps each track’s own value. Title, track number and ISRC stay per track.".into()
    };
    note(ui, &intro);
    let placeholder = if count == 1 { "" } else { "Mixed Values" };
    kit::group(ui, |ui| {
        let mut first = true;
        for (i, (key, label)) in FIELDS.iter().enumerate() {
            // A title, track number or ISRC is one track's own, never shared by a batch.
            if count > 1 && PER_TRACK.contains(key) {
                continue;
            }
            if !first {
                kit::separator(ui);
            }
            first = false;
            ui.row().w_fill().px(14).py(6).gap(12).items_center().children(|ui| {
                ui.row().w(100).children(|ui| {
                    ui.text(*label).text_sm().font_medium().text_color(p.text_muted);
                });
                if let Some(draft) = s.editor.draft.get_mut(i) {
                    kit::text_field(ui, &format!("edit-field-{i}"), draft, if placeholder.is_empty() { label } else { placeholder }, None);
                }
            });
        }
    });
}

fn art(s: &mut App, ui: &mut Ui<'_>, tx: &mut Tx) {
    let p = pal();
    let count = s.editor.files.len();
    let art = s.editor.art.as_ref();
    let label = art
        .map(|a| format!("{} × {} · {} · {} KB", a.width, a.height, a.extension().to_uppercase(), a.bytes.len().div_ceil(1024)))
        .unwrap_or_else(|| "No Embedded Cover".into());
    let has_art = art.is_some();
    let image = art.and_then(|a| s.image(Some(&a.key))).cloned();
    if count > 1 {
        note(ui, "Preview shows the first track. A replacement applies to all selected tracks.");
    }
    let (mut choose, mut extract, mut write) = (false, false, false);
    kit::group(ui, |ui| {
        ui.row().w_fill().p(14).gap(16).items_center().children(|ui| {
            ui.key("cover-preview", |ui| kit::cover(ui, image.as_ref(), 120.0));
            ui.column().w_fill().gap(8).items_start().children(|ui| {
                ui.text(&label).font_medium().text_color(p.text);
                choose = kit::button(ui, "choose-art", "Choose Image…", Some(icons::IMAGE_PLUS), Variant::Outline).clicked();
                extract = kit::button_if(ui, "extract-art", "Extract Cover…", Some(icons::IMAGE_DOWN), Variant::Outline, has_art);
                write = kit::button_if(ui, "write-cover-jpg", "Save cover.jpg", Some(icons::DOWNLOAD), Variant::Outline, has_art && count == 1);
            });
        });
    });
    note(ui, "JPEG, PNG or WebP up to 10 MiB.");
    if choose {
        s.pick_art(tx);
    }
    if extract {
        s.extract_art(tx);
    }
    if write {
        s.export_art(None);
    }
}

fn gain(s: &mut App, ui: &mut Ui<'_>) {
    let p = pal();
    ui.text("Loudness Normalization").font_medium().text_color(p.text);
    note(ui, "Writes ReplayGain tags. The audio stays unchanged.");
    kit::group(ui, |ui| {
        kit::group_row(ui, |ui| {
            kit::row_text(ui, "Also Calculate Album Gain", Some("Select every track of an album for a correct result."));
            let mut on = s.editor.album_gain;
            if kit::keyed(ui, "album-gain", |ui| ui.switch(&mut on, "").aria_label("Also Calculate Album Gain").response()).changed() {

                s.editor.album_gain = on;
            }
        });
    });
}
