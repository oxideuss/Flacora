//! Locally installed extensions and the package drop target.

use super::theme::FLACORA;
use super::theme::{FOCUS_RING_OFFSET, FOCUS_RING_WIDTH, Kit};
use super::widgets::{self, badge, badge_with_icon, card, section, service_chip, status_badge};
use crate::app::{App, ConfirmAction};
use crate::extensions::Kind;
use crate::extension_updates::{self, CheckState};
use crate::icons;
use crate::services;
use crate::store::{self, ExtensionStatus, Installed};
use rune::{Cursor, El, GrowthSpec, Link, LinkPaint, Spring, Tx, col, el, icon, row, text};
use crate::astryx::{Button, ButtonVariant, Divider, Spinner};

const CATEGORIES: [(Kind, &str); 4] = [
    (Kind::Downloader, "downloaders"),
    (Kind::Resolver, "resolvers"),
    (Kind::Metadata, "metadata"),
    (Kind::Lyrics, "lyrics"),
];
const LIST_SPRING: Spring = Spring::new(FLACORA.motion.extensions_response, FLACORA.motion.extensions_bounce);
const EXTENSIONS_URL: &str = "https://rentry.org/flacora";

fn select_filter(s: &mut App, tx: &mut Tx, filter: Kind) {
    s.extension_filter = Some(filter);
    tx.scroll_to_with("extension-list", 0.0, 0.0, LIST_SPRING);
}

