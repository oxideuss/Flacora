//! The catalog browser: provider picker, search or link field, home feed, results by kind,
//! collections with back navigation, track selection and the saved shelf.

mod shelf;

use super::icons::{self, Lucide};
use super::kit::{self, As, Tone, Variant, pal};
use super::theme;
use crate::app::{App, Page};
use crate::catalog::{Item, Kind, Loading, ResultPage};
use crate::compat::{Image, TextEdit, Tx};
use crate::services;
use cpui::{Bitmap, Response, Sizing, Ui};
use std::collections::BTreeMap;

/// Width of a card in a feed shelf.
const TILE: f32 = 150.0;
/// Smallest column of the album and artist grids.
const GRID_MIN: f32 = 150.0;
/// Cover size in list rows.
const ROW_ART: f32 = theme::LEAD;

/// What a click inside a list asked for, applied once the list is built.
enum Intent {
    Toggle(String),
    Open(String),
    Quick(String, String),
    Later(usize),
    Artwork(String),
}

fn provider_display_name(name: &str) -> &str {
    name.strip_suffix(" Web").unwrap_or(name)
}

pub fn page(s: &mut App, ui: &mut Ui<'_>, tx: &mut Tx) {
    kit::page(ui, "catalog-page", None, |_| {}, |ui| {
        if s.catalog.shelf.open {
            shelf::panel(s, ui);
        } else {
            body(s, ui, tx);
        }
    });
}

/// Opens the saved shelf; its label counts the tracks kept for later. Returns whether it was pressed.
fn saved_button(s: &App, ui: &mut Ui<'_>) -> bool {
    let waiting = s.settings.saved.later.len();
    let label = if waiting > 0 { format!("Saved ({waiting})") } else { "Saved".to_owned() };
    kit::button(ui, "catalog-saved", &label, Some(icons::BOOKMARK), Variant::Outline).clicked()
}

fn body(s: &mut App, ui: &mut Ui<'_>, tx: &mut Tx) {
    let p = pal();
    if !s.loaded {
        ui.key("catalog-loading", |ui| {
            ui.row().gap(8).items_center().children(|ui| {
                ui.spinner().size(14);
                ui.text("Loading Catalog…").text_sm().text_color(p.text_muted);
            });
        });
        skeleton(ui, Loading::Home);
        return;
    }
    if s.catalog_providers().next().is_none() {
        let outdated = s.installed.iter().any(|item| item.manifest.catalog && item.manifest.requires_update());
        let (title, detail) = if outdated {
            ("Update Required", "Install an updated catalog extension for your music service.")
        } else {
            ("Install a Catalog Extension", "Install a catalog extension for your music service.")
        };
        let detail = s.catalog.error.clone().unwrap_or_else(|| detail.to_owned());
        let (mut install, mut saved) = (false, false);
        ui.key("catalog-empty", |ui| {
            kit::empty(ui, icons::SEARCH, title, &detail, |ui| {
                install = kit::button(ui, "catalog-install", "Go to Extensions", Some(icons::PUZZLE), Variant::Primary).clicked();
                saved = saved_button(s, ui);
            });
        });
        if saved {
            s.catalog.shelf.open = true;
        }
        if install {
            s.page = Page::Extensions;
        }
        return;
    }
    controls(s, ui);
    status(s, ui);
    error(s, ui);
    match s.catalog.result.clone() {
        Some(result) => results(s, ui, tx, &result),
        None if s.catalog.busy() => skeleton(ui, s.catalog.loading().unwrap_or(Loading::Open)),
        None if s.catalog.error.is_none() => {
            ui.key("catalog-idle", |ui| {
                kit::empty(
                    ui,
                    icons::SEARCH,
                    "Browse Music Catalogs",
                    "",
                    |_| {},
                );
            });
        }
        None => {}
    }
}

