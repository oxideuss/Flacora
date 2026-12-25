//! View and filter options, album and artist headings, and the cover grid.

use super::{Acts, want_cover};
use crate::app::App;
use crate::compat::TextEdit;
use crate::library::Entry;
use crate::library::browse::Group;
use crate::ui::icons;
use crate::ui::kit::{self, As, Variant, pal};
use crate::ui::theme;
use cpui::{Ui};
use std::collections::{BTreeMap, BTreeSet};

/// Album or artist headings by position in `entries`, when the library is grouped.
pub(super) fn headings(s: &App, entries: &[(usize, &Entry)]) -> BTreeMap<usize, String> {
    let mut headings = BTreeMap::new();
    if s.browse.group == Group::Tracks {
        return headings;
    }
    let album = s.browse.group == Group::Albums;
    let totals = if album { s.album_progress() } else { Default::default() };
    let key = |e: &Entry| if album { e.album_key() } else { (e.artist.to_lowercase(), String::new()) };
    let mut start = 0;
    while start < entries.len() {
        let e = entries[start].1;
        let current = key(e);
        let count = entries[start..].iter().take_while(|(_, e)| key(e) == current).count();
        let name = if album {
            let title = if e.album.is_empty() { "Unknown Album" } else { &e.album };
            format!("{title} · {}", e.album_artist())
        } else if e.artist.is_empty() {
            "Unknown Artist".to_owned()
        } else {
            e.artist.clone()
        };
        let progress = if album { totals.get(&current).cloned().unwrap_or_default() } else { String::new() };
        let total = if progress.is_empty() { format!("{count} Track{}", if count == 1 { "" } else { "s" }) } else { progress };
        headings.insert(start, format!("{name} · {total}"));
        start += count;
    }
    headings
}

pub(super) fn heading(ui: &mut Ui<'_>, index: usize, label: &str) {
    let p = pal();
    ui.key(format!("library-heading-{index}"), |ui| {
        ui.row().w_fill().px(kit::page_side() + 2.0).pt(14).pb(6).gap(6).items_center().children(|ui| {
            kit::icon(ui, icons::DISC, 13.0, p.text_dim);
            kit::section_label(ui, label);
        });
    });
}

/// A filter that toggles, with a check while on.
pub(super) fn chip(ui: &mut Ui<'_>, key: &str, label: &str, on: bool) -> bool {
    let check = on.then(|| kit::glyph(ui, icons::CHECK, pal().accent));
    kit::chip(ui, key, label, check.as_ref(), on)
}

fn option_row(ui: &mut Ui<'_>, label: &str, f: impl FnOnce(&mut Ui<'_>)) {
    let p = pal();
    ui.row().w_fill().min_h(theme::ROW).px(14).py(6).gap(10).items_center().children(|ui| {
        ui.row().w(110).children(|ui| {
            ui.text(label).text_sm().font_medium().text_color(p.text_muted);
        });
        ui.row().w_fill().gap(6).items_center().flex_wrap().children(f);
    });
}

