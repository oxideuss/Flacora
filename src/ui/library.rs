//! Library: every finished download, newest first. One virtual list holds the controls, album
//! headings and track rows (or grid rows), so large libraries only build what is in view.

mod browse;
mod editor;
mod overlays;

use super::icons::{self, Lucide};
use super::kit::{self, As, Tone, Variant, pal};
use super::theme;
use crate::app::{App, LibrarySort, LibraryStatusFilter, Page};
use crate::compat::{TextEdit, Tx};
use crate::library::Entry;
use cpui::{Ui};

pub(super) const SLIDERS: Lucide = Lucide::new(
    "sliders-horizontal",
    r#"<path d="M10 5H3"/><path d="M12 19H3"/><path d="M14 3v4"/><path d="M16 17v4"/><path d="M21 12h-9"/><path d="M21 19h-5"/><path d="M21 5h-7"/><path d="M8 10v4"/><path d="M8 12H3"/>"#,
);
pub(super) const FOLDER_PLUS: Lucide = Lucide::new(
    "folder-plus",
    r#"<path d="M12 10v6"/><path d="M9 13h6"/><path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"/>"#,
);
pub(super) const PENCIL: Lucide = Lucide::new(
    "pencil",
    r#"<path d="M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z"/><path d="m15 5 4 4"/>"#,
);
pub(super) const FOLDER_SEARCH: Lucide = Lucide::new(
    "folder-search",
    r#"<path d="M10.7 20H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H20a2 2 0 0 1 2 2v4.1"/><path d="m21 21-1.9-1.9"/><circle cx="17" cy="17" r="3"/>"#,
);

/// A change asked for while widgets borrow the app; applied after the frame's widgets.
type Act = Box<dyn FnOnce(&mut App, &mut Tx)>;

#[derive(Default)]
pub(super) struct Acts(Vec<Act>);

impl Acts {
    pub(super) fn push(&mut self, f: impl FnOnce(&mut App, &mut Tx) + 'static) {
        self.0.push(Box::new(f));
    }

    fn apply(self, s: &mut App, tx: &mut Tx) {
        for f in self.0 {
            f(s, tx);
        }
    }
}

const COVER: f32 = theme::LEAD;
/// The width of a row's time column, wide enough for "Nov 24" and "Nov ’25".
const TIME: f32 = 40.0;

thread_local! {
    /// The row under the pointer last frame: its cover shows the play button.
    static HOVERED_ROW: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}
const GAP: f32 = 12.0;
const TILE_MIN: f32 = 150.0;

/// One row of the page's virtual list.
pub(super) enum Row {
    Controls,
    Loading,
    Empty,
    NoMatch,
    Heading(usize, String),
    Entry { index: usize, first: bool, last: bool },
    Grid { indices: Vec<usize>, columns: usize, tile: f32 },
    End,
}

pub fn page(s: &mut App, ui: &mut Ui<'_>, tx: &mut Tx) {
    let mut acts = Acts::default();
    let now = crate::jobs::now();
    ui.key("library-page", |ui| {
        ui.column().fill().children(|ui| {
            kit::fit_page(ui);
            header(s, ui, &mut acts);
            let width = (ui.available_width() - 2.0 * kit::page_side()).max(200.0);
            let rows = rows(s, width);
            let app: &App = s;
            let acts = &mut acts;
            ui.list(rows.len())
                .estimated_row_height(theme::ROW_TALL)
                .fill()
                .row_key(|r| row_key(app, &rows[r]))
                .show(|ui, r| match &rows[r] {
                    Row::Controls => controls(app, ui, acts),
                    Row::Loading => loading(ui),
                    Row::Empty => empty(ui, acts),
                    Row::NoMatch => no_match(ui, acts),
                    Row::Heading(index, label) => browse::heading(ui, *index, label),
                    Row::Entry { index, first, last } => slice(ui, *first, *last, |ui| entry_row(app, ui, acts, *index, now)),
                    Row::Grid { indices, columns, tile } => browse::grid_row(app, ui, acts, indices, *columns, *tile),
                    Row::End => {
                        ui.row().w_fill().h(theme::PAGE_PAD).children(|_| {});
                    }
                });
        });
    });
    overlays::show(s, ui, &mut acts);
    editor::show(s, ui, tx);
    acts.apply(s, tx);
}