/// The search field, Go and Saved, then the provider choices.
fn controls(s: &mut App, ui: &mut Ui<'_>) {
    let p = pal();
    let providers: Vec<(String, String, Option<Bitmap>)> = s
        .catalog_providers()
        .map(|provider| {
            let label = provider_display_name(&provider.manifest.name).to_owned();
            let logo = services::by_name(&label).and_then(|svc| s.provider_logos.get(svc.key)).and_then(Image::bitmap);
            (provider.manifest.id.clone(), label, logo)
        })
        .collect();
    let current = s.chosen_catalog_provider().map(|p| p.manifest.id.clone());
    let can_submit = !s.catalog.input.text.trim().is_empty() && s.importing == 0;
    let (mut submit, mut pick, mut saved) = (false, None, false);
    ui.key("catalog-controls", |ui| {
        ui.column().w_fill().gap(10).px(12).py(10).bg(p.group).border(1, p.separator).rounded(theme::RADIUS_GROUP).children(|ui| {
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                let field = kit::text_field(ui, "catalog-input", &mut s.catalog.input, "Search or Paste a Music Link…", Some(icons::SEARCH));
                if field.submitted() && can_submit {
                    submit = true;
                }
                if !s.catalog.input.text.is_empty() && kit::icon_button(ui, "catalog-clear-input", icons::X, "Clear Search").clicked() {
                    s.catalog.input.clear();
                    kit::request_focus("catalog-input");
                }
                if kit::button_if(ui, "catalog-submit", "Go", Some(icons::ARROW_RIGHT), Variant::Primary, can_submit) {
                    submit = true;
                }
                saved = saved_button(s, ui);
            });
            ui.key("catalog-providers", |ui| {
                kit::choices(ui, "Platform", |ui| {
                    let platforms = ui.row().w_fill().gap(6).items_center().flex_wrap().children_with_response(|ui| {
                        // One line: with no room for every name, only the chosen platform keeps its own.
                        let named = kit::chips_fit(providers.iter().map(|(_, label, _)| label.as_str()), 6.0, ui.available_width());
                        for (id, label, logo) in &providers {
                            let on = current.as_deref() == Some(id.as_str());
                            let key = format!("catalog-provider-{id}");
                            let pressed = match logo {
                                Some(logo) if !named && !on => kit::chip_picture(ui, &key, label, logo),
                                _ => kit::chip(ui, &key, label, logo.as_ref(), on),
                            };
                            if pressed && !on {
                                pick = Some(id.clone());
                            }
                        }
                    });
                    platforms.1
                });
            });
        });
    });
    if submit {
        s.submit_catalog();
    }
    if let Some(id) = pick {
        s.choose_catalog_provider(id);
    }
    if saved {
        s.catalog.shelf.open = true;
    }
}

fn status(s: &mut App, ui: &mut Ui<'_>) {
    if !s.catalog.busy() {
        return;
    }
    let p = pal();
    let mut cancel = false;
    ui.key("catalog-status", |ui| {
        ui.row().w_fill().gap(8).items_center().children(|ui| {
            ui.spinner().size(14);
            ui.text("Loading Catalog…").text_sm().text_color(p.text_muted);
            ui.spacer();
            cancel = kit::button(ui, "catalog-cancel", "Cancel", Some(icons::X), Variant::Ghost).clicked();
        });
    });
    if cancel {
        s.catalog.cancel();
    }
}

fn error(s: &mut App, ui: &mut Ui<'_>) {
    let Some(error) = s.catalog.error.clone() else { return };
    let missing_extension = error == crate::catalog::MISSING_CATALOG_EXTENSION;
    let outdated = error == crate::extensions::PACKAGE_UPDATE_REQUIRED;
    let title = if outdated {
        "Update Required"
    } else if missing_extension {
        "Catalog Extension Required"
    } else {
        "Catalog Request Failed"
    };
    let can_retry = s.catalog.can_retry();
    let (mut extensions, mut retry) = (false, false);
    ui.key("catalog-error", |ui| {
        kit::banner(ui, "catalog-error-banner", if missing_extension { Tone::Warning } else { Tone::Error }, title, &error, |ui| {
            if missing_extension || outdated {
                extensions = kit::button(ui, "catalog-open-extensions", "Go to Extensions", Some(icons::PUZZLE), Variant::Outline).clicked();
            } else if can_retry {
                retry = kit::button(ui, "catalog-retry", "Try Again", Some(icons::REFRESH_CW), Variant::Outline).clicked();
            }
        });
    });
    if extensions {
        s.page = Page::Extensions;
    }
    if retry {
        s.retry_catalog();
    }
}