pub fn page(s: &App, k: &Kit, overlays: &mut Vec<El>) -> El {
    let mut actions = Vec::new();
    if s.loaded && !s.installed.is_empty() {
        actions.push(widgets::icon_button(k, "check-extension-updates", &icons::REFRESH_CW,
            "Check Extension Updates", App::check_extension_updates)
            .disabled(s.extension_update_check == CheckState::Checking));
        let checking = s.any_checking();
        let can_check = s.enabled_extensions().any(|item| !item.manifest.requires_update());
        let label = if checking { "Checking Status…" } else { "Check Status" };
        actions.push(widgets::button(k, "check-extension-status", label, Some(&icons::REFRESH_CW), ButtonVariant::Outline,
            App::check_all).disabled(!can_check || checking || s.importing > 0));
        actions.push(widgets::button(k, "remove-all-extensions", "Remove All", Some(&icons::TRASH_2), ButtonVariant::Outline, |s: &mut App| {
            if s.removing.is_empty() {
                s.confirm_action = Some(ConfirmAction::RemoveAllExtensions);
            }
        }).disabled(!s.removing.is_empty()));
        let label = if s.importing > 0 { "Installing Packages…" } else { "Install Extension" };
        actions.push(Button::new(label)
            .variant(ButtonVariant::Submit)
            .icon(&icons::FILE_UP)
            .help("Browse for Extension Packages")
            .disabled(s.browsing_packages)
            .on_press_tx(App::browse_packages)
            .action().build(k).key("install-extension"));
    }
    if s.confirm_action == Some(ConfirmAction::RemoveAllExtensions) {
        overlays.push(remove_all_dialog(s, k));
    }
    let head = widgets::page_header_with_subtitle(k, "Extensions", update_summary(s, k), actions);
    if s.restore_extensions.is_some() {
        let cancel=widgets::button(k,"cancel-restore","Cancel",None,ButtonVariant::Neutral,|s:&mut App|s.restore_extensions=None);
        let restore=widgets::button(k,"confirm-restore","Restore",None,ButtonVariant::Submit,App::apply_backup);
        overlays.push(widgets::confirmation_dialog(k,"restore-extensions","Restore extension settings?",
            "Replace extension options, defaults, lyrics settings and the disabled list. Installed packages and files stay in place.".into(),
            "restore-options",cancel,restore));
    }
    let backup=Button::new("Back Up").variant(ButtonVariant::GhostMuted).icon(&icons::FILE_UP)
        .help("Back Up Extension Settings").on_press_tx(App::export_extensions).compact().build(k).key("backup-options");
    let restore=Button::new("Restore").variant(ButtonVariant::GhostMuted).icon(&icons::ROTATE_CCW)
        .help("Restore Extension Settings").on_press_tx(App::import_extensions).compact().build(k).key("restore-options");
    let mut page = widgets::page("extensions-page").child(head);
    if s.loaded && s.installed.is_empty() {
        return page.child(col().w_full().grow(1.0).min_h(0.0).center().gap(FLACORA.spacing.row).child(drop_zone(s, k)).child(restore));
    }

    let mut list = col().key("extension-cards").growth(GrowthSpec::default());
    let mut filter_bar = None;
    if !s.loaded {
        list = list.child(
            row()
                .key("extensions-loading")
                .role("status")
                .gap(FLACORA.spacing.inline)
                .center_y()
                .child(Spinner::new().size(FLACORA.spinner.inline).build(k))
                .child(text("Loading Installed Extensions…").font(k.ty.body).color(k.c.text_muted)),
        );
    } else {
        let present_categories: Vec<_> = CATEGORIES
            .iter()
            .filter_map(|&(kind, key)| {
                let count = s.installed.iter().filter(|i| i.manifest.kind == kind).count();
                (count > 0).then_some((kind, key, count))
            })
            .collect();
        let active = present_categories.iter()
            .find(|(kind, _, _)| s.extension_filter == Some(*kind))
            .or_else(|| present_categories.first());
        if present_categories.len() > 1 {
            let total = present_categories.len();
            let mut chips = widgets::filter_group("extension-filters", "Extension Type");
            for (idx, category @ &(kind, key, count)) in present_categories.iter().enumerate() {
                chips = chips.child(widgets::filter_button(
                    k, format!("ext-filter-{key}"), format!("{} ({count})", kind.label()), active == Some(category), None,
                    move |s, tx| select_filter(s, tx, kind),
                ).position_in_set(idx + 1, total));
            }
            filter_bar = Some(chips);
        }
        if let Some(&(kind, key, count)) = active {
            let mut installed: Vec<_> = s.installed.iter().filter(|i| i.manifest.kind == kind).collect();
            installed.sort_by_cached_key(|i| (
                s.extension_sorts_as_offline(&i.manifest.id),
                display_label(&i.manifest).to_lowercase(),
            ));
            let mut rows = vec![
                section(k, kind.label(), Some(count)).key(format!("extension-category-{key}")),
                el().key(format!("gap-after-category-{key}")).h(FLACORA.spacing.row).a11y_hidden(),
            ];
            for extension in installed {
                rows.push(extension_card(s, k, extension));
                rows.push(el().key(format!("gap-after-card-{}", extension.manifest.id)).h(FLACORA.spacing.row).a11y_hidden());
            }
            // Grow the gaps with the rows so they do not snap shut at the end of a collapse.
            rows.pop();
            list = list.children(rows.into_iter().map(|row| row.fold_glide(LIST_SPRING).fold_feather(FLACORA.motion.extensions_feather)));
        }
    }
    if s.loaded {
        page = page.child(row().key("extension-tools").w_full().center_y().flex_wrap().gap(FLACORA.spacing.small)
            .child(filter_bar.unwrap_or_else(el).grow(1.).min_w(0.)).child(backup).child(restore));
    }
    page.child(widgets::page_scroll(k, col().key("extension-list").child(list)))
}

fn remove_all_dialog(s: &App, k: &Kit) -> El {
    let count = s.installed.len();
    let blocker = s.remove_all_extensions_blocker();
    let extensions = format!("{count} installed extension{}", if count == 1 { "" } else { "s" });
    let detail = if let Some(reason) = blocker {
        format!("{extensions}. {reason}")
    } else {
        format!("This will uninstall {extensions}. You can reinstall them from their .fext packages.")
    };
    let keep = widgets::button(k, "keep-extensions", "Keep Extensions", None, ButtonVariant::Neutral,
        |s: &mut App| s.confirm_action = None);
    let remove = widgets::button(k, "confirm-remove-all-extensions", "Remove All", Some(&icons::TRASH_2), ButtonVariant::Danger,
        App::remove_all_extensions).disabled(count == 0 || blocker.is_some());
    widgets::confirmation_dialog(k, "remove-all-extensions", "Remove all extensions?", detail,
        "remove-all-extensions", keep, remove)
}