fn row_key(s: &App, row: &Row) -> String {
    match row {
        Row::Controls => "controls".into(),
        Row::Loading => "loading".into(),
        Row::Empty => "empty".into(),
        Row::NoMatch => "no-match".into(),
        Row::Heading(index, _) => format!("heading-{index}"),
        Row::Entry { index, .. } => {
            let date = s.history.get(*index).map_or(0, |e| e.date);
            format!("library-row-{date}-{index}")
        }
        Row::Grid { indices, .. } => format!("grid-row-{}", indices.first().copied().unwrap_or_default()),
        Row::End => "end".into(),
    }
}

fn rows(s: &App, width: f32) -> Vec<Row> {
    let mut rows = vec![Row::Controls];
    if !s.loaded {
        rows.push(Row::Loading);
        return rows;
    }
    if s.history.is_empty() {
        rows.push(Row::Empty);
        return rows;
    }
    let entries = s.filtered_history();
    if entries.is_empty() {
        rows.push(Row::NoMatch);
        return rows;
    }
    let headings = browse::headings(s, &entries);
    if s.browse.grid {
        let columns = (((width + GAP) / (TILE_MIN + GAP)).floor() as usize).max(2);
        let tile = (width - GAP * (columns - 1) as f32) / columns as f32;
        let mut start = 0;
        while start < entries.len() {
            let end = (start + 1..(start + columns).min(entries.len()))
                .find(|i| headings.contains_key(i))
                .unwrap_or((start + columns).min(entries.len()));
            if let Some(label) = headings.get(&start) {
                rows.push(Row::Heading(entries[start].0, label.clone()));
            }
            rows.push(Row::Grid { indices: entries[start..end].iter().map(|(i, _)| *i).collect(), columns, tile });
            start = end;
        }
    } else {
        let n = entries.len();
        for (pos, (index, _)) in entries.iter().enumerate() {
            if let Some(label) = headings.get(&pos) {
                rows.push(Row::Heading(*index, label.clone()));
            }
            rows.push(Row::Entry {
                index: *index,
                first: pos == 0 || headings.contains_key(&pos),
                last: pos + 1 == n || headings.contains_key(&(pos + 1)),
            });
        }
    }
    rows.push(Row::End);
    rows
}

/// The page header in the look of [`kit::page`], with the search field and library actions.
fn header(s: &mut App, ui: &mut Ui<'_>, acts: &mut Acts) {
    let p = pal();
    let missing = s.history.iter().filter(|e| s.entry_is_missing(e)).count();
    // The page itself says when it is loading, scanning or empty.
    let status = (s.loaded && !s.history.is_empty()).then(|| {
        let shown = s.filtered_history().len();
        let total = s.history.len();
        let mut text = if shown == total {
            format!("{total} Track{}", if total == 1 { "" } else { "s" })
        } else {
            format!("{shown} of {total} Tracks")
        };
        if missing > 0 {
            text.push_str(&format!(" · {missing} Missing"));
        }
        text
    });
    kit::page_header(ui, status.as_deref(), |ui| {
        if !s.history.is_empty() {
            ui.row().w(220).gap(2).items_center().children(|ui| {
                kit::text_field(ui, "search", &mut s.search, "Search the Library", Some(icons::SEARCH));
                if !s.search.text.is_empty() && kit::icon_button(ui, "library-clear-search", icons::X, "Clear Search").clicked() {
                    s.search = TextEdit::default();
                    kit::request_focus("search");
                }
            });
            if kit::toggle_icon_button(ui, "library-view", SLIDERS, "View and Filter Library", s.browse.open) {
                s.browse.open = !s.browse.open;
            }
            if (s.history.len() > 1 || s.library_select_mode)
                && kit::toggle_icon_button(ui, "library-select-toggle", icons::LIST_CHECKS, "Select Tracks", s.library_select_mode)
            {
                s.toggle_library_select_mode();
            }
        }
        if s.loaded {
            let label = if s.scanning { "Scanning…" } else { "Scan Folder for FLAC Files" };
            if kit::icon_button(ui, "scan-folder", FOLDER_PLUS, label).clicked() && !s.scanning {
                acts.push(|s, tx| s.pick_scan_folder(tx));
            }
        }
        if !s.history.is_empty() {
            if kit::icon_button(ui, "library-export", icons::FILE_UP, "Export Library to CSV, M3U8 or JSON").clicked() {
                acts.push(|s, tx| s.export_library(tx));
            }
            if kit::icon_button_tinted(ui, "clear-history", icons::TRASH_2, "Clear Library", p.error).clicked() {
                overlays::ask_clear();
            }
        }
    });
}