/// Placeholders in the shape of the page on its way: the header, then shelves of cards for a
/// feed, track rows and a card grid for a search, or track rows for a link.
fn skeleton(ui: &mut Ui<'_>, loading: Loading) {
    ui.key("catalog-skeleton", |ui| {
        ui.column().w_fill().gap(14).children(|ui| {
            ui.row().h(theme::CONTROL).gap(8).items_center().children(|ui| {
                ui.skeleton().w(180).h(18);
                ui.skeleton().w(52).h(12);
            });
            ui.column().w_fill().gap(18).children(|ui| match loading {
                Loading::Home => {
                    for _ in 0..2 {
                        skeleton_section(ui, |ui| {
                            ui.row().w_fill().gap(10).pb(6).overflow_hidden().children(|ui| {
                                for _ in 0..8 {
                                    skeleton_card(ui, Some(TILE));
                                }
                            });
                        });
                    }
                }
                Loading::Search => {
                    skeleton_section(ui, |ui| skeleton_rows(ui, 3));
                    skeleton_section(ui, |ui| {
                        ui.grid(GRID_MIN).w_fill().gap(10).children(|ui| {
                            for _ in 0..4 {
                                skeleton_card(ui, None);
                            }
                        });
                    });
                }
                Loading::Open => skeleton_section(ui, |ui| skeleton_rows(ui, 6)),
            });
        });
    });
}

/// A section's label, then its content.
fn skeleton_section(ui: &mut Ui<'_>, content: impl FnOnce(&mut Ui<'_>)) {
    ui.column().w_fill().gap(8).children(|ui| {
        ui.skeleton().w(96).h(12);
        content(ui);
    });
}

/// A card as [`card`] draws it: square art, a title and a detail line.
fn skeleton_card(ui: &mut Ui<'_>, width: Option<f32>) {
    let p = pal();
    ui.column()
        .when_some(width, |c, w| c.w(w))
        .when(width.is_none(), |c| c.w_fill())
        .p(8)
        .gap(6)
        .rounded(theme::RADIUS_GROUP)
        .bg(p.group)
        .border(1, p.separator)
        .children(|ui| {
            // A skeleton keeps one line's height; the square comes from its container.
            ui.row().w_fill().aspect_ratio(1.0).max_h(1.0e6).children(|ui| {
                ui.skeleton().size(Sizing::Percent(1.0), Sizing::Percent(1.0)).rounded(theme::RADIUS_ROW);
            });
            ui.skeleton().w(Sizing::Percent(0.75)).h(12);
            ui.skeleton().w(Sizing::Percent(0.5)).h(10);
        });
}

/// Track rows as [`track_row`] draws them: checkbox, art, title and artist, then the row's buttons.
fn skeleton_rows(ui: &mut Ui<'_>, count: usize) {
    kit::group(ui, |ui| {
        for i in 0..count {
            if i > 0 {
                kit::separator(ui);
            }
            ui.row().w_fill().min_h(theme::ROW_TALL).px(12).py(7).gap(12).items_center().children(|ui| {
                ui.skeleton().size(16, 16).rounded(4);
                ui.skeleton().size(ROW_ART, ROW_ART).rounded(theme::RADIUS_ROW);
                ui.column().w_fill().gap(6).children(|ui| {
                    ui.skeleton().w(Sizing::Percent(0.35)).h(12);
                    ui.skeleton().w(Sizing::Percent(0.2)).h(10);
                });
                ui.skeleton().size(16, 16).rounded_full();
                ui.skeleton().size(16, 16).rounded_full();
            });
        }
    });
}