fn update_summary(s: &App, k: &Kit) -> El {
    let mut summary = col().gap(FLACORA.spacing.small).child(download_link(k));
    let required = s.installed.iter().filter(|item| item.manifest.requires_update()).count();
    if required > 0 {
        let label = if required == 1 { "extension needs" } else { "extensions need" };
        summary = summary.child(text(format!("{required} {label} an update before use."))
            .key("required-update-summary").role("status").font(k.ty.small).color(k.c.warning.fg).wrap());
    }
    let message = match s.extension_update_check {
        CheckState::Idle => return summary,
        CheckState::Checking => "Checking extension versions…".to_owned(),
        CheckState::Failed => if s.extension_versions.is_empty() {
            "Could not check updates. Try again.".to_owned()
        } else { "Could not check updates. Try again. Previous results are kept.".to_owned() },
        CheckState::Ready => {
            let count = s.installed.iter().filter(|i| !i.manifest.requires_update()
                && extension_updates::newer(&s.extension_versions, &i.manifest.id, &i.manifest.version).is_some()).count();
            if count > 0 { format!("{count} update{} available. Download packages manually.", if count == 1 { "" } else { "s" }) }
            else { "Version information checked.".to_owned() }
        }
    };
    summary = summary.child(text(message).key("extension-update-summary").role("status")
        .font(k.ty.small).color(if s.extension_update_check == CheckState::Failed { k.c.warning.fg } else { k.c.text_muted }).wrap());
    summary
}

fn download_link(k: &Kit) -> El {
    let label = "Get Extensions on Rentry";
    let link = Link::new(0..label.len(), EXTENSIONS_URL)
        .hover(LinkPaint::new().underline(k.c.info.fg));
    text(label).key("download-extensions").self_start().font(k.ty.body_medium).color(k.c.info.fg)
        .link(link)
        .on_link(|s: &mut App, url, tx| {
            if let Err(error) = tx.open_url(url) {
                s.error(format!("Could not open Rentry: {error}"));
            }
        })
}

fn drop_zone(s: &App, k: &Kit) -> El {
    let active = s.drop_over;
    let installing = s.importing > 0 && !active;
    let label = if installing {
        "Installing Packages…".to_owned()
    } else if active {
        "Drop to Install".to_owned()
    } else {
        format!("Drop .{} Packages", store::PACKAGE)
    };

    crate::astryx::file_drop_target(k, label, "Drop them anywhere in this window, or click here to browse.", active, installing)
        .key("drop-zone")
        .label("Browse for Extension Packages")
        .on_press(App::browse_packages)
}

