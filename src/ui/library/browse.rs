use super::*;
use crate::library::browse::Group;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn filters(s: &App, k: &Kit) -> El {
    let group = widgets::segmented(
        k,
        "library-group",
        SegmentedControl::new(
            &["Tracks", "Albums", "Artists"],
            Some(s.browse.group as usize),
        )
        .label("Group by")
        .on_pick(|s: &mut App, i, _| {
            s.browse.group = [Group::Tracks, Group::Albums, Group::Artists][i]
        }),
    );
    let display = widgets::segmented(
        k,
        "library-display",
        SegmentedControl::new(&["List", "Grid"], Some(s.browse.grid as usize))
            .label("View")
            .on_pick(|s: &mut App, i, _| s.browse.grid = i == 1),
    );
    let mut top = row()
        .w_full()
        .gap(FLACORA.spacing.inline)
        .center_y()
        .flex_wrap()
        .child(display)
        .child(group);
    for (key, label, value) in [
        ("favorites", "Favorites", s.browse.favorites),
        ("duplicates", "Duplicates", s.browse.duplicates),
    ] {
        top = top.child(widgets::filter_button(
            k,
            format!("library-{key}"),
            label.into(),
            value,
            None,
            move |s: &mut App, _| {
                if key == "favorites" {
                    s.browse.favorites = !value
                } else {
                    s.browse.duplicates = !value
                }
            },
        ));
    }
    let mut bottom = row()
        .w_full()
        .center_y()
        .gap(FLACORA.spacing.inline)
        .flex_wrap();
    let bits: BTreeSet<_> = s
        .history
        .iter()
        .map(|e| e.audio.bits)
        .filter(|v| *v > 0)
        .collect();
    let rates: BTreeSet<_> = s
        .history
        .iter()
        .map(|e| e.audio.sample_rate)
        .filter(|v| *v > 0)
        .collect();
    for n in bits {
        let checked = s.browse.bits == Some(n);
        bottom = bottom.child(widgets::filter_button(
            k,
            format!("bits-{n}"),
            format!("{n}-bit"),
            checked,
            None,
            move |s: &mut App, _| s.browse.bits = (!checked).then_some(n),
        ));
    }
    for n in rates {
        let checked = s.browse.rate == Some(n);
        bottom = bottom.child(widgets::filter_button(
            k,
            format!("rate-{n}"),
            format!("{} kHz", n as f64 / 1000.),
            checked,
            None,
            move |s: &mut App, _| s.browse.rate = (!checked).then_some(n),
        ));
    }
    if s.browse.filtered() {
        bottom = bottom.child(widgets::button(
            k,
            "library-reset-view",
            "Clear Filters",
            Some(&icons::X),
            ButtonVariant::Ghost,
            |s: &mut App| s.browse.clear(),
        ));
    }
    card(
        k,
        "library-options",
        col()
            .w_full()
            .gap(FLACORA.spacing.inline)
            .child(top)
            .child(bottom),
    )
}

pub(super) fn headings(s: &App, entries: &[(usize, &Entry)]) -> BTreeMap<usize, String> {
    let mut headings = BTreeMap::new();
    if s.browse.group == Group::Tracks {
        return headings;
    }
    let totals = if s.browse.group == Group::Albums {
        s.album_progress()
    } else {
        Default::default()
    };
    let mut start = 0;
    while start < entries.len() {
        let e = entries[start].1;
        let album = s.browse.group == Group::Albums;
        let key = |e: &Entry| {
            if album {
                e.album_key()
            } else {
                (e.artist.to_lowercase(), String::new())
            }
        };
        let current = key(e);
        let count = entries[start..]
            .iter()
            .take_while(|(_, e)| key(e) == current)
            .count();
        let name = if album {
            let title = if e.album.is_empty() {
                "Unknown Album"
            } else {
                &e.album
            };
            format!("{title} · {}", e.album_artist())
        } else if e.artist.is_empty() {
            "Unknown Artist".to_owned()
        } else {
            e.artist.clone()
        };
        let progress = if album {
            totals.get(&current).cloned().unwrap_or_default()
        } else {
            String::new()
        };
        let total = if progress.is_empty() {
            format!("{count} tracks")
        } else {
            progress
        };
        headings.insert(start, format!("{name} · {total}"));
        start += count;
    }
    headings
}