fn results(s: &mut App, ui: &mut Ui<'_>, tx: &mut Tx, result: &ResultPage) {
    let p = pal();
    let track_urls: Vec<&str> = result.items.iter().filter(|i| i.kind == Kind::Track).map(|i| i.url.as_str()).collect();
    let only = s.catalog.only_on(result);
    let tracks = !track_urls.is_empty() && only.is_none_or(|kind| kind == Kind::Track);
    let all_selected = tracks && track_urls.iter().all(|url| s.catalog.selected.contains(*url));
    let selected = s.catalog.selected.len();
    let home = s.catalog.showing_home();
    let cover = result.artwork.as_deref().map(|url| (url.to_owned(), s.catalog.artwork(url).cloned()));
    let mut intents = Vec::new();
    let (mut select_all, mut clear, mut use_tracks, mut more) = (false, false, false, false);
    let mut pick = None;

    ui.key("catalog-result-page", |ui| {
        ui.column().w_fill().gap(14).children(|ui| {
            // Header: cover, title, counts and selection actions.
            ui.row().w_fill().min_h(theme::CONTROL).gap(12).items_center().children(|ui| {
                if let Some((url, image)) = &cover {
                    let r = art(ui, "catalog-cover", image.as_ref(), icons::DISC, 56.0, false);
                    if image.is_none() {
                        want_art(ui, &r, url, 0, &mut intents);
                    }
                }
                ui.row().w_fill().layout_priority(0.5).children(|ui| {
                    kit::on_baseline(ui, |ui| {
                        ui.text(&result.title).text_size(16).font_semibold().text_color(p.text).truncate().layout_priority(0.5);
                        ui.text(count_label(result)).text_sm().text_color(p.text_muted);
                    });
                });
                if tracks {
                    let (label, glyph) = if all_selected { ("Clear Selection", icons::X) } else { ("Select Loaded Tracks", icons::LIST_CHECKS) };
                    select_all = kit::button(ui, "catalog-select-all", label, Some(glyph), Variant::Outline).clicked();
                }
                if selected > 0 {
                    if !all_selected {
                        clear = kit::button(ui, "catalog-clear-selection", "Clear", Some(icons::X), Variant::Ghost).clicked();
                    }
                    use_tracks = kit::button(ui, "catalog-use", &format!("To Downloads ({selected})"), Some(icons::ARROW_RIGHT), Variant::Primary).clicked();
                }
            });
            if tracks && s.catalog.collection_url().is_some() {
                shelf::collection(s, ui, tx, result);
            }
            if !result.note.is_empty() {
                ui.text(&result.note).text_sm().text_color(p.text_muted);
            }
            if !home && result.kinds().count() > 1 {
                pick = kind_chips(ui, result, only);
            }
            let key = if home { "catalog-feed" } else { "catalog-results" };
            ui.key(key, |ui| {
                ui.column().w_fill().gap(18).children(|ui| {
                    if home && !result.items.is_empty() {
                        feed(s, ui, result, &mut intents);
                    } else {
                        by_kind(s, ui, result, only, &mut intents);
                    }
                });
            });
            if result.next.is_some() && !s.catalog.busy() {
                ui.row().w_fill().center().children(|ui| {
                    more = kit::button(ui, "catalog-more", "Load More", Some(icons::CHEVRON_DOWN), Variant::Outline).clicked();
                });
            }
        });
    });

    if select_all {
        if all_selected {
            s.catalog.selected.clear();
        } else {
            for url in track_urls {
                s.catalog.selected.insert(url.to_owned());
            }
        }
    }
    if clear {
        s.catalog.selected.clear();
    }
    if let Some(kind) = pick {
        s.catalog.only = kind;
    }
    apply(s, intents);
    if use_tracks {
        s.prepare_catalog_tracks();
    }
    if more {
        s.catalog_more();
    }
}

/// The choices of what to show: everything, or one kind. Returns the one just picked.
fn kind_chips(ui: &mut Ui<'_>, result: &ResultPage, only: Option<Kind>) -> Option<Option<Kind>> {
    let mut picked = None;
    ui.key("catalog-kinds", |ui| {
        kit::choices(ui, "Show", |ui| {
            let kinds = ui.row().w_fill().gap(6).items_center().flex_wrap().children_with_response(|ui| {
                for kind in std::iter::once(None).chain(result.kinds().map(Some)) {
                    let label = kind.map_or("All", Kind::plural);
                    if kit::chip(ui, &format!("catalog-kind-{}", label.to_lowercase()), label, None, kind == only) && kind != only {
                        picked = Some(kind);
                    }
                }
            });
            kinds.1
        });
    });
    picked
}