fn extension_card(s: &App, k: &Kit, installed: &Installed) -> El {
    let manifest = &installed.manifest;
    let id = &manifest.id;
    let kind = manifest.kind;
    let label = display_label(manifest);
    let mut name = text(label.to_owned()).key(format!("site-{id}")).font(k.ty.body_medium).color(k.c.text_strong);
    if kind != Kind::Downloader
        && let Some(url) = crate::extensions::site_url(&manifest.description)
    {
        name = name
            .link(Link::new(0..label.len(), url).hover(LinkPaint::new().underline(k.c.text_strong)))
            .help("Open extension website")
            .on_link(|s: &mut App, url, tx| {
                if let Err(error) = tx.open_url(url) {
                    s.error(format!("Could not open website: {error}"));
                }
            });
    }

    let mut title = row().gap(FLACORA.spacing.label).center_y().flex_wrap()
        .child(name)
        .child(badge(k, format!("v{}", manifest.version)));
    if !manifest.requires_update() && let Some(latest) = extension_updates::newer(&s.extension_versions, id, &manifest.version) {
        let update_text = format!("v{latest} available");
        let link = Link::new(0..update_text.len(), EXTENSIONS_URL)
            .hover(LinkPaint::new().underline(k.c.info.fg));
        title = title.child(
            text(update_text)
                .key(format!("extension-update-{id}"))
                .role("status")
                .label(format!("Update available: version {latest}. Installed version {}. Download the package manually.", manifest.version))
                .help("Open Rentry to download the updated .fext package, then drop it into Flacora.")
                .font(k.ty.small_medium)
                .color(k.c.info.fg)
                .link(link)
                .on_link(|s: &mut App, url, tx| {
                    if let Err(error) = tx.open_url(url) {
                        s.error(format!("Could not open Rentry: {error}"));
                    }
                }),
        );
    }
    let mut info = col().items_start().gap(FLACORA.spacing.label).grow(1.0).shrink().min_w(0.0).child(title);
    let service_names = match kind {
        Kind::Lyrics => &[],
        Kind::Metadata => manifest.services.as_slice(),
        Kind::Downloader | Kind::Resolver => s.services_of(id, &manifest.services),
    };
    if !service_names.is_empty() {
        info = info.child(row().key(format!("services-{id}")).gap(FLACORA.spacing.label).center_y().flex_wrap()
            .children(service_names.iter().map(|service| service_badge(s, k, manifest, service))));
    }
    let header = row().key("header").w_full().gap(FLACORA.spacing.media).center_y()
        .child(kind_tile(k, id, kind))
        .child(info)
        .child(card_actions(s, k, installed));
    let mut body = col().w_full().child(header);
    if s.extension_details.as_deref()==Some(id){
        let enabled = !s.settings.disabled.contains(id);
        let toggle_id=id.clone();
        let switch=crate::astryx::switch(k,&format!("enable-{id}"),"Enabled",enabled,move |s:&mut App|s.toggle_extension(&toggle_id));
        let stats=s.settings.stats.get(id).cloned().unwrap_or_default().summary();
        let mut controls=row().w_full().center_y().gap(FLACORA.spacing.inline).flex_wrap()
            .child(text("Enabled").font(k.ty.small_medium).color(k.c.text_base)).child(switch)
            .child(text(stats).key(format!("stats-{id}")).font(k.ty.small).color(k.c.text_muted).grow(1.).wrap());
        if manifest.sha256.is_some(){
            let target=id.clone();
            controls=controls.child(widgets::button(k,&format!("verify-{id}"),"Verify SHA-256",Some(&icons::CIRCLE_CHECK),
                ButtonVariant::Outline,move |s:&mut App|s.verify_install(&target)));
        }
        let mut details=col().key(format!("extension-details-{id}")).w_full().pt(FLACORA.spacing.row).gap(FLACORA.spacing.inline)
            .child(Divider::horizontal().build(k)).child(controls);
        let version=extension_updates::newer(&s.extension_versions,id,&manifest.version);
        let notes=version.and_then(|v|s.extension_versions.notes.get(id).map(|notes|(v.to_string(),notes)))
            .or_else(||(!manifest.changelog.trim().is_empty()).then(||(manifest.version.clone(),&manifest.changelog)));
        if let Some((v,notes))=notes{
            details=details.child(text(format!("What’s new in v{v}")).font(k.ty.small_medium).color(k.c.text_strong))
                .child(text(notes.clone()).key(format!("changelog-{id}")).font(k.ty.small).color(k.c.text_muted).w_full().wrap());
        }
        body=body.child(details);
    }
    if !s.settings.disabled.contains(id) && let Some((reason, color)) = status_issue(s, k, id) {
        let open = s.extension_status_details.as_deref() == Some(id);
        let issue = text(reason).key(format!("status-detail-{id}"))
            .w_full().font(k.ty.text_xsmall).color(color).wrap();
        let details_id = id.clone();
        body = body.child(crate::astryx::status_details(k, open, issue, move |s: &mut App| {
            s.extension_status_details = (s.extension_status_details.as_deref() != Some(details_id.as_str()))
                .then(|| details_id.clone());
        }).key(format!("status-details-{id}")).pt(FLACORA.spacing.inline));
    }
    if !manifest.requires_update() && !manifest.options.is_empty() && s.extension_settings.as_deref() == Some(id) {
        let mut options = col().key(format!("extension-options-{id}")).w_full().gap(FLACORA.spacing.inline);
        for option in &manifest.options {
            options = options.child(
                row().w_full().gap(FLACORA.spacing.group).center_y().flex_wrap()
                    .child(text(widgets::title_case_label(&option.label)).font(k.ty.small_medium).color(k.c.text_strong).grow(1.0))
                    .child(widgets::extension_option(k, s, id, option, &format!("setting-{id}-{}", option.key))),
            );
        }
        body = body.child(col().key("settings-panel").w_full().pt(FLACORA.spacing.group).gap(FLACORA.spacing.group)
            .child(Divider::horizontal().build(k))
            .child(options));
    }
    card(k, format!("ext-{id}"), body)
}

