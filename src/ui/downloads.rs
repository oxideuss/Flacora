//! Downloads: the link box with its route, the queue tools, then the queue.

use super::icons::{self, Lucide};
use super::kit::{self, As, Tone, Variant, pal};
use super::theme;
use crate::app::{App, ConfirmAction, Page, QueueFilter, RESOLVER_KEY, SettingsSection};
use crate::compat::Image;
use crate::jobs::Status;
use crate::services::Service;
use crate::store;
use cpui::{Color, Ui};
use kit::group;

pub(super) mod queue;
mod tools;

/// How many jobs are in each state.
struct Counts {
    active: usize,
    running: usize,
    queued: usize,
    choosing: usize,
    done: usize,
    failed: usize,
    interrupted: usize,
    cancelled: usize,
    retrying: usize,
    active_work: usize,
    total: usize,
}

impl Counts {
    fn of(s: &App) -> Counts {
        let count = |f: &dyn Fn(&Status) -> bool| s.downloads().filter(|j| f(&j.status)).count();
        Counts {
            active: s.downloads().filter(|j| !j.is_finished()).count(),
            running: s.downloads().filter(|j| j.is_running()).count(),
            queued: count(&|st| *st == Status::Queued),
            choosing: count(&|st| *st == Status::Choosing),
            done: count(&|st| *st == Status::Done),
            failed: count(&|st| matches!(st, Status::Failed(_))),
            interrupted: count(&|st| *st == Status::Interrupted),
            cancelled: count(&|st| *st == Status::Cancelled),
            retrying: count(&|st| *st == Status::WaitingRetry),
            active_work: count(&|st| matches!(st, Status::Running | Status::Queued)),
            total: s.downloads().count(),
        }
    }

    /// "1 / 5 Done · 1 Running · 2 Queued · 1 Need Attention".
    fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.done > 0 && self.total > 1 {
            parts.push(format!("{} / {} Done", self.done, self.total));
        }
        if self.running > 0 {
            parts.push(format!("{} Running", self.running));
        }
        if self.queued > 0 {
            parts.push(format!("{} Queued", self.queued));
        }
        if self.retrying > 0 {
            parts.push(format!("{} Retrying", self.retrying));
        }
        let attention = self.choosing + self.failed + self.interrupted;
        if attention > 0 {
            parts.push(format!("{attention} Need Attention"));
        }
        parts.join(" · ")
    }
}

pub fn page(s: &mut App, ui: &mut Ui<'_>) {
    let c = Counts::of(s);
    kit::page(ui, "downloads-page", None, |_| {}, |ui| body(s, ui, &c));
    dialogs(s, ui, &c);
}

fn dialogs(s: &mut App, ui: &mut Ui<'_>, c: &Counts) {
    let clear = s.confirm_action == Some(ConfirmAction::ClearUnsuccessful);
    let detail = "Failed, cancelled, and interrupted work will be removed from the queue. Downloaded files remain on disk.";
    match kit::confirm(ui, "clear-unsuccessful", clear, "Remove unsuccessful jobs?", detail, "Keep Jobs", "Remove Jobs", true) {
        Some(true) => {
            s.confirm_action = None;
            s.clear_unsuccessful();
        }
        Some(false) => s.confirm_action = None,
        None => {}
    }
    let cancel = s.confirm_action == Some(ConfirmAction::CancelAll) && c.active > 0;
    let total = c.running + c.queued + c.choosing + c.retrying;
    let detail = if total > 0 {
        let mut counts = format!("{} active, {} queued", c.running, c.queued);
        if c.choosing > 0 {
            counts.push_str(&format!(", {} awaiting a service choice", c.choosing));
        }
        if c.retrying > 0 {
            counts.push_str(&format!(", {} waiting to retry", c.retrying));
        }
        format!("{total} job{} will be cancelled ({counts}).", if total == 1 { "" } else { "s" })
    } else {
        "There are no jobs to cancel.".into()
    };
    match kit::confirm(ui, "cancel-all-dialog", cancel, "Cancel all jobs?", &detail, "Keep Downloading", "Cancel All", true) {
        Some(true) => {
            s.confirm_action = None;
            if total > 0 {
                s.cancel_all_jobs();
            }
        }
        Some(false) => s.confirm_action = None,
        None => {}
    }
}

