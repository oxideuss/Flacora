use super::*;
use crate::catalog::shelf::Action;

pub(super) fn panel(s: &App, k: &Kit) -> El {
    let tabs = widgets::segmented(
        k,
        "saved-tabs",
        crate::astryx::SegmentedControl::new(
            &["Download Later", "Playlists & Albums", "Recent Searches"],
            Some(s.catalog.shelf.tab),
        )
        .label("Saved Catalog")
        .on_pick(|s: &mut App, i, _| s.catalog.shelf.tab = i),
    );
    let mut top = row()
        .w_full()
        .gap(FLACORA.spacing.inline)
        .center_y()
        .flex_wrap()
        .child(tabs);
    let saved = &s.settings.saved;
    let mut rows = col().w_full().gap(FLACORA.spacing.inline);
    if s.catalog.shelf.tab == 2 {
        if !saved.searches.is_empty() {
            top = top.child(widgets::button(
                k,
                "clear-searches",
                "Clear History",
                Some(&icons::TRASH_2),
                ButtonVariant::Ghost,
                |s: &mut App| {
                    s.settings.saved.searches.clear();
                    s.save_settings();
                },
            ));
        }
        for (index, term) in saved.searches.iter().enumerate() {
            let query = term.clone();
            rows = rows.child(
                widgets::button(
                    k,
                    &format!("recent-{index}"),
                    term,
                    Some(&icons::SEARCH),
                    ButtonVariant::Ghost,
                    move |s: &mut App| {
                        s.catalog.input = rune::TextEdit::new(&query);
                        s.catalog.shelf.open = false;
                        s.submit_catalog();
                    },
                )
                .self_start(),
            );
        }
    } else {
        let watches = s.catalog.shelf.tab == 1;
        let records = if watches {
            &saved.collections
        } else {
            &saved.later
        };
        if !watches && !records.is_empty() {
            top = top.child(widgets::button(
                k,
                "later-all",
                "To Downloads",
                Some(&icons::ARROW_RIGHT),
                ButtonVariant::Submit,
                App::prepare_later,
            ));
        }
        for (i, item) in records.iter().enumerate() {
            let url = item.url.clone();
            let title = if watches {
                format!("{} · {} tracks", item.title, item.tracks.len())
            } else {
                item.title.clone()
            };
            let open = widgets::button(
                k,
                &format!("saved-open-{i}"),
                if watches { "Sync" } else { "To Downloads" },
                Some(if watches {
                    &icons::REFRESH_CW
                } else {
                    &icons::ARROW_RIGHT
                }),
                ButtonVariant::Outline,
                move |s: &mut App| {
                    if watches {
                        s.sync_collection(i);
                    } else {
                        let draft = s.url.text.trim();
                        if !draft.split_whitespace().any(|v| v == url) {
                            s.url = rune::TextEdit::new(format!("{draft} {url}").trim());
                        }
                        s.page = Page::Downloads;
                        s.batch_destination = None;
                    }
                },
            );
            let remove = widgets::danger_icon_button(
                k,
                &format!("saved-remove-{i}"),
                &icons::X,
                "Remove from Saved",
                move |s: &mut App| {
                    let list = if watches {
                        &mut s.settings.saved.collections
                    } else {
                        &mut s.settings.saved.later
                    };
                    if i < list.len() {
                        list.remove(i);
                        s.save_settings();
                    }
                },
            );
            rows = rows.child(
                row()
                    .key(format!("saved-{i}"))
                    .w_full()
                    .center_y()
                    .gap(FLACORA.spacing.inline)
                    .child(
                        text(title)
                            .font(k.ty.body_medium)
                            .color(k.c.text_strong)
                            .grow(1.)
                            .min_w(0.)
                            .truncate()
                            .help(item.url.clone()),
                    )
                    .child(open)
                    .child(remove),
            );
        }
    }
    let (count, hint) = match s.catalog.shelf.tab {
        2 => (
            saved.searches.len(),
            "Your recent searches will appear here.",
        ),
        1 => (
            saved.collections.len(),
            "Open a playlist or album and choose Save Collection to check for new tracks later.",
        ),
        _ => (
            saved.later.len(),
            "Use the clock beside a catalog track to save it for later.",
        ),
    };
    if count == 0 {
        rows = rows.child(text(hint).font(k.ty.body).color(k.c.text_muted).wrap());
    }
    col()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .gap(FLACORA.spacing.section)
        .child(top)
        .child(widgets::page_scroll(k, rows))
}

pub(super) fn collection(s: &App, k: &Kit, result: &ResultPage) -> El {
    let url = s.catalog.collection_url().unwrap_or_default();
    let saved = s.settings.saved.collections.iter().any(|w| w.url == url);
    let mut bar = row()
        .key("collection-actions")
        .w_full()
        .center_y()
        .gap(FLACORA.spacing.inline)
        .flex_wrap();
    let library = s.library_url_set();
    let count = result
        .items
        .iter()
        .filter(|i| i.kind == Kind::Track && library.contains(&crate::destination::canonical(&i.url)))
        .count();
    let total = result
        .items
        .iter()
        .filter(|i| i.kind == Kind::Track)
        .count();
    let label = if result.next.is_some() {
        format!("{count}/{total} loaded in Library")
    } else {
        format!("{count}/{total} in Library")
    };
    bar = bar
        .child(
            text(label)
                .font(k.ty.small_medium)
                .color(k.c.text_muted)
                .grow(1.)
                .min_w(0.),
        )
        .child(
            widgets::button(
                k,
                "catalog-missing",
                "Download Missing",
                Some(&icons::DOWNLOAD),
                ButtonVariant::Outline,
                |s: &mut App| s.collect_catalog(Action::Missing),
            )
            .disabled(s.catalog.busy() || (total == count && result.next.is_none())),
        )
        .child(
            widgets::button(
                k,
                "catalog-save-list",
                if saved {
                    "Check for Updates"
                } else {
                    "Save Collection"
                },
                Some(&icons::REFRESH_CW),
                ButtonVariant::Outline,
                move |s: &mut App| {
                    if saved {
                        if let Some(i) = s
                            .settings
                            .saved
                            .collections
                            .iter()
                            .position(|b| Some(b.url.as_str()) == s.catalog.collection_url())
                        {
                            s.sync_collection(i);
                        }
                    } else {
                        s.collect_catalog(Action::Save);
                    }
                },
            )
            .disabled(s.catalog.busy()),
        );
    if count > 0 {
        bar = bar.child(
            Button::new("M3U8")
                .icon(&icons::FILE_UP)
                .variant(ButtonVariant::Ghost)
                .help("Export available tracks in catalog order")
                .on_press_tx(App::export_catalog_playlist)
                .action()
                .build(k)
                .key("catalog-export")
                .disabled(result.next.is_some()),
        );
    }
    if let Some(message) = &s.catalog.shelf.updates {
        bar = bar.child(
            text(message.clone())
                .key("catalog-added")
                .font(k.ty.small)
                .color(k.c.info.fg),
        );
    }
    bar
}