fn kind_tile(k: &Kit, id: &str, kind: Kind) -> El {
    let (glyph, tile_index) = match kind {
        Kind::Downloader => (&icons::CLOUD_DOWNLOAD, 0),
        Kind::Resolver => (&icons::SHARE_2, 1),
        Kind::Lyrics => (&icons::MIC_VOCAL, 2),
        Kind::Metadata => (&icons::TAG, 3),
    };
    let [fill, ink] = k.colors.kind_tile(tile_index);
    el().key(format!("kind-{id}"))
        .role("img")
        .label(kind.label())
        .help(kind.label())
        .size(FLACORA.artwork.kind_tile, FLACORA.artwork.kind_tile)
        .radius(k.radius.md)
        .fill(fill)
        .center()
        .child(icon(glyph, FLACORA.artwork.kind_glyph).key(glyph.name).color(ink).a11y_hidden())
}

fn display_label(manifest: &crate::extensions::Manifest) -> &str {
    if manifest.id == "lrc-red" { "LRC Red" } else { &manifest.name }
}

fn service_badge(s: &App, k: &Kit, manifest: &crate::extensions::Manifest, name: &str) -> El {
    let service = services::by_name(name);
    let size = FLACORA.artwork.provider_inline;
    let logo = service.and_then(|service| widgets::provider_logo(s, service, size)).or_else(|| {
        if manifest.kind == Kind::Metadata && name.eq_ignore_ascii_case(&manifest.name) {
            widgets::metadata_logo(s, &manifest.id, size)
        } else {
            None
        }
    });
    let label = if name == manifest.name { display_label(manifest) } else { name };
    if let Some(logo) = logo {
        return badge_with_icon(k, service.map_or(label, |service| service.name), logo);
    }
    service_chip(k, service, label)
}

fn card_actions(s: &App, k: &Kit, installed: &Installed) -> El {
    let id = &installed.manifest.id;
    if s.removing.contains(id) {
        return row().gap(FLACORA.spacing.label).center_y()
            .child(Spinner::new().size(FLACORA.spinner.inline).build(k))
            .child(text("Removing…").font(k.ty.small).color(k.c.text_muted));
    }
    let confirming = s.confirm_action.as_ref() == Some(&ConfirmAction::RemoveExtension(id.clone()));
    let remove_id = id.to_owned();
    let disabled = s.importing > 0 || s.running_extension(id) || s.status_command_running(installed);
    let remove = if confirming {
        row()
            .gap(FLACORA.spacing.small)
            .center_y()
            .child(widgets::button(k, &format!("cancel-remove-{id}"), "Cancel", None, ButtonVariant::Ghost, |s: &mut App| {
                s.confirm_action = None;
            }))
            .child(
                widgets::button(k, &format!("remove-{id}"), "Confirm", Some(&icons::TRASH_2), ButtonVariant::Danger, move |s: &mut App| {
                    s.confirm_action = None;
                    s.remove(&remove_id);
                })
                .disabled(disabled),
            )
    } else {
        widgets::danger_icon_button(k, &format!("remove-{id}"), &icons::TRASH_2, "Remove", move |s: &mut App| {
            s.confirm_action = Some(ConfirmAction::RemoveExtension(remove_id.clone()));
        })
        .disabled(disabled)
    };
    let mut actions = row().gap(FLACORA.spacing.inline).center_y();
    if !installed.manifest.requires_update() && !installed.manifest.options.is_empty() {
        let id = id.clone();
        let expanded = s.extension_settings.as_deref() == Some(&id);
        let mut gear = widgets::icon_button(k, &format!("configure-{id}"), &icons::SETTINGS, "Extension Settings", move |s: &mut App| {
            s.extension_settings = (s.extension_settings.as_deref() != Some(&id)).then(|| id.clone());
        })
        .expanded(expanded);
        if expanded {
            gear = gear.fill(k.c.layer_04);
        }
        actions = actions.child(gear);
    }
    let target=id.clone();
    actions=actions.child(widgets::icon_button(k,&format!("details-{id}"),&icons::CIRCLE_INFO,"Extension Details",
        move |s:&mut App|s.extension_details=(s.extension_details.as_deref()!=Some(target.as_str())).then(||target.clone()))
        .expanded(s.extension_details.as_deref()==Some(id)));
    let status = if s.settings.disabled.contains(id) {
        badge(k,"Disabled").key(format!("disabled-{id}"))
    } else if installed.manifest.requires_update() {
        status_badge(k, &icons::TRIANGLE_ALERT, "Update Required", Some(k.c.warning))
            .key(format!("required-update-{id}")).help(crate::extensions::PACKAGE_UPDATE_REQUIRED)
    } else {
        online_status(s, k, id)
    };
    actions.child(status).child(remove)
}