fn body(s: &mut App, ui: &mut Ui<'_>, c: &Counts) {
    if let Some(error) = s.queue_error.clone() {
        let loading = s.queue_loading;
        let mut retry = false;
        kit::banner(ui, "queue-recovery-error", Tone::Error, "Queue Recovery", &error, |ui| {
            retry = kit::button_if(ui, "retry-queue-recovery", "Retry Recovery", Some(icons::REFRESH_CW), Variant::Outline, !loading);
        });
        if retry {
            s.retry_queue_recovery();
        }
    }
    if s.installed.iter().any(|item| item.manifest.requires_update()) {
        let mut open = false;
        kit::banner(ui, "required-updates", Tone::Warning, "Update Required", "Install updated packages to use these extensions.", |ui| {
            open = kit::button(ui, "open-required-updates", "Go to Extensions", Some(icons::PUZZLE), Variant::Outline).clicked();
        });
        if open {
            s.page = Page::Extensions;
        }
    }
    if !s.loaded || !s.installed.is_empty() || c.total > 0 {
        composer(s, ui);
        later(s, ui);
    }
    if s.automation.open || s.automation.start.is_some() || s.automation.low_space.is_some() {
        tools::panel(s, ui);
    }
    if c.total == 0 {
        empty(s, ui);
    } else {
        queue::queue(s, ui, c);
    }
}

/// The tracks saved with Download Later in the Catalog, until they are in the link box.
fn later(s: &mut App, ui: &mut Ui<'_>) {
    let count = s.later_waiting();
    if count == 0 {
        return;
    }
    let p = pal();
    let (mut view, mut add) = (false, false);
    ui.key("later-bar", |ui| {
        ui.row().w_fill().pl(12).pr(8).py(7).gap(8).items_center().bg(p.group).border(1, p.separator).rounded(theme::RADIUS_GROUP).children(|ui| {
            kit::icon(ui, icons::BOOKMARK, 15.0, p.text_muted);
            kit::on_baseline(ui, |ui| {
                ui.text("Download Later").font_medium().text_color(p.text);
                ui.text(format!("{count} Track{}", if count == 1 { "" } else { "s" })).text_sm().text_color(p.text_muted);
            });
            ui.spacer();
            view = kit::button(ui, "later-view", "View List", None, Variant::Ghost).clicked();
            add = kit::button(ui, "later-add", "Add to Link Box", Some(icons::PLUS), Variant::Outline).clicked();
        });
    });
    if view {
        s.open_later();
    }
    if add {
        s.prepare_later();
    }
}

fn empty(s: &mut App, ui: &mut Ui<'_>) {
    let install = s.installed.is_empty() && s.loaded;
    let title = if install { "Install an Extension to Start" } else { "Nothing in the Queue" };
    let mut go = false;
    ui.key("queue-empty", |ui| {
        kit::empty(ui, icons::LIST_MUSIC, title, "", |ui| {
            if install {
                go = kit::button(ui, "go-extensions", "Go to Extensions", Some(icons::PUZZLE), Variant::Primary).clicked();
            }
        });
    });
    if go {
        s.page = Page::Extensions;
    }
}

// ------------------------------------------------------------------ composer

/// Valid URLs currently in the link box.
fn pasted_links(s: &App) -> Vec<String> {
    s.url.text.split_whitespace().filter(|w| crate::extensions::url_host(w).is_some()).map(str::to_owned).collect()
}

fn duplicate_count(s: &App, links: &[String]) -> usize {
    if links.is_empty() || s.history.is_empty() {
        return 0;
    }
    let existing = s.library_url_set();
    links.iter().filter(|url| existing.contains(&crate::destination::canonical(url))).count()
}