pub(super) fn heading(k: &Kit, index: usize, label: &str) -> El {
    text(label.to_owned())
        .key(format!("library-heading-{index}"))
        .role("heading")
        .font(k.ty.body_medium)
        .color(k.c.text_strong)
        .py(FLACORA.spacing.inline)
        .truncate()
}

pub(super) fn track_actions(s: &App, k: &Kit, index: usize, entry: &Entry) -> El {
    let label = if entry.favorite {
        "Remove from Favorites"
    } else {
        "Add to Favorites"
    };
    let mut controls = row()
        .w_full()
        .gap(FLACORA.spacing.inline)
        .center_y()
        .flex_wrap()
        .child(widgets::button(
            k,
            &format!("favorite-{index}"),
            label,
            Some(if entry.favorite {
                &icons::CHECK
            } else {
                &icons::PLUS
            }),
            ButtonVariant::Outline,
            move |s: &mut App| s.toggle_favorite(index),
        ));
    if let Some(progress) = s.album_progress().remove(&entry.album_key()) {
        controls = controls.child(widgets::badge(k, progress));
    }
    if entry.flac_file().is_some() {
        controls = controls.child(widgets::button(
            k,
            &format!("edit-entry-{index}"),
            "Edit FLAC",
            Some(&icons::TAG),
            ButtonVariant::Outline,
            move |s: &mut App| s.edit_tracks(Some(index)),
        ));
    }
    let copies = s
        .history
        .iter()
        .enumerate()
        .filter(|(i, e)| *i != index && !s.entry_is_missing(e) && entry.same_recording(e))
        .count();
    if copies > 0 {
        controls = controls.child(widgets::button(
            k,
            &format!("compare-{index}"),
            &format!("Compare Copies ({})", copies + 1),
            Some(&icons::COPY),
            ButtonVariant::Outline,
            move |s: &mut App| {
                s.browse.clear();
                s.browse.duplicates = true;
                s.browse.open = true;
                s.browse.grid = false;
                s.library_service = None;
                s.library_status_filter = LibraryStatusFilter::All;
                s.search = rune::TextEdit::default();
            },
        ));
    }
    if entry.audio.bits == 16
        && let Some(target) = entry.flac_file()
    {
        let mut matched = false;
        for (other, candidate) in s.history.iter().enumerate().filter(|(_, c)| {
            c.audio.bits >= 24 && entry.same_recording(c) && !s.entry_is_missing(c)
        }) {
            let Some(source) = candidate.flac_file() else {
                continue;
            };
            let plan = crate::library::upgrade::Upgrade {
                source: source.into(),
                target: target.into(),
            };
            matched = true;
            let mut label = format!("Upgrade to {}-bit", candidate.audio.bits);
            let source_name = if candidate.service.is_empty() {
                &candidate.extension
            } else {
                &candidate.service
            };
            if !source_name.is_empty() {
                label.push_str(&format!(" · {source_name}"));
            }
            controls = controls.child(
                widgets::button(
                    k,
                    &format!("upgrade-{index}-{other}"),
                    &label,
                    Some(&icons::ARROW_UP),
                    ButtonVariant::Outline,
                    move |s: &mut App| s.browse.upgrade = Some(plan.clone()),
                )
                .help(source.to_owned()),
            );
        }
        if !matched && let Some(host) = crate::extensions::url_host(&entry.url) {
            let service = s.detect_service(&host).map(|v| v.name);
            for provider in s
                .candidates_for(&host)
                .into_iter()
                .filter(|item| s.upgrade_picks(item, service).is_some())
            {
                let id = provider.manifest.id.clone();
                controls=controls.child(widgets::button(k,&format!("try-hires-{index}-{id}"),
                    &format!("Try 24-bit · {}",provider.manifest.name),Some(&icons::CLOUD_DOWNLOAD),ButtonVariant::Outline,
                    move |s:&mut App|s.request_upgrade(index,&id))
                    .help("Request a separate 24-bit copy if available. The current file stays in place."));
            }
        }
    }
    controls
}