fn apply(s: &mut App, intents: Vec<Intent>) {
    for intent in intents {
        match intent {
            Intent::Toggle(url) => {
                if !s.catalog.selected.remove(&url) {
                    s.catalog.selected.insert(url);
                }
            }
            Intent::Open(url) => s.open_catalog(url, true),
            Intent::Quick(url, title) => s.quick_queue_catalog_track(url, title),
            Intent::Later(index) => s.save_later(index),
            Intent::Artwork(url) => s.request_catalog_artwork(&url),
        }
    }
}

fn count_label(result: &ResultPage) -> String {
    let n = result.items.len();
    let more = if result.next.is_some() { "+" } else { "" };
    if n == 1 { "1 Item".to_owned() } else { format!("{n}{more} Items") }
}

fn item_icon(kind: Kind) -> Lucide {
    match kind {
        Kind::Track => icons::MUSIC,
        Kind::Album => icons::DISC,
        Kind::Playlist => icons::LIST_MUSIC,
        Kind::Artist => icons::USER_ROUND,
    }
}

/// Artwork in a square (or a circle for artists), with a placeholder icon while there is none.
fn art(ui: &mut Ui<'_>, key: &str, image: Option<&Image>, glyph: Lucide, size: f32, round: bool) -> Response {
    let p = pal();
    let bitmap = image.and_then(Image::bitmap);
    let radius = if round { size / 2.0 } else { theme::RADIUS_ROW };
    let response = ui.key(key, |ui| {
        ui.row()
            .size(size, size)
            .rounded(radius)
            .overflow_hidden()
            .bg(p.hover)
            .center()
            .children_with_response(|ui| match &bitmap {
                Some(bitmap) => {
                    ui.image(bitmap).size(size, size);
                }
                None => kit::icon(ui, glyph, (size * 0.4).clamp(12.0, 44.0), p.text_dim),
            })
            .1
    });
    kit::mark(key, &response);
    response
}

/// Asks for artwork once its placeholder shows in the window. Until laid out, only the first
/// items ask, so a long page does not fetch everything at once.
fn want_art(ui: &mut Ui<'_>, placeholder: &Response, url: &str, index: usize, intents: &mut Vec<Intent>) {
    let rect = placeholder.rect();
    let (w, h) = ui.window_size();
    let shown = if rect.w <= 0.0 {
        ui.request_repaint();
        index < 24
    } else {
        rect.x < w && rect.x + rect.w > 0.0 && rect.y < h && rect.y + rect.h > 0.0
    };
    if shown {
        intents.push(Intent::Artwork(url.to_owned()));
    }
}

fn artwork_of(s: &App, item: &Item) -> Option<Image> {
    item.artwork.as_deref().and_then(|url| s.catalog.artwork(url)).cloned()
}

/// Item art that asks for its image when visible.
fn item_art(s: &App, ui: &mut Ui<'_>, key: &str, item: &Item, index: usize, size: f32, intents: &mut Vec<Intent>) {
    let image = artwork_of(s, item);
    let response = art(ui, key, image.as_ref(), item_icon(item.kind), size, item.kind == Kind::Artist);
    if image.is_none()
        && let Some(url) = &item.artwork
    {
        want_art(ui, &response, url, index, intents);
    }
}