/// Toolbars above the rows: scanning, service and sort, filters, statuses and the batch bar.
fn controls(s: &App, ui: &mut Ui<'_>, acts: &mut Acts) {
    let missing = s.history.iter().filter(|e| s.entry_is_missing(e)).count();
    let lyrics = s.history.iter().filter(|e| s.entry_has_lyrics(e)).count();
    let show_toolbar = s.loaded && s.history.len() > 1;
    let show_status = s.loaded && !s.history.is_empty() && (missing > 0 || lyrics > 0);
    let show_filters = s.browse.open && !s.history.is_empty();
    let show_batch = s.loaded && s.library_select_mode && !s.history.is_empty();
    if !(s.scanning || show_toolbar || show_status || show_filters || show_batch) {
        return;
    }
    ui.column().w_fill().px(kit::page_side()).pb(14).gap(10).children(|ui| {
        if s.scanning {
            scanning(ui);
        }
        if show_toolbar {
            toolbar(s, ui, acts);
        }
        if show_filters {
            browse::filters(s, ui, acts);
        }
        if show_status {
            status_toolbar(s, ui, acts, missing, lyrics);
        }
        if show_batch {
            batch_bar(s, ui, acts);
        }
    });
}

fn scanning(ui: &mut Ui<'_>) {
    let p = pal();
    ui.key("library-scanning", |ui| {
        kit::group(ui, |ui| {
            kit::group_row(ui, |ui| {
                ui.spinner();
                ui.text("Scanning for FLAC Files…").text_color(p.text_muted);
            });
        });
    });
}

fn toolbar(s: &App, ui: &mut Ui<'_>, acts: &mut Acts) {
    let mut services: Vec<String> = Vec::new();
    for entry in &s.history {
        let name = entry.service.trim();
        if !name.is_empty() && !services.iter().any(|seen| seen.eq_ignore_ascii_case(name)) {
            services.push(name.to_owned());
        }
    }
    let active = s.active_library_service();
    ui.key("library-toolbar", |ui| {
    ui.row().w_fill().gap(12).items_center().flex_wrap().justify_between().children(|ui| {
        if services.len() > 1 || active.is_some() {
            let mut value = active.and_then(|a| services.iter().find(|n| n.eq_ignore_ascii_case(a)).cloned());
            let items: Vec<(Option<String>, &str)> =
                std::iter::once((None, "All")).chain(services.iter().map(|n| (Some(n.clone()), n.as_str()))).collect();
            if kit::tabs(ui, "library-filters", "Service", &mut value, &items) {
                acts.push(move |s, _| s.library_service = value);
            }
        } else {
            ui.row().children(|_| {});
        }
        ui.row().gap(8).items_center().children(|ui| {
            kit::icon(ui, icons::CHEVRONS_UP_DOWN, 14.0, pal().text_dim);
            let mut sort = s.library_sort;
            let items: Vec<(LibrarySort, &str)> = LibrarySort::ALL.iter().map(|v| (*v, v.label())).collect();
            if kit::tabs(ui, "library-sort", "Sort Tracks", &mut sort, &items) {
                acts.push(move |s, _| s.library_sort = sort);
            }
        });
    });
    });
}

fn status_toolbar(s: &App, ui: &mut Ui<'_>, acts: &mut Acts, missing: usize, lyrics: usize) {
    let mut items = vec![(LibraryStatusFilter::All, "All Files".to_owned())];
    if lyrics > 0 {
        items.push((LibraryStatusFilter::HasLyrics, format!("Has Lyrics ({lyrics})")));
    }
    if missing > 0 {
        items.push((LibraryStatusFilter::Missing, format!("Missing ({missing})")));
    }
    let items: Vec<(LibraryStatusFilter, &str)> = items.iter().map(|(f, l)| (*f, l.as_str())).collect();
    ui.key("library-status-toolbar", |ui| {
    ui.row().w_fill().gap(12).items_center().flex_wrap().justify_between().children(|ui| {
        let mut status = s.active_library_status_filter();
        if kit::tabs(ui, "library-status-filters", "File Status", &mut status, &items) {
            acts.push(move |s, _| s.library_status_filter = status);
        }
        if missing > 0 && kit::button(ui, "remove-missing", &format!("Remove Missing ({missing})"), Some(icons::TRASH_2), Variant::Outline).clicked() {
            acts.push(|s, _| s.remove_missing_entries());
        }
    });
    });
}

