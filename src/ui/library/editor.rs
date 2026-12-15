use super::*;
use crate::{astryx::Button, library::editor::FIELDS};

pub fn page(s: &App, k: &Kit) -> El {
    let ed = &s.editor;
    let busy = ed.saving || ed.loading;
    let cancel = widgets::button(
        k,
        "close-editor",
        "Cancel",
        None,
        ButtonVariant::Ghost,
        |s: &mut App| s.editor = Default::default(),
    )
    .disabled(busy);
    let save = widgets::button(
        k,
        "save-editor",
        if ed.tab == 2 {
            "Analyze and Save"
        } else {
            "Save Changes"
        },
        Some(&icons::CHECK),
        ButtonVariant::Submit,
        App::apply_edits,
    )
    .disabled(busy);
    let count = ed.files.len();
    let title = if count == 1 {
        "Edit FLAC".to_owned()
    } else {
        format!("Edit {count} FLACs")
    };
    let mut page =
        widgets::page("editor").child(widgets::page_title(k, &title, vec![cancel, save]));
    if busy {
        return page.child(
            row()
                .key("edit-busy")
                .role("status")
                .center_y()
                .gap(FLACORA.spacing.inline)
                .child(Spinner::new().size(FLACORA.spinner.inline).build(k))
                .child(
                    text(if ed.loading {
                        "Reading metadata…"
                    } else {
                        "Updating files…"
                    })
                    .font(k.ty.body)
                    .color(k.c.text_muted),
                ),
        );
    }
    let tabs = widgets::segmented(
        k,
        "editor-tabs",
        SegmentedControl::new(&["Metadata", "Cover Art", "ReplayGain"], Some(ed.tab))
            .label("Edit FLAC")
            .on_pick(|s: &mut App, i, _| s.editor.tab = i),
    );
    page = page.child(row().w_full().items_start().child(tabs));
    let note = |value: String| {
        text(value)
            .w_full()
            .font(k.ty.small)
            .color(k.c.text_muted)
            .wrap()
    };
    let mut body = col().w_full().gap(FLACORA.spacing.row);
    match ed.tab {
        0 => {
            body=body.child(note(if count==1 {ed.files[0].clone()}else{"Only changed fields are applied. Leave mixed values blank to keep each track’s tags.".into()}));
            for (i, (_, label)) in FIELDS.iter().enumerate() {
                let field = TextInput::new(&ed.draft[i])
                    .label(*label)
                    .placeholder(if count == 1 {
                        ""
                    } else {
                        "Keep existing values"
                    })
                    .on_edit(move |s: &mut App| &mut s.editor.draft[i])
                    .build(k)
                    .key(format!("edit-field-{i}"))
                    .grow(1.)
                    .min_w(0.);
                body = body.child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(FLACORA.spacing.group)
                        .child(
                            text(*label)
                                .font(k.ty.small_medium)
                                .color(k.c.text_base)
                                .w(FLACORA.library.lookup_label_width),
                        )
                        .child(field),
                );
            }
        }
        1 => {
            let art = ed.art.as_ref();
            let label = art
                .map(|a| {
                    format!(
                        "{} × {} · {} · {} KB",
                        a.width,
                        a.height,
                        a.extension().to_uppercase(),
                        a.bytes.len().div_ceil(1024)
                    )
                })
                .unwrap_or_else(|| "No embedded cover".into());
            if count > 1 {
                body = body.child(note(
                    "Preview shows the first track. A replacement applies to all selected tracks."
                        .into(),
                ));
            }
            body = body.child(
                row()
                    .center_y()
                    .gap(FLACORA.spacing.section)
                    .child(
                        cover(
                            k,
                            art.and_then(|a| s.image(Some(&a.key))),
                            FLACORA.artwork.catalog_tile,
                        )
                        .key("cover-preview"),
                    )
                    .child(
                        col()
                            .gap(FLACORA.spacing.inline)
                            .items_start()
                            .grow(1.)
                            .min_w(0.)
                            .child(text(label).font(k.ty.body_medium).color(k.c.text_strong))
                            .child(
                                Button::new("Choose Image…")
                                    .icon(&icons::FOLDER)
                                    .variant(ButtonVariant::Outline)
                                    .on_press_tx(App::pick_art)
                                    .action()
                                    .build(k)
                                    .key("choose-art"),
                            )
                            .child(
                                Button::new("Extract Cover…")
                                    .icon(&icons::FILE_UP)
                                    .variant(ButtonVariant::Outline)
                                    .disabled(art.is_none())
                                    .on_press_tx(App::extract_art)
                                    .action()
                                    .build(k)
                                    .key("extract-art"),
                            )
                            .child(
                                widgets::button(
                                    k,
                                    "write-cover-jpg",
                                    "Save cover.jpg",
                                    None,
                                    ButtonVariant::Outline,
                                    |s: &mut App| s.export_art(None),
                                )
                                .disabled(art.is_none() || count != 1),
                            ),
                    ),
            );
            body=body.child(note("Choose JPEG, PNG or WebP up to 10 MiB. Save Changes embeds the image. Save cover.jpg creates a separate JPEG beside the track.".into()));
        }
        _ => {
            body=body.child(text("Loudness normalization").font(k.ty.body_medium).color(k.c.text_strong))
                .child(note("Analyze the selected files and write ReplayGain track gain and peak tags. The player controls playback loudness. Audio samples stay unchanged.".into()))
                .child(row().w_full().center_y().justify_between()
                    .child(text("Also Calculate Album Gain").font(k.ty.body_medium).color(k.c.text_strong))
                    .child(crate::astryx::switch(k,"album-gain","Also Calculate Album Gain",ed.album_gain,|s:&mut App|s.editor.album_gain = !s.editor.album_gain)))
                .child(note("Album gain groups the selected tracks by album artist and album. Select all tracks on each album for a complete measurement.".into()));
        }
    }
    if ed.tab != 0 && ed.original.iter().zip(&ed.draft).any(|(a, b)| a != &b.text) {
        body = body.child(note("Your metadata edits will also be saved.".into()));
    }
    if ed.tab != 1
        && ed
            .art
            .as_ref()
            .is_some_and(|a| Some(&a.key) != ed.old_cover.as_ref())
    {
        body = body.child(note("Your replacement cover will also be saved.".into()));
    }
    page.child(widgets::page_scroll(k, card(k, "edit-form", body)))
}