/// Search and collection results: tracks as a list, the other kinds as card grids.
fn by_kind(s: &App, ui: &mut Ui<'_>, result: &ResultPage, only: Option<Kind>, intents: &mut Vec<Intent>) {
    let p = pal();
    if result.items.is_empty() {
        ui.key("catalog-no-items", |ui| {
            kit::empty(ui, icons::SEARCH, "No Items Found", "Try another search or open a different link.", |_| {});
        });
        return;
    }
    let library = s.library_url_set();
    for kind in result.kinds().filter(|kind| only.is_none_or(|only| only == *kind)) {
        let items: Vec<(usize, &Item)> = result.items.iter().enumerate().filter(|(_, i)| i.kind == kind).collect();
        ui.key(("catalog-kind", kind.plural()), |ui| {
            ui.column().w_fill().gap(8).children(|ui| {
                ui.row().w_fill().gap(6).items_center().children(|ui| {
                    kit::icon(ui, item_icon(kind), 14.0, p.text_muted);
                    kit::on_baseline(ui, |ui| {
                        kit::section_label(ui, kind.plural());
                        ui.text(items.len()).text_sm().text_color(p.text_dim);
                    });
                });
                if kind == Kind::Track {
                    ui.key("catalog-rows", |ui| {
                        kit::group(ui, |ui| {
                            for (n, (index, item)) in items.iter().enumerate() {
                                if n > 0 {
                                    kit::separator(ui);
                                }
                                let in_library = library.contains(&crate::destination::canonical(&item.url));
                                ui.key(item.url.as_str(), |ui| track_row(s, ui, *index, item, in_library, intents));
                            }
                        });
                    });
                } else {
                    ui.grid(GRID_MIN).w_fill().gap(10).children(|ui| {
                        for (index, item) in &items {
                            ui.key(item.url.as_str(), |ui| {
                                card(s, ui, &format!("catalog-item-{index}"), *index, item, None, intents);
                            });
                        }
                    });
                }
            });
        });
    }
}

fn track_row(s: &App, ui: &mut Ui<'_>, index: usize, item: &Item, in_library: bool, intents: &mut Vec<Intent>) {
    let p = pal();
    let selected = s.catalog.selected.contains(&item.url);
    let saved = s.settings.saved.later.iter().any(|b| b.url == item.url);
    let busy = s.importing > 0;
    ui.row()
        .w_fill()
        .min_h(theme::ROW_TALL)
        .px(12)
        .py(7)
        .gap(12)
        .items_center()
        .when(selected, |c| c.bg(p.selected))
        .hover(|st| st.bg(if selected { p.selected } else { p.hover }))
        .children(|ui| {
            let mut on = selected;
            let toggled = kit::keyed(ui, format!("catalog-item-{index}"), |ui| ui.checkbox(&mut on, "").aria_label(format!("Select {}", item.title)).response());
            if toggled.changed() {
                intents.push(Intent::Toggle(item.url.clone()));
            }
            item_art(s, ui, &format!("catalog-artwork-{index}"), item, index, ROW_ART, intents);
            ui.column().w_fill().gap(2).layout_priority(0.5).children(|ui| {
                ui.text(&item.title).font_medium().text_color(p.text).truncate();
                let detail = if item.detail.is_empty() { item.kind.label().to_owned() } else { item.detail.clone() };
                ui.text(detail).text_sm().text_color(p.text_muted).truncate();
            });
            if in_library {
                ui.key(format!("catalog-in-library-{index}"), |ui| kit::pill_icon(ui, icons::CIRCLE_CHECK, "In Library", Tone::Success));
            }
            let (glyph, label) = if saved { (icons::BOOKMARK_FILLED, "Remove from Download Later") } else { (icons::BOOKMARK, "Download Later") };
            let tint = if saved { p.accent } else { p.text_muted };
            if kit::icon_button_tinted(ui, &format!("later-{index}"), glyph, label, tint).clicked() {
                intents.push(Intent::Later(index));
            }
            if kit::icon_button_if(ui, &format!("catalog-quick-{index}"), icons::PLUS, "Quick Queue to Downloads", p.text_muted, !busy).clicked() {
                intents.push(Intent::Quick(item.url.clone(), item.title.clone()));
            }
        });
}