fn batch_bar(s: &App, ui: &mut Ui<'_>, acts: &mut Acts) {
    let p = pal();
    let count = s.library_selected.len();
    let has_lookups = s.enabled_extensions().any(|i| i.manifest.supports_lookup());
    ui.key("library-batch-bar", |ui| {
        kit::group(ui, |ui| {
            ui.row().w_fill().min_h(theme::ROW).px(14).py(7).gap(8).items_center().flex_wrap().children(|ui| {
                ui.row().w_fill().min_w(90).gap(8).items_center().children(|ui| {
                    kit::icon(ui, icons::LIST_CHECKS, 16.0, p.accent);
                    ui.key("library-selected-count", |ui| {
                        ui.text(format!("{count} Selected")).font_medium().text_color(p.text).truncate();
                    });
                });
                if kit::button(ui, "library-select-visible", "Select Visible", Some(icons::CIRCLE_CHECK), Variant::Outline).clicked() {
                    acts.push(|s, _| s.select_visible_library());
                }
                if count > 0 {
                    if kit::button(ui, "edit-selected", "Edit", Some(PENCIL), Variant::Outline).clicked() {
                        acts.push(|s, _| s.edit_tracks(None));
                    }
                    if has_lookups {
                        let open = s.library_batch_lookup_open;
                        let variant = if open { Variant::Primary } else { Variant::Outline };
                        if kit::button(ui, "library-batch-lookup", "Lyrics & Metadata", Some(icons::TAG), variant).clicked() {
                            acts.push(|s, _| s.library_batch_lookup_open = !s.library_batch_lookup_open);
                        }
                    }
                    if kit::button(ui, "library-batch-remove", "Remove", Some(icons::TRASH_2), Variant::Danger).clicked() {
                        acts.push(|s, _| s.remove_selected_entries());
                    }
                    if kit::icon_button(ui, "library-clear-selection", icons::X, "Clear Selection").clicked() {
                        acts.push(|s, _| s.clear_library_selection());
                    }
                }
                if kit::button(ui, "library-select-done", "Done", None, Variant::Ghost).clicked() {
                    acts.push(|s, _| s.toggle_library_select_mode());
                }
            });
            if s.library_batch_lookup_open && count > 0 {
                kit::separator(ui);
                ui.column().w_fill().px(14).py(10).gap(8).children(|ui| {
                    ui.text("Run Lookup on Selected FLACs").text_sm().font_medium().text_color(p.text_muted);
                    ui.flow().w_fill().gap(6).children(|ui| {
                        for item in s.enabled_extensions().filter(|i| i.manifest.supports_lookup() && i.manifest.tag_writer_update().is_none()) {
                            let id = item.manifest.id.clone();
                            let label = item.manifest.name.strip_suffix(" Web").unwrap_or(&item.manifest.name);
                            let enabled = s.importing == 0 && !s.removing.contains(&id);
                            if kit::button_if(ui, &format!("batch-lookup-{id}"), label, None, Variant::Outline, enabled) {
                                acts.push(move |s, _| s.enqueue_batch_lookup(&id));
                            }
                        }
                    });
                });
            }
        });
    });
}

fn loading(ui: &mut Ui<'_>) {
    let p = pal();
    ui.key("library-loading", |ui| {
        ui.row().w_fill().px(kit::page_side()).py(40).gap(10).center().children(|ui| {
            ui.spinner();
            ui.text("Loading Library…").text_color(p.text_muted);
        });
    });
}

fn empty(ui: &mut Ui<'_>, acts: &mut Acts) {
    ui.key("library-empty", |ui| {
        ui.column().w_fill().px(kit::page_side()).children(|ui| {
            kit::empty(ui, icons::LIBRARY, "No Tracks Yet", "Download music or use Scan Folder to add an existing FLAC collection.", |ui| {
                if kit::button(ui, "go-downloads", "Start Downloading", Some(icons::DOWNLOAD), Variant::Primary).clicked() {
                    acts.push(|s, _| s.page = Page::Downloads);
                }
                if kit::button(ui, "empty-scan-folder", "Scan Folder", Some(FOLDER_PLUS), Variant::Outline).clicked() {
                    acts.push(|s, tx| s.pick_scan_folder(tx));
                }
            });
        });
    });
}

fn no_match(ui: &mut Ui<'_>, acts: &mut Acts) {
    ui.key("library-no-match", |ui| {
        ui.column().w_fill().px(kit::page_side()).children(|ui| {
            kit::empty(ui, icons::SEARCH, "No Matches", "Nothing in the library matches that search.", |ui| {
                if kit::button(ui, "library-clear-filters", "Clear Filters", Some(icons::X), Variant::Outline).clicked() {
                    acts.push(|s, _| {
                        s.search = TextEdit::default();
                        s.library_service = None;
                        s.library_status_filter = LibraryStatusFilter::All;
                        s.browse.clear();
                    });
                }
            });
        });
    });
}