pub(super) fn grid(s: &App, k: &'static Kit, entries: &[(usize, &Entry)]) -> El {
    let columns = 3;
    let headings = headings(s, entries);
    let mut rows = Vec::new();
    let mut start = 0;
    while start < entries.len() {
        let end = (start + 1..(start + columns).min(entries.len()))
            .find(|i| headings.contains_key(i))
            .unwrap_or((start + columns).min(entries.len()));
        rows.push((
            headings.get(&start).cloned(),
            entries[start..end]
                .iter()
                .map(|(i, _)| *i)
                .collect::<Vec<_>>(),
        ));
        start = end;
    }
    let list = col()
        .key("library-grid")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            rows.len(),
            FLACORA.library.estimated_row_height * 2.,
            |_: &App, r| Cow::Owned(format!("grid-row-{r}")),
            move |s: &App, r| {
                let (label, indices) = &rows[r];
                let mut line = row().w_full().gap(FLACORA.spacing.inline);
                for &index in indices {
                    let Some(e) = s.history.get(index) else {
                        continue;
                    };
                    let mut art = cover(
                        k,
                        s.image(e.cover.as_deref()),
                        FLACORA.artwork.catalog_cover,
                    );
                    if let Some(path) = e.cover.clone() {
                        art = art.on_visible(move |s: &mut App, visible, _| {
                            if visible {
                                s.request_history_cover(&path)
                            }
                        });
                    }
                    let selected = s.library_selected.contains(&App::entry_selection_key(e));
                    let cell = col()
                        .w(0.)
                        .grow(1.)
                        .min_w(0.)
                        .items_center()
                        .gap(FLACORA.spacing.small)
                        .key(format!("grid-track-{index}"))
                        .role("button")
                        .label(format!("{} · {}", e.artist, e.title))
                        .focusable(true)
                        .cursor(Cursor::Pointer)
                        .radius(k.radius.md)
                        .padding(FLACORA.spacing.row)
                        .fill(if selected { k.c.layer_04 } else { k.c.layer_01 })
                        .hover(k.c.hover)
                        .on_press(move |s: &mut App| {
                            if s.library_select_mode {
                                s.toggle_library_entry_selected(index);
                                return;
                            }
                            if let Some(e) = s.history.get(index)
                                && let Some(file) = e.main_file()
                            {
                                let target = (e.date, file.to_owned());
                                s.browse.grid = false;
                                s.search = rune::TextEdit::new(&e.title);
                                s.track_inspector = None;
                                s.toggle_track_inspector(target.0, target.1);
                            }
                        })
                        .child(art)
                        .child(
                            text(e.title.clone())
                                .font(k.ty.body_medium)
                                .color(k.c.text_strong)
                                .truncate(),
                        )
                        .child(
                            text(e.artist.clone())
                                .font(k.ty.small)
                                .color(k.c.text_muted)
                                .truncate(),
                        )
                        .child(
                            text(if s.entry_is_missing(e) {
                                "Missing".into()
                            } else {
                                e.quality.clone()
                            })
                            .font(k.ty.text_xsmall)
                            .color(k.c.text_faint)
                            .truncate(),
                        );
                    line = line.child(cell);
                }
                for _ in indices.len()..columns {
                    line = line.child(el().w(0.).grow(1.));
                }
                let mut wrap = col().w_full().pb(FLACORA.spacing.inline);
                if let Some(label) = label {
                    wrap = wrap.child(heading(k, indices[0], label));
                }
                wrap.child(line)
            },
        );
    widgets::page_scroll(k, list)
}