/// A cover card. Tracks toggle their selection; other kinds open. `width` fixes the card's
/// width in shelves; in grids it fills its cell.
fn card(s: &App, ui: &mut Ui<'_>, key: &str, index: usize, item: &Item, width: Option<f32>, intents: &mut Vec<Intent>) {
    let p = pal();
    let selected = item.kind == Kind::Track && s.catalog.selected.contains(&item.url);
    let image = artwork_of(s, item);
    let round = item.kind == Kind::Artist;
    let bitmap = image.as_ref().and_then(Image::bitmap);
    let mut art_response = None;
    let detail = if item.detail.is_empty() { item.kind.label() } else { item.detail.as_str() };
    let what = if item.kind == Kind::Track { As::Toggle(selected) } else { As::Button };
    let response = kit::keyed(ui, key, |ui| {
        let area = ui
            .column()
            .when_some(width, |c, w| c.w(w))
            .when(width.is_none(), |c| c.w_fill())
            .p(8)
            .gap(6)
            .rounded(theme::RADIUS_GROUP)
            .bg(p.group)
            .border(1, if selected { p.accent } else { p.separator })
            .hover(|st| st.bg(p.press_over(p.group)));
        kit::press(area, what, theme::RADIUS_GROUP, format_args!("{}, {detail}", item.title), |ui| {
            let r = ui
                .row()
                .w_fill()
                .aspect_ratio(1.0)
                .rounded(if round { 999.0 } else { theme::RADIUS_ROW })
                .max_h(1.0e6)
                .overflow_hidden()
                .bg(p.hover)
                .center()
                .children_with_response(|ui| match &bitmap {
                    Some(bitmap) => {
                        ui.image(bitmap).size(Sizing::Percent(1.0), Sizing::Percent(1.0));
                    }
                    None => kit::icon(ui, item_icon(item.kind), 34.0, p.text_dim),
                })
                .1;
            art_response = Some(r);
            ui.row().w_fill().gap(4).items_center().children(|ui| {
                ui.text(&item.title).font_medium().text_color(p.text).truncate().w_fill();
                if selected {
                    kit::icon(ui, icons::CIRCLE_CHECK, 14.0, p.accent);
                }
            });
            ui.text(detail).text_sm().text_color(p.text_muted).truncate();
        })
    });
    if response.clicked() {
        intents.push(if item.kind == Kind::Track { Intent::Toggle(item.url.clone()) } else { Intent::Open(item.url.clone()) });
    }
    if image.is_none()
        && let (Some(url), Some(r)) = (&item.artwork, &art_response)
    {
        want_art(ui, r, url, index, intents);
    }
}

/// The provider's home feed: horizontal shelves of cards.
fn feed(s: &App, ui: &mut Ui<'_>, result: &ResultPage, intents: &mut Vec<Intent>) {
    let shelves: Vec<(&str, Vec<(usize, &Item)>)> = if result.sections.is_empty() {
        [Kind::Track, Kind::Album, Kind::Playlist, Kind::Artist]
            .into_iter()
            .map(|kind| (kind.plural(), result.items.iter().enumerate().filter(|(_, i)| i.kind == kind).collect()))
            .collect()
    } else {
        let items: BTreeMap<&str, (usize, &Item)> = result.items.iter().enumerate().map(|(i, item)| (item.url.as_str(), (i, item))).collect();
        result
            .sections
            .iter()
            .map(|section| (section.title.as_str(), section.urls.iter().filter_map(|url| items.get(url.as_str()).copied()).collect()))
            .collect()
    };
    for (index, (title, items)) in shelves.into_iter().filter(|(_, items)| !items.is_empty()).enumerate() {
        let key = format!("catalog-shelf-{index}");
        let mut step = 0.0f32;
        ui.key(&key, |ui| {
            ui.column().w_fill().gap(8).children(|ui| {
                ui.row().w_fill().gap(4).items_center().children(|ui| {
                    ui.row().w_fill().children(|ui| kit::section_label(ui, title));
                    if items.len() > 1 {
                        if kit::icon_button(ui, &format!("{key}-prev"), icons::CHEVRON_LEFT, "Scroll Left").clicked() {
                            step = -1.0;
                        }
                        if kit::icon_button(ui, &format!("{key}-next"), icons::CHEVRON_RIGHT, "Scroll Right").clicked() {
                            step = 1.0;
                        }
                    }
                });
                let (_, area) = ui.scroll().flex_row().w_fill().children_with_response(|ui| {
                    ui.row().gap(10).pb(6).children(|ui| {
                        for (item_index, (i, item)) in items.iter().enumerate() {
                            card(s, ui, &format!("catalog-feed-item-{index}-{item_index}"), *i, item, Some(TILE), intents);
                        }
                    });
                });
                if step != 0.0
                    && let Some(m) = ui.scroll_metrics(&area)
                {
                    let to = (m.offset + step * m.viewport * 0.8).clamp(0.0, m.max_offset());
                    ui.set_scroll_offset(&area, to);
                }
            });
        });
    }
}