/// A part of a [`kit::group`] split across list rows: the first and last carry the rounded
/// corners, and rows after the first start with a separator.
pub(super) fn slice(ui: &mut Ui<'_>, first: bool, last: bool, f: impl FnOnce(&mut Ui<'_>)) {
    let p = pal();
    let r = theme::RADIUS_GROUP;
    ui.column().w_fill().px(kit::page_side()).children(|ui| {
        ui.column()
            .w_fill()
            .bg(p.separator)
            .px(1)
            .when(first, |c| c.pt(1).rounded_t(r))
            .when(last, |c| c.pb(1).rounded_b(r))
            .children(|ui| {
                ui.column()
                    .w_fill()
                    .bg(p.group)
                    .when(first, |c| c.rounded_t(r - 1.0))
                    .when(last, |c| c.rounded_b(r - 1.0))
                    .children(|ui| {
                        if !first {
                            kit::separator(ui);
                        }
                        f(ui);
                    });
            });
    });
}

/// How long ago a track was added, short enough for a narrow column: "4h", then "Nov 17", then
/// "Nov ’25". The row's tooltip has the full date.
pub(super) fn ago(date: u64, now: u64) -> String {
    use chrono::{DateTime, Datelike, Local};
    let seconds = now.saturating_sub(date);
    match seconds {
        0..60 => "Now".into(),
        60..3600 => format!("{}m", seconds / 60),
        3600..86_400 => format!("{}h", seconds / 3600),
        86_400..2_592_000 => format!("{}d", seconds / 86_400),
        _ => {
            let local = |t: u64| DateTime::from_timestamp(t as i64, 0).map(|d| d.with_timezone(&Local));
            let (Some(day), Some(today)) = (local(date), local(now)) else { return String::new() };
            day.format(if day.year() == today.year() { "%b %-d" } else { "%b ’%y" }).to_string()
        }
    }
}

/// Asks for the entry's cover when it is shown and not loaded yet.
pub(super) fn want_cover(s: &App, acts: &mut Acts, entry: &Entry) {
    if let Some(path) = entry.cover.as_deref()
        && s.image(Some(path)).is_none()
    {
        let path = path.to_owned();
        acts.push(move |s, _| s.request_history_cover(&path));
    }
}

fn is_lyrics_file(label: &str) -> bool {
    matches!(label, "LRC" | "TTML" | "TXT")
}

/// A small pill that opens a file beside the track.
/// A file beside the FLAC, as an outlined chip that opens it; set apart from the quality pill,
/// which is information only.
fn sidecar(ui: &mut Ui<'_>, key: String, label: &str, help: &str) -> bool {
    let p = pal();
    let response = kit::keyed(ui, key, |ui| {
        let area = ui.row().pl(5).pr(7).h(20).gap(4).rounded(10).border(1, p.border).hover(|st| st.bg(p.press)).items_center();
        kit::press(area, As::Button, 10.0, help, |ui| {
            kit::icon(ui, icons::TAG, 12.0, p.text_muted);
            ui.text(label).text_size(11).font_medium().text_color(p.text_muted);
        })
    });
    crate::ui::kit::tip(ui, &response, help);
    response.clicked()
}

/// The logo of the service a track came from, a music file for one added from disk, or a link.
pub(super) fn source_icon(s: &App, ui: &mut Ui<'_>, entry: &Entry, size: f32) -> cpui::Response {
    let p = pal();
    let name = entry.service.trim();
    let service = crate::services::by_name(name);
    let local = service.is_none() && (name == "Local" || entry.url.trim().is_empty());
    let label = match service {
        Some(service) => service.name,
        None if local => "Local File",
        None if name.is_empty() => "Audio Source",
        None => name,
    }
    .to_owned();
    let image = service.and_then(|service| s.provider_logos.get(service.key)).filter(|image| image.error().is_none());
    let response = ui
        .row()
        .size(size, size)
        .center()
        .children_with_response(|ui| {
            if !kit::logo(ui, image, size) {
                kit::icon(ui, if local { icons::FILE_MUSIC } else { icons::LINK }, size, p.text_muted);
            }
        })
        .1;
    crate::ui::kit::tip(ui, &response, label);
    response
}

