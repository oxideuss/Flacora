//! Installed extensions: kind filters, one row per extension with its services, status, options
//! and details, update checks, settings backup, and the package drop zone.

use super::icons::{self, Lucide};
use super::kit::{self, As, Tone, Variant, pal};
use super::theme;
use crate::app::{App, ConfirmAction};
use crate::compat::Tx;
use crate::extension_updates::{self, CheckState};
use crate::extensions::{Kind, Manifest};
use crate::services;
use crate::store::{self, ExtensionStatus, Installed};
use cpui::{Color, Ui};

const EXTENSIONS_URL: &str = "https://rentry.org/flacora";
const CATEGORIES: [(Kind, &str); 4] = [
    (Kind::Downloader, "downloaders"),
    (Kind::Resolver, "resolvers"),
    (Kind::Metadata, "metadata"),
    (Kind::Lyrics, "lyrics"),
];
const ARCHIVE_RESTORE: Lucide = Lucide::new("archive-restore", r#"<rect width="20" height="5" x="2" y="3" rx="1"/><path d="M4 8v11a2 2 0 0 0 2 2h2"/><path d="M20 8v11a2 2 0 0 1-2 2h-2"/><path d="m9 15 3-3 3 3"/><path d="M12 12v9"/>"#);
const SHIELD_CHECK: Lucide = Lucide::new("shield-check", r#"<path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-.76c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 4.03 17 5 19 5a1 1 0 0 1 1 1z"/><path d="m9 12 2 2 4-4"/>"#);

/// What a frame asked for; applied once the page is built.
enum Intent {
    CheckUpdates,
    CheckAll,
    AskRemoveAll,
    ShowDownloads,
    RemoveAll,
    CloseConfirm,
    Browse,
    Backup,
    Restore,
    ApplyRestore,
    CancelRestore,
    Filter(Kind),
    Settings(String),
    Details(String),
    StatusDetails(String),
    CheckOne(String),
    AskRemove(String),
    Remove(String),
    Toggle(String),
    Verify(String),
    Pick(String, String, usize),
    Open(String),
}

pub fn page(s: &mut App, ui: &mut Ui<'_>, tx: &mut Tx) {
    let mut intents = Vec::new();
    build(s, ui, &mut intents);
    for intent in intents {
        apply(s, tx, intent);
    }
}

fn apply(s: &mut App, tx: &mut Tx, intent: Intent) {
    match intent {
        Intent::CheckUpdates => s.check_extension_updates(),
        Intent::CheckAll => s.check_all(),
        Intent::AskRemoveAll => s.ask_remove_all_extensions(),
        Intent::ShowDownloads => s.show_downloads_in_use(),
        Intent::RemoveAll => s.remove_all_extensions(),
        Intent::CloseConfirm => s.confirm_action = None,
        Intent::Browse => s.browse_packages(tx),
        Intent::Backup => s.export_extensions(tx),
        Intent::Restore => s.import_extensions(tx),
        Intent::ApplyRestore => s.apply_backup(),
        Intent::CancelRestore => s.restore_extensions = None,
        Intent::Filter(kind) => s.extension_filter = Some(kind),
        Intent::Settings(id) => s.extension_settings = (s.extension_settings.as_deref() != Some(&id)).then_some(id),
        Intent::Details(id) => s.extension_details = (s.extension_details.as_deref() != Some(&id)).then_some(id),
        Intent::StatusDetails(id) => {
            s.extension_status_details = (s.extension_status_details.as_deref() != Some(&id)).then_some(id);
        }
        Intent::CheckOne(id) => s.check_extension(&id),
        Intent::AskRemove(id) => s.confirm_action = Some(ConfirmAction::RemoveExtension(id)),
        Intent::Remove(id) => {
            s.confirm_action = None;
            s.remove(&id);
        }
        Intent::Toggle(id) => s.toggle_extension(&id),
        Intent::Verify(id) => s.verify_install(&id),
        Intent::Pick(id, option, index) => s.set_pick(&id, &option, index),
        Intent::Open(url) => super::open_url(s, tx, &url),
    }
}

fn build(s: &App, ui: &mut Ui<'_>, out: &mut Vec<Intent>) {
    let has_list = s.loaded && !s.installed.is_empty();
    let n = s.installed.len();
    let status = has_list.then(|| format!("{n} Installed Extension{}", if n == 1 { "" } else { "s" }));
    let present: Vec<(Kind, &str, usize)> = CATEGORIES
        .iter()
        .filter_map(|&(kind, key)| {
            let count = s.installed.iter().filter(|i| i.manifest.kind == kind).count();
            (count > 0).then_some((kind, key, count))
        })
        .collect();
    let shown = present.iter().find(|(kind, _, _)| s.extension_filter == Some(*kind)).or_else(|| present.first()).copied();
    ui.key("extensions-page", |ui| {
        ui.column().fill().children(|ui| {
            kit::fit_page(ui);
            kit::page_header(ui, status.as_deref(), |ui| header_actions(s, ui, out));
            if let Some((kind, _, _)) = shown.filter(|_| s.loaded && present.len() > 1) {
                // They stay in view above a long list.
                ui.row().w_fill().px(kit::page_side()).pb(14).children(|ui| filters(ui, &present, kind, out));
            }
            // Another kind starts at its first extension.
            ui.key(shown.map(|(_, key, _)| key), |ui| {
                kit::page_scroll(ui, kit::page_side(), |ui| {
                    if !s.loaded {
                        ui.row().gap(8).items_center().children(|ui| {
                            ui.spinner().size(14);
                            ui.text("Loading Installed Extensions…").text_color(pal().text_muted);
                        });
                    } else if let Some(shown) = shown {
                        list(s, ui, shown, present.len() == 1, out);
                    } else {
                        empty_state(s, ui, out);
                    }
                })
            });
        });
    });
    dialogs(s, ui, out);
}

/// The kinds of extension that are installed, of which one shows.
fn filters(ui: &mut Ui<'_>, present: &[(Kind, &str, usize)], mut shown: Kind, out: &mut Vec<Intent>) {
    let labels: Vec<(Kind, String)> = present.iter().map(|(kind, _, count)| (*kind, format!("{} ({count})", kind.label()))).collect();
    let items: Vec<(Kind, &str)> = labels.iter().map(|(kind, label)| (*kind, label.as_str())).collect();
    if kit::tabs(ui, "extension-filters", "Kind of Extension", &mut shown, &items) {
        out.push(Intent::Filter(shown));
    }
}

/// Icon buttons as in the Library's header, with the red one last.
fn header_actions(s: &App, ui: &mut Ui<'_>, out: &mut Vec<Intent>) {
    let p = pal();
    let mut button = |key: &str, glyph: Lucide, label: &str, color: Color, enabled: bool, intent: Intent| {
        if kit::icon_button_if(ui, key, glyph, label, color, enabled).clicked() {
            out.push(intent);
        }
    };
    let checking = s.any_checking();
    let can_check = !checking && s.importing == 0 && s.enabled_extensions().any(|item| !item.manifest.requires_update());
    let status = if checking { "Checking Status…" } else { "Check Status" };
    button("check-extension-status", icons::WIFI, status, p.text_muted, can_check, Intent::CheckAll);
    let checking_versions = s.extension_update_check == CheckState::Checking;
    button("check-extension-updates", icons::REFRESH_CW, "Check Extension Updates", p.text_muted, !checking_versions, Intent::CheckUpdates);
    button("download-extensions", icons::EXTERNAL_LINK, "Get Extensions on Rentry", p.text_muted, true, Intent::Open(EXTENSIONS_URL.into()));
    button("backup-options", icons::ARCHIVE, "Back Up Extension Settings", p.text_muted, true, Intent::Backup);
    button("restore-options", ARCHIVE_RESTORE, "Restore Extension Settings", p.text_muted, true, Intent::Restore);
    let install = if s.importing > 0 { "Installing Packages…" } else { "Install Extension" };
    button("install-extension", icons::PACKAGE_PLUS, install, p.text_muted, !s.browsing_packages, Intent::Browse);
    button("remove-all-extensions", icons::TRASH_2, "Remove All Extensions", p.error, s.removing.is_empty(), Intent::AskRemoveAll);
}

fn dialogs(s: &App, ui: &mut Ui<'_>, out: &mut Vec<Intent>) {
    let open = s.confirm_action == Some(ConfirmAction::RemoveAllExtensions);
    let count = s.installed.len();
    let extensions = format!("{count} installed extension{}", if count == 1 { "" } else { "s" });
    let detail = match s.remove_all_extensions_blocker() {
        Some(reason) => format!("{extensions}. {reason}"),
        None => format!("This will uninstall {extensions}. You can reinstall them from their .{} packages.", store::PACKAGE),
    };
    match kit::confirm(ui, "remove-all-extensions-dialog", open, "Remove all extensions?", &detail, "Keep Extensions", "Remove All", true) {
        Some(true) => out.push(Intent::RemoveAll),
        Some(false) => out.push(Intent::CloseConfirm),
        None => {}
    }
    let in_use = s.confirm_action == Some(ConfirmAction::ExtensionsInUse);
    let detail = "Finish or cancel the active downloads first.";
    match kit::confirm(ui, "extensions-in-use-dialog", in_use, "Remove all extensions?", detail, "Keep Extensions", "Go to Downloads", false) {
        Some(true) => out.push(Intent::ShowDownloads),
        Some(false) => out.push(Intent::CloseConfirm),
        None => {}
    }
    let restore = s.restore_extensions.is_some();
    match kit::confirm(
        ui,
        "restore-extensions",
        restore,
        "Restore extension settings?",
        "Replace extension options, defaults, lyrics settings and the disabled list. Installed packages and files stay in place.",
        "Cancel",
        "Restore",
        false,
    ) {
        Some(true) => out.push(Intent::ApplyRestore),
        Some(false) => out.push(Intent::CancelRestore),
        None => {}
    }
}

fn empty_state(s: &App, ui: &mut Ui<'_>, out: &mut Vec<Intent>) {
    let active = s.drop_over;
    let installing = s.importing > 0 && !active;
    let title = if installing {
        "Installing Packages…".to_owned()
    } else if active {
        "Drop to Install".to_owned()
    } else {
        format!("Drop .{} Packages", store::PACKAGE)
    };
    let zone = kit::DropZone {
        key: "drop-zone",
        glyph: icons::PACKAGE_PLUS,
        title: &title,
        detail: "Drop them anywhere in this window, or click to browse.",
        browse: ("install-extension", "Choose Packages…"),
        active,
        busy: installing,
    };
    if kit::drop_zone(ui, &zone) {
        out.push(Intent::Browse);
    }
    ui.row().w_fill().gap(8).items_center().children(|ui| {
        if link(ui, "download-extensions", "Get Extensions on Rentry") {
            out.push(Intent::Open(EXTENSIONS_URL.into()));
        }
        ui.spacer();
        if kit::button(ui, "restore-options", "Restore Settings", Some(ARCHIVE_RESTORE), Variant::Ghost).clicked() {
            out.push(Intent::Restore);
        }
    });
}

fn link(ui: &mut Ui<'_>, key: &str, label: &str) -> bool {
    kit::keyed(ui, key, |ui| ui.button(label).link().small().response()).clicked()
}

/// The extensions of one kind, under its name when they are `alone`.
fn list(s: &App, ui: &mut Ui<'_>, (kind, key, count): (Kind, &str, usize), alone: bool, out: &mut Vec<Intent>) {
    notices(s, ui, out);
    let mut installed: Vec<&Installed> = s.installed.iter().filter(|i| i.manifest.kind == kind).collect();
    installed.sort_by_cached_key(|i| (s.extension_sorts_as_offline(&i.manifest.id), display_label(&i.manifest).to_lowercase()));
    // Otherwise the filters name the kind and its count.
    if alone {
        ui.key(format!("extension-category-{key}"), |ui| {
            ui.row().w_fill().gap(6).items_center().children(|ui| {
                kit::section_label(ui, kind.label());
                ui.text(count.to_string()).text_sm().tabular_nums(true).text_color(pal().text_dim);
            });
        });
    }
    ui.key("extension-list", |ui| {
        kit::group(ui, |ui| {
            for (i, item) in installed.iter().enumerate() {
                if i > 0 {
                    kit::separator(ui);
                }
                extension_row(s, ui, item, out);
            }
        });
    });
}

/// Install progress, required updates and the result of the version check.
fn notices(s: &App, ui: &mut Ui<'_>, out: &mut Vec<Intent>) {
    let p = pal();
    if s.importing > 0 {
        let n = s.importing;
        ui.row().w_fill().px(12).py(10).gap(10).items_center().rounded(theme::RADIUS_GROUP).bg(p.group).border(1, p.separator).children(|ui| {
            ui.spinner().size(14);
            ui.text(format!("Installing {n} Package{}…", if n == 1 { "" } else { "s" })).text_color(p.text);
        });
    }
    let required = s.installed.iter().filter(|item| item.manifest.requires_update()).count();
    if required > 0 {
        let label = if required == 1 { "extension needs" } else { "extensions need" };
        kit::banner(ui, "required-update-summary", Tone::Warning, &format!("{required} {label} an update before use."), crate::extensions::PACKAGE_UPDATE_REQUIRED, |ui| {
            if kit::button(ui, "required-update-rentry", "Get Packages", Some(icons::EXTERNAL_LINK), Variant::Outline).clicked() {
                out.push(Intent::Open(EXTENSIONS_URL.into()));
            }
        });
    }
    match s.extension_update_check {
        CheckState::Idle => {}
        CheckState::Checking => {
            ui.row().gap(8).items_center().children(|ui| {
                ui.spinner().size(12);
                ui.text("Checking Extension Versions…").text_sm().text_color(p.text_muted);
            });
        }
        CheckState::Failed => {
            let detail = if s.extension_versions.is_empty() { "" } else { "Previous results are kept." };
            kit::banner(ui, "extension-update-summary", Tone::Warning, "Could not check updates. Try again.", detail, |ui| {
                if kit::button(ui, "retry-extension-updates", "Try Again", Some(icons::REFRESH_CW), Variant::Outline).clicked() {
                    out.push(Intent::CheckUpdates);
                }
            });
        }
        CheckState::Ready => {
            let count = s
                .installed
                .iter()
                .filter(|i| !i.manifest.requires_update() && extension_updates::newer(&s.extension_versions, &i.manifest.id, &i.manifest.version).is_some())
                .count();
            if count > 0 {
                let title = format!("{count} Update{} Available", if count == 1 { "" } else { "s" });
                kit::banner(ui, "extension-update-summary", Tone::Accent, &title, "Download the updated packages manually, then drop them into Flacora.", |ui| {
                    if kit::button(ui, "open-extension-updates", "Open Rentry", Some(icons::EXTERNAL_LINK), Variant::Outline).clicked() {
                        out.push(Intent::Open(EXTENSIONS_URL.into()));
                    }
                });
            } else {
                ui.key("extension-update-summary", |ui| kit::pill_icon(ui, icons::CIRCLE_CHECK, "Version Information Checked", Tone::Success));
            }
        }
    }
}

fn display_label(manifest: &Manifest) -> &str {
    if manifest.id == "lrc-red" { "LRC Red" } else { &manifest.name }
}

/// The side of a kind tile, that of a cover in the Library.
const TILE: f32 = theme::LEAD;

/// Each kind's icon with its tile's fill and ink, as in the Rune GUI: blue, teal, purple and
/// amber in every theme.
fn kind_tile(kind: Kind, dark: bool) -> (Lucide, Color, Color) {
    let (glyph, [fill, ink]) = match (kind, dark) {
        (Kind::Downloader, true) => (icons::CLOUD_DOWNLOAD, [0x253c5a, 0xa1caff]),
        (Kind::Downloader, false) => (icons::CLOUD_DOWNLOAD, [0xb9d7ff, 0x003978]),
        (Kind::Resolver, true) => (icons::SHARE_2, [0x28413c, 0x81c9bb]),
        (Kind::Resolver, false) => (icons::SHARE_2, [0xa9e2d6, 0x00463d]),
        (Kind::Lyrics, true) => (icons::MIC_VOCAL, [0x4a2f51, 0xeaacf8]),
        (Kind::Lyrics, false) => (icons::MIC_VOCAL, [0xf7d5ff, 0x5c0e6c]),
        (Kind::Metadata, true) => (icons::TAG, [0x453a1c, 0xe3c36c]),
        (Kind::Metadata, false) => (icons::TAG, [0xfae19e, 0x4b3900]),
    };
    (glyph, Color::hex(fill), Color::hex(ink))
}

/// The tile names the extension's kind, the same for every extension of it; the service logos
/// are in the badges beside it.
fn tile(ui: &mut Ui<'_>, manifest: &Manifest) {
    let (glyph, fill, ink) = kind_tile(manifest.kind, pal().dark);
    let key = format!("kind-{}", manifest.id);
    ui.key(key.as_str(), |ui| {
        let (_, response) = ui
            .row()
            .size(TILE, TILE)
            .self_start()
            .rounded(theme::RADIUS_GROUP)
            .bg(fill)
            .center()
            .children_with_response(|ui| kit::icon(ui, glyph, 20.0, ink));
        kit::mark(&key, &response);
        crate::ui::kit::tip(ui, &response, manifest.kind.label());
    });
}

fn extension_row(s: &App, ui: &mut Ui<'_>, installed: &Installed, out: &mut Vec<Intent>) {
    let p = pal();
    let manifest = &installed.manifest;
    let id = manifest.id.as_str();
    let disabled = s.settings.disabled.contains(id);
    ui.key(format!("ext-{id}"), |ui| {
        ui.column().w_fill().px(12).py(7).gap(8).hover(|st| st.bg(p.hover)).children(|ui| {
            ui.row().w_fill().min_h(theme::ROW_TALL - 14.0).gap(12).items_center().children(|ui| {
                tile(ui, manifest);
                ui.column().w_fill().gap(3).layout_priority(0.5).children(|ui| {
                    ui.row().w_fill().gap(6).items_center().children(|ui| {
                        name(ui, manifest, if disabled { p.text_muted } else { p.text }, out);
                        kit::pill(ui, &format!("v{}", manifest.version), Tone::Neutral);
                        if !manifest.requires_update() && let Some(latest) = extension_updates::newer(&s.extension_versions, id, &manifest.version) {
                            let label = format!("v{latest} Available");
                            let clicked = kit::keyed(ui, format!("extension-update-{id}"), |ui| {
                                let r = ui.button(&label).link().small().response();
                                crate::ui::kit::tip(ui, &r, "Open Rentry to download the updated .fext package, then drop it into Flacora.");
                                r
                            })
                            .clicked();
                            if clicked {
                                out.push(Intent::Open(EXTENSIONS_URL.into()));
                            }
                        }
                    });
                    services(s, ui, manifest);
                });
                row_actions(s, ui, installed, out);
            });
            if s.extension_details.as_deref() == Some(id) {
                details(s, ui, installed, out);
            }
            if !disabled && let Some((reason, color)) = status_issue(s, id) {
                status_details(s, ui, id, &reason, color, out);
            }
            if !manifest.requires_update() && !manifest.options.is_empty() && s.extension_settings.as_deref() == Some(id) {
                options(s, ui, manifest, out);
            }
        });
    });
}

/// The extension's name, a link to its site except for downloaders, as in the Rune GUI.
fn name(ui: &mut Ui<'_>, manifest: &Manifest, color: Color, out: &mut Vec<Intent>) {
    let label = display_label(manifest);
    let Some(url) = crate::extensions::site_url(&manifest.description).filter(|_| manifest.kind != Kind::Downloader) else {
        ui.text(label).font_semibold().truncate().text_color(color);
        return;
    };
    let key = format!("site-{}", manifest.id);
    let response = kit::keyed(ui, &key, |ui| {
        kit::press(ui.row(), As::Link, 4.0, label, |ui| {
            ui.text(label).font_semibold().truncate().text_color(color);
        })
    });
    crate::ui::kit::tip(ui, &response, "Open Extension Website");
    if response.clicked() {
        out.push(Intent::Open(url));
    }
}

/// The services an extension shows under its name.
fn service_names<'a>(s: &'a App, manifest: &'a Manifest) -> &'a [String] {
    match manifest.kind {
        Kind::Lyrics => &[],
        Kind::Metadata => manifest.services.as_slice(),
        Kind::Downloader | Kind::Resolver => s.services_of(&manifest.id, &manifest.services),
    }
}

fn services(s: &App, ui: &mut Ui<'_>, manifest: &Manifest) {
    let names = service_names(s, manifest);
    if names.is_empty() {
        return;
    }
    ui.key(format!("services-{}", manifest.id), |ui| {
        ui.flow().w_fill().gap(12).children(|ui| {
            for name in names {
                service_name(s, ui, manifest, name);
            }
        });
    });
}

/// A service as its logo and name, plain as in the Rune GUI: only the version is a badge.
fn service_name(s: &App, ui: &mut Ui<'_>, manifest: &Manifest, name: &str) {
    let p = pal();
    let service = services::by_name(name);
    let logo = service
        .and_then(|service| s.provider_logos.get(service.key))
        .or_else(|| {
            (manifest.kind == Kind::Metadata
                && name.eq_ignore_ascii_case(&manifest.name)
                && crate::extensions::METADATA_LOGOS.iter().any(|(key, _)| *key == manifest.id))
            .then(|| s.provider_logos.get(manifest.id.as_str()))
            .flatten()
        })
        .filter(|image| image.error().is_none());
    let label = if name == manifest.name { display_label(manifest) } else { service.map_or(name, |service| service.name) };
    ui.row().gap(5).items_center().children(|ui| {
        kit::logo(ui, logo, 14.0);
        ui.text(label).text_sm().text_color(p.text_muted).truncate();
    });
}

fn row_actions(s: &App, ui: &mut Ui<'_>, installed: &Installed, out: &mut Vec<Intent>) {
    let p = pal();
    let manifest = &installed.manifest;
    let id = manifest.id.as_str();
    ui.row().gap(2).items_center().children(|ui| {
        // The status comes before the buttons, as a track's badge does in the Library.
        if s.settings.disabled.contains(id) {
            ui.key(format!("disabled-{id}"), |ui| kit::pill(ui, "Disabled", Tone::Neutral));
        } else if manifest.requires_update() {
            let (_, response) = ui.key(format!("required-update-{id}"), |ui| {
                ui.row().children_with_response(|ui| kit::pill_icon(ui, icons::TRIANGLE_ALERT, "Update Required", Tone::Warning))
            });
            crate::ui::kit::tip(ui, &response, crate::extensions::PACKAGE_UPDATE_REQUIRED);
        } else {
            online_status(s, ui, id, out);
        }
        ui.row().w(8).children(|_| {});
        if !manifest.requires_update() && !manifest.options.is_empty() {
            let open = s.extension_settings.as_deref() == Some(id);
            if kit::toggle_icon_button(ui, &format!("configure-{id}"), icons::SETTINGS, "Extension Settings", open) {
                out.push(Intent::Settings(id.to_owned()));
            }
        } else {
            // Shown disabled, so the buttons and statuses of all rows line up.
            let label = if manifest.requires_update() { "Update to Change Settings" } else { "No Extra Settings" };
            kit::icon_button_if(ui, &format!("configure-{id}"), icons::SETTINGS, label, p.text_muted, false);
        }
        let open = s.extension_details.as_deref() == Some(id);
        if kit::toggle_icon_button(ui, &format!("details-{id}"), icons::CIRCLE_INFO, "Extension Details", open) {
            out.push(Intent::Details(id.to_owned()));
        }
        if s.removing.contains(id) {
            ui.row().gap(6).px(4).items_center().children(|ui| {
                ui.spinner().size(12);
                ui.text("Removing…").text_sm().text_color(p.text_muted);
            });
            return;
        }
        let busy = s.importing > 0 || s.needed_extension(id);
        if s.confirm_action.as_ref() == Some(&ConfirmAction::RemoveExtension(id.to_owned())) {
            if kit::button(ui, &format!("cancel-remove-{id}"), "Cancel", None, Variant::Ghost).clicked() {
                out.push(Intent::CloseConfirm);
            }
            if kit::button_if(ui, &format!("remove-{id}"), "Confirm", Some(icons::TRASH_2), Variant::Danger, !busy) {
                out.push(Intent::Remove(id.to_owned()));
            }
        } else {
            if kit::icon_button_if(ui, &format!("remove-{id}"), icons::TRASH_2, "Remove Extension", p.error, !busy).clicked() {
                out.push(Intent::AskRemove(id.to_owned()));
            }
        }
    });
}

fn online_status(s: &App, ui: &mut Ui<'_>, id: &str, out: &mut Vec<Intent>) {
    let p = pal();
    let checking = s.is_checking(id);
    let (glyph, label, tone) = if checking {
        (icons::CLOCK, "Checking…", Tone::Neutral)
    } else {
        match s.extension_status.get(id) {
            Some(ExtensionStatus::Online) => (icons::CIRCLE_CHECK, "Online", Tone::Success),
            Some(ExtensionStatus::Degraded) => (icons::TRIANGLE_ALERT, "Degraded", Tone::Warning),
            Some(ExtensionStatus::Offline(_)) => (icons::CIRCLE_X, "Offline", Tone::Error),
            Some(ExtensionStatus::Unknown(_)) => (icons::TRIANGLE_ALERT, "Status Unknown", Tone::Warning),
            Some(ExtensionStatus::Services(services)) if services.is_empty() => (icons::CIRCLE_X, "Offline", Tone::Error),
            Some(ExtensionStatus::Services(_)) => (icons::CIRCLE_CHECK, "Online", Tone::Success),
            None => (icons::CLOCK, "Not Checked", Tone::Neutral),
        }
    };
    let can_recheck = !checking && s.importing == 0 && !s.removing.contains(id);
    let help = if can_recheck { "Check Again" } else { label };
    let key = format!("online-status-{id}");
    let pill = |ui: &mut Ui<'_>| {
        if checking {
            ui.row().h(20).pl(6).pr(7).gap(5).rounded(10).bg(p.hover).items_center().children(|ui| {
                ui.spinner().size(10);
                ui.text(label).text_size(11).font_medium().text_color(p.text_muted);
            });
        } else {
            kit::pill_icon(ui, glyph, label, tone);
        }
    };
    if can_recheck {
        let response = kit::keyed(ui, &key, |ui| {
            let area = ui.row().rounded(10).hover(|st| st.bg(p.press));
            kit::press(area, As::Button, 10.0, format_args!("{label}, {help}"), pill)
        });
        crate::ui::kit::tip(ui, &response, help);
        if response.clicked() {
            out.push(Intent::CheckOne(id.to_owned()));
        }
    } else {
        let (_, response) = ui.key(key.as_str(), |ui| ui.row().rounded(10).children_with_response(pill));
        kit::mark(&key, &response);
        crate::ui::kit::tip(ui, &response, help);
    }
}

fn status_issue(s: &App, id: &str) -> Option<(String, Color)> {
    let p = pal();
    if s.is_checking(id) {
        return None;
    }
    match s.extension_status.get(id) {
        Some(ExtensionStatus::Offline(reason)) if !reason.trim().is_empty() => Some((reason.clone(), p.error)),
        Some(ExtensionStatus::Unknown(reason)) if !reason.trim().is_empty() => Some((reason.clone(), p.warning)),
        Some(ExtensionStatus::Services(services)) if services.is_empty() => Some(("The extension reported no online services.".into(), p.error)),
        _ => None,
    }
}

fn status_details(s: &App, ui: &mut Ui<'_>, id: &str, reason: &str, color: Color, out: &mut Vec<Intent>) {
    let p = pal();
    let open = s.extension_status_details.as_deref() == Some(id);
    ui.column().w_fill().pl(48).gap(4).children(|ui| {
        let key = format!("status-details-{id}");
        let label = if open { "Hide Status Details" } else { "Show Status Details" };
        let response = kit::keyed(ui, &key, |ui| {
            let area = ui.row().h(20).pl(4).pr(7).gap(4).rounded(theme::RADIUS_ROW).hover(|st| st.bg(p.press)).items_center();
            kit::press(area, As::Button, theme::RADIUS_ROW, label, |ui| {
                kit::icon(ui, if open { icons::CHEVRON_DOWN } else { icons::CHEVRON_RIGHT }, 12.0, p.text_muted);
                ui.text(label).text_sm().text_color(p.text_muted);
            })
        });
        if response.clicked() {
            out.push(Intent::StatusDetails(id.to_owned()));
        }
        if open {
            // As wide as its text, which wraps where the row ends.
            let most = ui.available_width();
            let (_, shown) = ui
                .row()
                .max_w(most)
                .px(10)
                .py(6)
                .rounded(theme::RADIUS_ROW)
                .bg(color.alpha(0.08))
                .border(1, color.alpha(0.25))
                .children_with_response(|ui| {
                    ui.text(reason).text_sm().text_color(color);
                });
            kit::mark(format_args!("status-reason-{id}"), &shown);
        }
    });
}

fn panel<R>(ui: &mut Ui<'_>, key: String, f: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    let p = pal();
    ui.key(key, |ui| {
        ui.column().w_fill().ml(48).rounded(theme::RADIUS_GROUP).bg(p.card).border(1, p.separator).max_h(1.0e6).overflow_hidden().children(f)
    })
}

fn details(s: &App, ui: &mut Ui<'_>, installed: &Installed, out: &mut Vec<Intent>) {
    let p = pal();
    let manifest = &installed.manifest;
    let id = manifest.id.as_str();
    panel(ui, format!("extension-details-{id}"), |ui| {
        kit::group_row(ui, |ui| {
            let stats = s.settings.stats.get(id).cloned().unwrap_or_default().summary();
            kit::row_text(ui, "Enabled", Some(&stats));
            if manifest.sha256.is_some() && kit::button(ui, &format!("verify-{id}"), "Verify SHA-256", Some(SHIELD_CHECK), Variant::Outline).clicked() {
                out.push(Intent::Verify(id.to_owned()));
            }
            let mut on = !s.settings.disabled.contains(id);
            let changed = kit::keyed(ui, format!("enable-{id}"), |ui| ui.switch(&mut on, "").aria_label("Enabled").response()).changed();
            if changed {
                out.push(Intent::Toggle(id.to_owned()));
            }
        });
        let version = extension_updates::newer(&s.extension_versions, id, &manifest.version);
        let notes = version
            .and_then(|v| s.extension_versions.notes.get(id).map(|notes| (v.to_string(), notes)))
            .or_else(|| (!manifest.changelog.trim().is_empty()).then(|| (manifest.version.clone(), &manifest.changelog)));
        if let Some((v, notes)) = notes {
            kit::separator(ui);
            ui.column().w_fill().px(14).py(10).gap(4).children(|ui| {
                ui.text(format!("What’s New in v{v}")).font_medium().text_color(p.text);
                ui.text(notes).text_sm().text_color(p.text_muted);
            });
        }
    });
}

fn options(s: &App, ui: &mut Ui<'_>, manifest: &Manifest, out: &mut Vec<Intent>) {
    let id = manifest.id.as_str();
    panel(ui, format!("extension-options-{id}"), |ui| {
        for (i, option) in manifest.options.iter().enumerate() {
            if i > 0 {
                kit::separator(ui);
            }
            kit::group_row(ui, |ui| {
                kit::row_text(ui, &title_case_label(&option.label), None);
                let labels: Vec<String> = option.choices.iter().map(|choice| title_case_label(&choice.label)).collect();
                let mut index = s.pick_index(id, option);
                let key = format!("setting-{id}-{}", option.key);
                let changed = if labels.len() <= 4 {
                    let items: Vec<(usize, &str)> = labels.iter().enumerate().map(|(i, l)| (i, l.as_str())).collect();
                    kit::tabs(ui, &key, title_case_label(&option.label).as_str(), &mut index, &items)
                } else {
                    let items: Vec<(usize, String)> = labels.iter().cloned().enumerate().collect();
                    kit::keyed(ui, &key, |ui| ui.select(&mut index, &items).aria_label(title_case_label(&option.label)).response()).changed()

                };
                if changed {
                    out.push(Intent::Pick(id.to_owned(), option.key.clone(), index));
                }
            });
        }
    });
}

/// Extension captions in title case, keeping mixed-case names and paths.
fn title_case_label(label: &str) -> String {
    let mut words = label.split_whitespace().peekable();
    let mut title = String::with_capacity(label.len());
    while let Some(word) = words.next() {
        let middle = !title.is_empty() && words.peek().is_some();
        if !title.is_empty() {
            title.push(' ');
        }
        let connector = matches!(word, "a" | "an" | "and" | "as" | "at" | "by" | "for" | "from" | "in" | "of" | "on" | "or" | "per" | "the" | "to" | "via" | "with");
        if (middle && connector) || word == "px" || word.contains(['.', '/', '\\', '@']) || word.chars().any(char::is_uppercase) {
            title.push_str(word);
        } else if let Some(first) = word.chars().next() {
            title.extend(first.to_uppercase());
            title.push_str(&word[first.len_utf8()..]);
        }
    }
    title
}