/// The link box, its route and the destination.
fn composer(s: &mut App, ui: &mut Ui<'_>) {
    let p = pal();
    let links = pasted_links(s);
    let service = s.service();
    let collection = links.len() == 1 && crate::catalog::is_catalog_url(&links[0]);
    let can_add = s.queue_error.is_none()
        && s.importing == 0
        && (collection || s.host().is_some_and(|host| s.route_download(&host).is_some()) || links.len() > 1);
    let (label, glyph) = if collection {
        ("Browse".to_owned(), icons::SEARCH)
    } else if links.len() > 1 {
        (format!("Download ({})", links.len()), icons::DOWNLOAD)
    } else {
        ("Download".to_owned(), icons::DOWNLOAD)
    };
    let mut submit = false;
    ui.key("composer", |ui| {
        group(ui, |ui| {
            ui.key("link", |ui| {
                ui.row().w_fill().px(12).py(10).gap(8).items_center().children(|ui| {
                    let field = kit::text_field(ui, "url", &mut s.url, "Paste Track or Collection Links…", Some(icons::LINK));
                    if field.submitted() {
                        submit = true;
                    }
                    if !s.url.text.is_empty() {
                        if links.len() > 1 {
                            ui.key("batch-summary", |ui| kit::pill(ui, &format!("{} Links", links.len()), Tone::Accent));
                        } else if let Some(service) = service {
                            service_pill(ui, s.provider_logos.get(service.key), service.name);
                        }
                        if kit::icon_button(ui, "downloads-clear-links", icons::X, "Clear Links").clicked() {
                            s.set_batch_service(None);
                            s.url.clear();
                            kit::request_focus("url");
                        }
                    }
                    if kit::button_if(ui, "download", &label, Some(glyph), Variant::Primary, can_add) {
                        submit = true;
                    }
                });
            });
            kit::separator(ui);
            ui.row().w_fill().min_h(38).px(14).py(6).gap(12).items_center().children(|ui| {
                if s.loaded {
                    let open = s.automation.open;
                    let clock = kit::glyph(ui, icons::CLOCK, if open { pal().accent } else { pal().text_muted });
                    // A small window needs the room for the link's extensions.
                    let pressed = if ui.window_size().0 < 900.0 {
                        kit::toggle_icon_button(ui, "queue-options", icons::CLOCK, "Schedule Queue", open)
                    } else {
                        kit::chip(ui, "queue-options", "Schedule Queue", Some(&clock), open)
                    };
                    if pressed {
                        s.toggle_queue_tools();
                    }
                }
                ui.row().w_fill().gap(8).items_center().flex_wrap().layout_priority(0.5).children(|ui| {
                    route(s, ui, &links, collection);
                });
                destination(s, ui);
            });
            batch_service_picker(s, ui, &links);
            if !s.settings.destination_services.is_empty() && !s.batch_is_manual() && s.batch_service().is_none() {
                let order = s
                    .settings
                    .destination_services
                    .iter()
                    .filter_map(|key| crate::services::by_name(key))
                    .map(|service| service.name)
                    .collect::<Vec<_>>()
                    .join(" → ");
                let line = format!("{}: {order}", if s.settings.force_destination { "Resolve All Links" } else { "After Resolving" });
                kit::separator(ui);
                ui.key("destination-policy", |ui| {
                    ui.row().w_fill().px(14).py(8).gap(8).items_center().children(|ui| {
                        kit::icon(ui, icons::ARROW_RIGHT, 13.0, p.text_dim);
                        ui.text(line).text_sm().text_color(p.text_muted);
                    });
                });
            }
        });
    });
    if submit {
        s.enqueue();
    }
}