fn entry_row(s: &App, ui: &mut Ui<'_>, acts: &mut Acts, index: usize, now: u64) {
    let p = pal();
    let Some(entry) = s.history.get(index) else { return };
    want_cover(s, acts, entry);
    let file_info = entry.main_file().and_then(|file| s.library_files.get(file));
    let missing = file_info.is_some_and(|info| !info.exists);
    let selected = s.library_select_mode && s.library_selected.contains(&App::entry_selection_key(entry));
    let has_lookups = s.enabled_extensions().any(|i| i.manifest.supports_lookup());
    let lookup_target = entry.flac_file().filter(|_| has_lookups && !missing).map(|file| (entry.date, file.to_owned()));
    let lookup_open = lookup_target.is_some() && lookup_target == s.lookup_picker;
    let inspect_target = entry.main_file().filter(|_| !missing).map(|file| (entry.date, file.to_owned()));
    let inspect_open = inspect_target.is_some() && inspect_target == s.track_inspector;
    let mut subtitle = vec![entry.artist.as_str()];
    if !entry.album.is_empty() {
        subtitle.push(&entry.album);
    }
    subtitle.retain(|t| !t.is_empty());
    let subtitle = subtitle.join(" · ");
    let highlighted = selected || lookup_open || inspect_open;
    let row_hovered = HOVERED_ROW.get() == Some(index);
    let (playing, paused) = match &s.player {
        Some(player) if entry.main_file() == Some(player.file.as_str()) => (player.playing, !player.playing),
        _ => (false, false),
    };
    let (_, row) = ui.key(format!("entry-{index}"), |ui| {
        ui.row()
            .w_fill()
            .min_h(theme::ROW_TALL)
            .px(12)
            .py(7)
            .gap(12)
            .items_center()
            .when(highlighted, |c| c.bg(p.selected))
            .hover(|st| st.bg(if highlighted { p.selected } else { p.hover }))
            .children_with_response(|ui| {
                if s.library_select_mode {
                    let mut on = selected;
                    let changed = kit::keyed(ui, format!("select-entry-{index}"), |ui| {
                        ui.checkbox(&mut on, "").aria_label(format!("Select {}", entry.title)).response()
                    })
                    .changed();

                    if changed {
                        acts.push(move |s, _| s.toggle_library_entry_selected(index));
                    }
                }
                match entry.main_file().filter(|_| !missing) {
                    Some(file) => {
                        if cover_play(ui, s, index, entry, row_hovered, playing, paused) {
                            let file = file.to_owned();
                            acts.push(move |s, _| s.play_file(&file));
                        }
                    }
                    None => kit::cover(ui, s.image(entry.cover.as_deref()), COVER),
                }
                ui.column().w_fill().min_w(80).gap(2).children(|ui| {
                    ui.text(&entry.title).font_medium().text_color(if missing { p.text_muted } else { p.text }).truncate();
                    if !subtitle.is_empty() {
                        ui.text(&subtitle).text_sm().text_color(p.text_muted).truncate();
                    }
                });
                ui.row().gap(6).items_center().children(|ui| {
                    if missing {
                        let response = ui
                            .key(format!("missing-entry-{index}"), |ui| {
                                ui.row().children_with_response(|ui| kit::pill_icon(ui, icons::TRIANGLE_ALERT, "Missing", Tone::Warning))
                            })
                            .1;
                        crate::ui::kit::tip(ui, &response, "Audio file was moved or deleted from disk.");
                    }
                    if let Some(info) = file_info {
                        // Lyrics files play in the full player and open from the row's menu.
                        for (label, path) in info.sidecars.iter().filter(|(label, _)| !is_lyrics_file(label)) {
                            let filename = std::path::Path::new(path)
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| path.clone());
                            let key = format!("sidecar-{index}-{}", label.to_lowercase());
                            if sidecar(ui, key, label, &format!("Open {filename}")) {
                                let path = path.clone();
                                acts.push(move |s, _| s.open(&path));
                            }
                        }
                    }
                    if s.entry_has_lyrics(entry) {
                        let response = ui
                            .key(format!("lyrics-entry-{index}"), |ui| {
                                ui.row().size(20, 20).center().children_with_response(|ui| kit::icon(ui, icons::MIC_VOCAL, 15.0, p.text_muted))
                            })
                            .1;
                        crate::ui::kit::tip(ui, &response, "Includes Lyrics");
                    }
                    // Before the badge, so the source icons still line up.
                    if !missing && let Some(job) = s.entry_lookup(entry) {
                        lookup_status(ui, acts, index, job);
                    }
                    if !entry.quality.is_empty() {
                        // Every quality is lossless: one neutral style, the label tells them apart.
                        kit::pill(ui, &entry.quality, Tone::Neutral);
                    }
                    kit::mark(format_args!("source-entry-{index}"), &source_icon(s, ui, entry, 16.0));
                });
                ui.row().gap(6).items_center().children(|ui| {
                    // One width for every row, so the source icons line up; the time ends at the buttons.
                    let (_, time) = ui.key(format!("added-entry-{index}"), |ui| {
                        ui.row().w(TIME).justify_end().children_with_response(|ui| {
                            ui.text(ago(entry.date, now)).text_size(11).text_color(p.text_dim).truncate();
                        })
                    });
                    crate::ui::kit::tip(ui, &time, format!("Added {}", crate::automation::local_time(entry.date)));
                    ui.row().gap(2).items_center().children(|ui| {
                        if entry.main_file().is_some() {
                            entry_actions(s, ui, acts, index, entry, missing, lookup_target, lookup_open, inspect_target, inspect_open);
                        }
                        if kit::icon_button_tinted(ui, &format!("remove-entry-{index}"), icons::TRASH_2, "Remove from Library", p.error).clicked() {
                            acts.push(move |s, _| s.remove_entry(index));
                        }
                    });
                });
            })
    });
    let was = HOVERED_ROW.get();
    if row.hovered() && was != Some(index) {
        HOVERED_ROW.set(Some(index));
        ui.request_repaint();
    } else if !row.hovered() && was == Some(index) {
        HOVERED_ROW.set(None);
        ui.request_repaint();
    }
}