fn status_issue(s: &App, k: &Kit, id: &str) -> Option<(String, rune::Color)> {
    if s.is_checking(id) {
        return None;
    }
    match s.extension_status.get(id) {
        Some(ExtensionStatus::Offline(reason)) if !reason.trim().is_empty() => Some((reason.clone(), k.c.danger.fg)),
        Some(ExtensionStatus::Unknown(reason)) if !reason.trim().is_empty() => Some((reason.clone(), k.c.warning.fg)),
        Some(ExtensionStatus::Services(services)) if services.is_empty() =>
            Some(("The extension reported no online services.".into(), k.c.danger.fg)),
        _ => None,
    }
}

fn online_status(s: &App, k: &Kit, id: &str) -> El {
    let checking = s.is_checking(id);
    let (glyph, label, colors, detail) = if checking {
        (&icons::CLOCK, "Checking…", None, "Checking online status.")
    } else {
        match s.extension_status.get(id) {
            Some(ExtensionStatus::Online) => (&icons::CIRCLE_CHECK, "Online", Some(k.c.success), "The status endpoint responded successfully."),
            Some(ExtensionStatus::Degraded) => (&icons::TRIANGLE_ALERT, "Degraded", Some(k.c.warning), "The endpoint reports degraded service."),
            Some(ExtensionStatus::Offline(_)) => (&icons::CIRCLE_X, "Offline", Some(k.c.danger), "The extension is offline."),
            Some(ExtensionStatus::Unknown(_)) => (&icons::TRIANGLE_ALERT, "Status Unknown", Some(k.c.warning), "The extension status is unknown."),
            Some(ExtensionStatus::Services(services)) if services.is_empty() =>
                (&icons::CIRCLE_X, "Offline", Some(k.c.danger), "The extension is offline."),
            Some(ExtensionStatus::Services(_)) => (&icons::CIRCLE_CHECK, "Online", Some(k.c.success), "The extension reported online services."),
            None => (&icons::CLOCK, "Not Checked", None, "Online status has not been checked yet."),
        }
    };
    let can_recheck = !checking && s.importing == 0 && !s.removing.contains(id);
    let help = if can_recheck { format!("{detail} Click to check again.") } else { detail.to_owned() };
    let key = format!("online-status-{id}");
    let badge = status_badge(k, glyph, label, colors);
    if can_recheck {
        let id = id.to_owned();
        return row().h(FLACORA.badge.interactive_height).px(FLACORA.spacing.small)
            .center().radius(FLACORA.badge.status_radius)
            .role("button")
            .label(label)
            .key(key).help(help)
            .focusable(true)
            .focus_ring(FOCUS_RING_WIDTH, FOCUS_RING_OFFSET, k.c.border_focus)
            .cursor(Cursor::Pointer)
            .hover(k.c.hover)
            .press(k.c.pressed)
            .on_press(move |s: &mut App| s.check_extension(&id))
            .child(badge.a11y_hidden());
    }
    badge.key(key).help(help)
}