pub(super) fn filters(s: &App, ui: &mut Ui<'_>, acts: &mut Acts) {
    let bits: BTreeSet<_> = s.history.iter().map(|e| e.audio.bits).filter(|v| *v > 0).collect();
    let rates: BTreeSet<_> = s.history.iter().map(|e| e.audio.sample_rate).filter(|v| *v > 0).collect();
    ui.key("library-options", |ui| {
        kit::group(ui, |ui| {
            option_row(ui, "View", |ui| {
                let mut grid = s.browse.grid;
                if kit::tabs(ui, "library-display", "View", &mut grid, &[(false, "List"), (true, "Grid")]) {
                    acts.push(move |s, _| s.browse.grid = grid);
                }
                ui.row().w(1).h(18).mx(4).bg(pal().separator).children(|_| {});
                let mut group = s.browse.group;
                if kit::tabs(ui, "library-group", "Group By", &mut group, &[(Group::Tracks, "Tracks"), (Group::Albums, "Albums"), (Group::Artists, "Artists")]) {
                    acts.push(move |s, _| s.browse.group = group);
                }
            });
            kit::separator(ui);
            option_row(ui, "Show", |ui| {
                if chip(ui, "library-favorites", "Favorites", s.browse.favorites) {
                    acts.push(|s, _| s.browse.favorites = !s.browse.favorites);
                }
                if chip(ui, "library-duplicates", "Duplicates", s.browse.duplicates) {
                    acts.push(|s, _| s.browse.duplicates = !s.browse.duplicates);
                }
                if s.browse.filtered() && kit::button(ui, "library-reset-view", "Clear Filters", Some(icons::X), Variant::Ghost).clicked() {
                    acts.push(|s, _| s.browse.clear());
                }
            });
            if !bits.is_empty() || !rates.is_empty() {
                kit::separator(ui);
                option_row(ui, "Quality", |ui| {
                    for n in bits {
                        let on = s.browse.bits == Some(n);
                        if chip(ui, &format!("bits-{n}"), &format!("{n}-bit"), on) {
                            acts.push(move |s, _| s.browse.bits = (!on).then_some(n));
                        }
                    }
                    for n in rates {
                        let on = s.browse.rate == Some(n);
                        if chip(ui, &format!("rate-{n}"), &format!("{} kHz", n as f64 / 1000.), on) {
                            acts.push(move |s, _| s.browse.rate = (!on).then_some(n));
                        }
                    }
                });
            }
        });
    });
}

/// One line of cover tiles.
pub(super) fn grid_row(s: &App, ui: &mut Ui<'_>, acts: &mut Acts, indices: &[usize], columns: usize, tile: f32) {
    let p = pal();
    let art = (tile - 20.0).max(60.0);
    ui.column().w_fill().px(kit::page_side()).pb(super::GAP).children(|ui| {
        ui.grid_cols(columns as u32).w_fill().gap(super::GAP).children(|ui| {
            for &index in indices {
                let Some(e) = s.history.get(index) else { continue };
                want_cover(s, acts, e);
                let selected = s.library_selected.contains(&App::entry_selection_key(e));
                let missing = s.entry_is_missing(e);
                let key = format!("grid-track-{index}");
                let name = format!("{} · {}", e.artist, e.title);
                let what = if s.library_select_mode { As::Toggle(selected) } else { As::Button };
                let response = kit::keyed(ui, &key, |ui| {
                    let area = ui
                        .column()
                        .w_fill()
                        .p(10)
                        .gap(3)
                        .rounded(theme::RADIUS_GROUP)
                        .bg(if selected { p.selected } else { p.group })
                        .border(1, if selected { p.accent.alpha(0.5) } else { p.separator })
                        .hover(|st| st.bg(if selected { p.selected } else { p.press_over(p.group) }));
                    kit::press(area, what, theme::RADIUS_GROUP, &name, |ui| {
                        ui.row().w_fill().pb(5).center().children(|ui| {
                            kit::cover(ui, s.image(e.cover.as_deref()), art);
                        });
                        ui.text(&e.title).font_medium().text_color(p.text).truncate();
                        ui.text(&e.artist).text_sm().text_color(p.text_muted).truncate();
                        let quality = if missing { "Missing" } else { e.quality.as_str() };
                        ui.text(quality).text_size(11).text_color(if missing { p.warning } else { p.text_dim }).truncate();
                    })
                });
                crate::ui::kit::tip(ui, &response, &name);
                if response.clicked() {
                    acts.push(move |s, _| {
                        if s.library_select_mode {
                            s.toggle_library_entry_selected(index);
                            return;
                        }
                        if let Some(e) = s.history.get(index)
                            && let Some(file) = e.main_file()
                        {
                            let (date, file) = (e.date, file.to_owned());
                            s.browse.grid = false;
                            s.search = TextEdit::new(&e.title);
                            s.track_inspector = None;
                            s.toggle_track_inspector(date, file);
                        }
                    });
                }
            }
            for _ in indices.len()..columns {
                ui.row().children(|_| {});
            }
        });
    });
}