/// A spinner while a row's tags or lyrics are fetched, or a warning that tries again.
fn lookup_status(ui: &mut Ui<'_>, acts: &mut Acts, index: usize, job: &crate::jobs::Job) {
    use crate::jobs::Status;
    let (id, name) = (job.id, &job.extension.manifest.name);
    let what = if job.extension.manifest.kind == crate::extensions::Kind::Lyrics { "Lyrics" } else { "Tags" };
    if job.is_finished() {
        let reason = match &job.status {
            Status::Failed(error) => error.as_str(),
            _ => "The lookup was interrupted",
        };
        let reason = reason.trim_end_matches('.');
        // Many extensions name themselves in their messages.
        let source = if reason.contains(name.as_str()) { String::new() } else { format!("{name}: ") };
        let label = format!("{source}{reason}. Click to Retry");
        if kit::icon_button_tinted(ui, &format!("retry-lookup-{index}"), icons::TRIANGLE_ALERT, &label, pal().warning).clicked() {
            acts.push(move |s, _| s.retry_lookup(id));
        }
        return;
    }
    let label = match job.status {
        Status::Queued => format!("{what} from {name}: Waiting"),
        Status::WaitingRetry => format!("{what} from {name}: Waiting to Retry"),
        _ => format!("Getting {what} from {name}"),
    };
    let response = kit::keyed(ui, format!("lookup-running-{index}"), |ui| {
        ui.row().size(theme::CONTROL_SMALL, theme::CONTROL_SMALL).center().children_with_response(|ui| { ui.spinner().size(14); }).1
    });
    crate::ui::kit::tip(ui, &response, label);
}

/// The track's cover, with a play button over it while its row is under the pointer. The
/// playing track keeps its pause button; a paused one keeps its play button.
fn cover_play(ui: &mut Ui<'_>, s: &App, index: usize, entry: &Entry, row_hovered: bool, playing: bool, paused: bool) -> bool {
    let shown = row_hovered || playing || paused;
    let (glyph, label) = if playing { (icons::PAUSE, "Pause") } else { (icons::PLAY, "Play") };
    let bitmap = icons::sized(ui, glyph, cpui::Color::hex(0xFFFFFF), 18.0);
    let response = kit::keyed(ui, format_args!("play-entry-{index}"), |ui| {
        ui.stack()
            .size(COVER, COVER)
            .children(|ui| {
                kit::cover(ui, s.image(entry.cover.as_deref()), COVER);
                // Always there, so a press and its release land on the same widget even when
                // the pointer has just arrived; clear until the row is under the pointer.
                let area = ui
                    .row()
                    .size(COVER, COVER)
                    .rounded(theme::RADIUS_ROW)
                    .bg(cpui::Color::hex(0).alpha(if shown { 0.5 } else { 0.0 }))
                    .hover(|st| st.bg(cpui::Color::hex(0).alpha(0.65)))
                    .center();
                kit::press(area, As::Button, theme::RADIUS_ROW, format_args!("{label} {}", entry.title), |ui| {
                    if shown {
                        ui.image(&bitmap).size(18, 18);
                    }
                })
            })
    });
    if response.hovered() {
        crate::ui::kit::tip(ui, &response, label);
    }
    response.clicked()
}