/// The download folder; a press opens Settings, where it is changed.
fn destination(s: &mut App, ui: &mut Ui<'_>) {
    let p = pal();
    let path = s.settings.output.to_string_lossy().into_owned();
    let folder = kit::glyph(ui, icons::FOLDER, p.text_muted);
    let help = "Change the Download Folder in Settings";
    let response = kit::keyed(ui, "destination", |ui| {
        let area = ui
            .row()
            .max_w(280)
            .h(theme::CONTROL_SMALL)
            .px(8)
            .gap(6)
            .rounded(theme::RADIUS_ROW)
            .items_center()
            .hover(|st| st.bg(p.press));
        kit::press(area, As::Button, theme::RADIUS_ROW, help, |ui| {
            ui.image(&folder).size(14, 14);
            ui.text(&path).text_sm().text_color(p.text_muted).truncate();
        })
    });
    crate::ui::kit::tip(ui, &response, help);
    if response.clicked() {
        s.settings_section = SettingsSection::Downloads;
        s.page = Page::Settings;
    }
}

fn batch_service_picker(s: &mut App, ui: &mut Ui<'_>, links: &[String]) {
    let p = pal();
    if !s.loaded
        || links.len() < 2
        || !links.iter().any(|url| {
            !crate::catalog::is_catalog_url(url) && crate::extensions::url_host(url).is_some_and(|host| s.resolver_for(&host).is_some())
        })
    {
        return;
    }
    let destinations: Vec<&'static Service> = crate::services::SERVICES.iter().filter(|service| s.batch_has_downloader(service)).collect();
    if destinations.is_empty() {
        return;
    }
    let selected = s.batch_service();
    let saved = !s.settings.destination_services.is_empty();
    let manual = s.batch_is_manual();
    enum Pick {
        Manual,
        Saved,
        Service(&'static Service),
    }
    let mut pick = None;
    kit::separator(ui);
    let title = "Service for Resolved Tracks";
    ui.key("batch-services", |ui| {
        kit::choices(ui, title, |ui| {
            let services = ui.row().w_fill().px(14).py(8).gap(6).items_center().flex_wrap().children_with_response(|ui| {
                ui.text(title).text_sm().font_medium().text_color(p.text_muted).mr(4);
                if chip(ui, "batch-service-manual", "Choose per Track", None, selected.is_none() && (!saved || manual)) {
                    pick = Some(Pick::Manual);
                }
                if saved && chip(ui, "batch-service-saved", "Use Saved Policy", None, selected.is_none() && !manual) {
                    pick = Some(Pick::Saved);
                }
                for service in destinations {
                    let on = selected.is_some_and(|picked| std::ptr::eq(picked, service) || picked.key == service.key);
                    if chip(ui, &format!("batch-service-{}", service.key), service.name, s.provider_logos.get(service.key), on) {
                        pick = Some(Pick::Service(service));
                    }
                }
            });
            services.1
        });
    });
    match pick {
        Some(Pick::Manual) => s.set_batch_service(None),
        Some(Pick::Saved) => s.use_saved_batch_policy(),
        Some(Pick::Service(service)) => s.set_batch_service(Some(service)),
        None => {}
    }
}

fn duplicate_hint(s: &App, ui: &mut Ui<'_>, links: &[String]) {
    let dups = duplicate_count(s, links);
    if dups == 0 {
        return;
    }
    let label = if links.len() == 1 { "In Library".to_owned() } else { format!("{dups} in Library") };
    let response = ui.key("duplicate-hint", |ui| {
        ui.row()
            .children_with_response(|ui| kit::pill_icon(ui, icons::CIRCLE_CHECK, &label, Tone::Accent))
            .1
    });
    crate::ui::kit::tip(ui, &response, "Already in Library. Click Download to download again.");
}

fn muted(ui: &mut Ui<'_>, text: &str) {
    ui.text(text).text_sm().text_color(pal().text_muted);
}

/// Which extension takes the link, and its options.
fn route(s: &mut App, ui: &mut Ui<'_>, links: &[String], collection: bool) {
    let p = pal();
    if !s.loaded {
        ui.key("route", |ui| {
            ui.row().gap(8).items_center().children(|ui| {
                ui.spinner().size(14);
                muted(ui, "Loading Extensions…");
            });
        });
        return;
    }
    if collection {
        muted(ui, "Opens in Catalog to select tracks.");
        return;
    }
    let Some(host) = s.host() else {
        return;
    };
    if s.selected().is_none()
        && let Some(resolver) = s.resolver()
    {
        let current_id = resolver.manifest.id.clone();
        let single = resolver.manifest.name.clone();
        let resolvers: Vec<(String, String)> = s.resolvers().iter().map(|i| (i.manifest.id.clone(), i.manifest.name.clone())).collect();
        muted(ui, "Using");
        if resolvers.len() > 1 {
            let items: Vec<(usize, &str)> = resolvers.iter().enumerate().map(|(i, (_, name))| (i, name.as_str())).collect();
            let mut current = resolvers.iter().position(|(id, _)| *id == current_id).unwrap_or(usize::MAX);
            if kit::tabs(ui, "resolver-pick", "Link Resolver", &mut current, &items) {
                s.set_preferred(RESOLVER_KEY, resolvers.get(current).map(|(id, _)| id.clone()));
            }
        } else {
            ui.key("resolver", |ui| kit::pill(ui, &single, Tone::Accent));
        }
        duplicate_hint(s, ui, links);
        return;
    }
    let Some(selected) = s.selected() else {
        if s.route_needs_update(&host) {
            ui.text("This link needs an updated extension.").text_sm().font_medium().text_color(p.warning);
            return;
        }
        kit::icon(ui, icons::TRIANGLE_ALERT, 14.0, p.warning);
        ui.text(format!("No Extension for {host}")).text_sm().font_medium().text_color(p.warning);
        if kit::button(ui, "open-extensions", "Go to Extensions", Some(icons::PUZZLE), Variant::Outline).clicked() {
            s.page = Page::Extensions;
        }
        return;
    };
    let ext_id = selected.manifest.id.clone();
    let single = selected.manifest.name.clone();
    let ffmpeg = !store::CAN_DOWNLOAD_FFMPEG
        && selected.manifest.requires.iter().any(|r| r == "ffmpeg")
        && s.tools.as_ref().is_some_and(|t| t.ffmpeg.is_none());
    let options: Vec<(String, String, Vec<String>, usize)> = selected
        .manifest
        .options
        .iter()
        .map(|option| {
            (
                option.key.clone(),
                title_case_label(&option.label),
                option.choices.iter().map(|choice| title_case_label(&choice.label)).collect(),
                s.pick_index(&ext_id, option),
            )
        })
        .collect();
    let candidates: Vec<(String, String)> = s.candidates().iter().map(|i| (i.manifest.id.clone(), i.manifest.name.clone())).collect();
    muted(ui, "Using");
    if candidates.len() > 1 {
        let items: Vec<(usize, &str)> = candidates.iter().enumerate().map(|(i, (_, name))| (i, name.as_str())).collect();
        let mut current = candidates.iter().position(|(id, _)| *id == ext_id).unwrap_or(usize::MAX);
        if kit::tabs(ui, "extension-pick", "Extension", &mut current, &items) {
            let key = s.service_key(&host);
            s.set_preferred(&key, candidates.get(current).map(|(id, _)| id.clone()));
        }
    } else {
        ui.key("extension", |ui| kit::pill(ui, &single, Tone::Accent));
    }
    for (key, label, choices, picked) in options {
        ui.row().gap(6).items_center().children(|ui| {
            muted(ui, &label);
            let mut value = picked;
            let changed = if choices.len() <= 4 {
                let items: Vec<(usize, &str)> = choices.iter().enumerate().map(|(i, c)| (i, c.as_str())).collect();
                kit::tabs(ui, &format!("option-{key}"), &label, &mut value, &items)
            } else {
                let items: Vec<(usize, String)> = choices.iter().cloned().enumerate().collect();
                kit::keyed(ui, format!("option-{key}"), |ui| ui.select(&mut value, &items).small().aria_label(&label).response()).changed()
            };
            if changed {
                s.set_pick(&ext_id, &key, value);
            }
        });
    }
    if ffmpeg {
        kit::pill_icon(ui, icons::TRIANGLE_ALERT, "Needs FFmpeg", Tone::Warning);
    }
    duplicate_hint(s, ui, links);
}

// ------------------------------------------------------------------ shared pieces

/// "Album name" → "Album Name", keeping short connectors and paths as they are.
fn title_case_label(label: &str) -> String {
    let mut words = label.split_whitespace().peekable();
    let mut title = String::with_capacity(label.len());
    while let Some(word) = words.next() {
        let middle = !title.is_empty() && words.peek().is_some();
        if !title.is_empty() {
            title.push(' ');
        }
        let connector = matches!(
            word,
            "a" | "an" | "and" | "as" | "at" | "by" | "for" | "from" | "in" | "of" | "on" | "or" | "per" | "the" | "to" | "via" | "with"
        );
        if (middle && connector) || word == "px" || word.contains(['.', '/', '\\', '@']) || word.chars().any(char::is_uppercase) {
            title.push_str(word);
        } else if let Some(first) = word.chars().next() {
            title.extend(first.to_uppercase());
            title.push_str(&word[first.len_utf8()..]);
        }
    }
    title
}

/// A service's logo and name in a small neutral pill.
fn service_pill(ui: &mut Ui<'_>, logo: Option<&Image>, name: &str) {
    let p = pal();
    ui.row().pl(5).pr(7).h(20).gap(4).rounded(10).bg(p.hover).items_center().children(|ui| {
        if !kit::logo(ui, logo, 12.0) {
            kit::icon(ui, icons::LINK, 12.0, p.text_muted);
        }
        ui.text(name).text_size(11).font_medium().text_color(p.text_muted).truncate();
    });
}

/// A choice with an optional logo; returns whether it was pressed.
fn chip(ui: &mut Ui<'_>, key: &str, label: &str, logo: Option<&Image>, on: bool) -> bool {
    kit::chip(ui, key, label, logo.and_then(Image::bitmap).as_ref(), on)
}

/// A bordered button with a provider logo (or `fallback` icon) before its label.
fn logo_button(ui: &mut Ui<'_>, key: &str, label: &str, by: Option<&str>, logo: Option<&Image>, fallback: Lucide, help: &str) -> bool {
    let p = pal();
    let icon = kit::glyph(ui, fallback, p.text_muted);
    let name = by.map_or_else(|| label.to_owned(), |by| format!("{label} {by}"));
    let response = kit::keyed(ui, key, |ui| {
        let area = ui
            .row()
            .h(theme::CONTROL)
            .px(10)
            .gap(7)
            .rounded(theme::RADIUS_ROW)
            .items_center()
            .bg(p.card)
            .border(1, p.border)
            .hover(|st| st.bg(p.press_over(p.group)).border(1, p.text_dim));
        kit::press(area, As::Button, theme::RADIUS_ROW, name, |ui| {
            if !kit::logo(ui, logo, 16.0) {
                ui.image(&icon).size(16, 16);
            }
            ui.text(label).font_medium().text_color(p.text);
            if let Some(by) = by {
                ui.text(by).text_sm().text_color(p.text_muted);
            }
        })
    });
    crate::ui::kit::tip(ui, &response, help);
    kit::focus_if_requested(ui, key, response.control());
    response.clicked()
}

/// A small ghost icon button in `color` that can be disabled.
fn act(ui: &mut Ui<'_>, key: &str, glyph: Lucide, label: &str, color: Color, enabled: bool) -> bool {
    kit::icon_button_if(ui, key, glyph, label, color, enabled).clicked()
}

fn matches_filter(status: &Status, filter: QueueFilter) -> bool {
    match filter {
        QueueFilter::All => true,
        QueueFilter::Active => matches!(status, Status::Running | Status::Queued),
        QueueFilter::Choosing => *status == Status::Choosing,
        QueueFilter::Failed => matches!(status, Status::Failed(_)),
        QueueFilter::Interrupted => *status == Status::Interrupted,
        QueueFilter::Cancelled => *status == Status::Cancelled,
        QueueFilter::Retrying => *status == Status::WaitingRetry,
        QueueFilter::Done => *status == Status::Done,
    }
}