/// The row's actions, behind a "More" button that opens a menu. A highlighted button marks a
/// row whose lookup or details panel is open.
#[allow(clippy::too_many_arguments)]
fn entry_actions(
    s: &App,
    ui: &mut Ui<'_>,
    acts: &mut Acts,
    index: usize,
    entry: &Entry,
    missing: bool,
    lookup: Option<(u64, String)>,
    lookup_open: bool,
    inspect: Option<(u64, String)>,
    inspect_open: bool,
) {
    let open = s.library_menu == Some(index);
    let trigger = kit::toggle_icon_button_response(ui, &format!("entry-more-{index}"), icons::ELLIPSIS, "More Actions", open || lookup_open || inspect_open);
    if trigger.clicked() {
        acts.push(move |s, _| s.library_menu = (s.library_menu != Some(index)).then_some(index));
    }
    if !open {
        return;
    }
    let mut chosen = false;
    let outside = kit::popup_menu(ui, &format!("entry-menu-{index}"), &trigger, trigger.control(), 200.0, |ui| {
        let file = entry.main_file();
        if let Some(file) = file {
            if missing && !entry.url.trim().is_empty() && kit::menu_item(ui, format!("redownload-entry-{index}"), icons::REFRESH_CW, "Re-download", false) {
                chosen = true;
                acts.push(move |s, _| s.redownload_entry(index));
            }
            if missing {
                if kit::menu_item(ui, format!("locate-entry-{index}"), FOLDER_SEARCH, "Locate Missing FLAC", false) {
                    chosen = true;
                    let key = App::entry_selection_key(entry);
                    acts.push(move |s, tx| s.relocate(key, tx));
                }
            } else if kit::menu_item(ui, format!("reveal-entry-{index}"), icons::FOLDER, "Show in Folder", false) {
                chosen = true;
                let file = file.to_owned();
                acts.push(move |s, _| s.reveal(&file));
            }
        }
        // Other files beside the track have their own button in the row.
        let files = entry.main_file().and_then(|file| s.library_files.get(file));
        for (label, path) in files.iter().flat_map(|info| &info.sidecars).filter(|(label, _)| is_lyrics_file(label)) {
            if kit::menu_item(ui, format!("sidecar-{index}-{}", label.to_lowercase()), icons::MIC_VOCAL, &format!("Open {label} File"), false) {
                chosen = true;
                let path = path.clone();
                acts.push(move |s, _| s.open(&path));
            }
        }
        if let Some((date, file)) = inspect.clone()
            && kit::menu_item(ui, format!("inspect-entry-{index}"), icons::CIRCLE_INFO, "Track Details", false)
        {
            chosen = true;
            acts.push(move |s, _| s.toggle_track_inspector(date, file));
        }
        if let Some(target) = lookup.clone()
            && kit::menu_item(ui, format!("lookup-{index}"), icons::TAG, "Lyrics & Metadata", false)
        {
            chosen = true;
            acts.push(move |s, _| {
                s.track_inspector = None;
                s.lookup_picker = (s.lookup_picker.as_ref() != Some(&target)).then(|| target.clone());
            });
        }
        if let Some(job) = s.entry_lookup(entry).filter(|_| !missing) {
            let id = job.id;
            if kit::menu_item(ui, format!("lookup-details-{index}"), icons::ACTIVITY, "Lookup Details", false) {
                chosen = true;
                acts.push(move |s, _| s.lookup_details = Some(id));
            }
            if job.is_finished() {
                if kit::menu_item(ui, format!("dismiss-lookup-{index}"), icons::X, "Dismiss Lookup Error", false) {
                    chosen = true;
                    acts.push(move |s, _| s.remove_job(id));
                }
            } else if kit::menu_item(ui, format!("cancel-lookup-{index}"), icons::CIRCLE_X, "Cancel Lookup", false) {
                chosen = true;
                acts.push(move |s, _| s.cancel_job(id));
            }
        }
        if entry.flac_file().is_some() && !missing && kit::menu_item(ui, format!("tag-entry-{index}"), PENCIL, "Edit FLAC", false) {
            chosen = true;
            acts.push(move |s, _| {
                s.track_inspector = None;
                s.lookup_picker = None;
                s.edit_tracks(Some(index));
            });
        }
    });
    if outside || chosen {
        acts.push(|s, _| s.library_menu = None);
    }
}

