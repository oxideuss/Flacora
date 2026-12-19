//! Settings: download folder, appearance, default extensions, helpers, storage.

use super::theme::{CONTROL_HEIGHT, FLACORA, Kit};
use super::widgets::{self, card, section};
use crate::app::{App, ConfirmAction, HelperAction, RESOLVER_KEY};
use crate::helpers::Helper;
use crate::extensions::Kind;
use crate::icons;
use crate::output::{Filename, Folders, Layout};
use crate::services::SERVICES;
use crate::store::{self, Installed, Theme, ThemePreset};
use rune::{Color, El, FileDialogOptions, Icon, Tx, col, el, icon, row, text};
use crate::astryx::{Button, ButtonVariant, ControlSize, Divider, Dropdown, SegmentedControl};
use std::path::Path;

pub fn page(s: &App, k: &Kit, dark: bool, overlays: &mut Vec<El>) -> El {
    let head = widgets::page_title(k, "Settings", vec![]);
    let defaults = store::Settings::default();
    let downloads_changed = s.settings.output != defaults.output
        || s.settings.layout != defaults.layout
        || s.settings.auto_tag != defaults.auto_tag
        || s.settings.lyrics != defaults.lyrics;
    let appearance_changed = s.settings.theme != defaults.theme || s.settings.theme_preset != defaults.theme_preset;
    let organization = if s.settings.layout.filename == Filename::Custom {
        template_row(s, k)
    } else {
        folders_row(s, k, overlays)
    };
    let mut downloads = vec![folder_row(s, k), filename_row(s, k, overlays), organization, preview_row(s, k)];
    if s.download_tag_writers().next().is_some() {
        downloads.push(auto_tag_row(s, k));
    }
    if s.lyrics_providers().next().is_some() || s.settings.lyrics != defaults.lyrics {
        downloads.push(auto_lyrics_row(s, k, overlays));
        let label = "Embed Lyrics in FLAC";
        downloads.push(setting(k, "setting-embed-lyrics", label,
            "Also embed lyrics fetched automatically or from the Library. Keep the separate file and any existing lyrics tag.",
            crate::astryx::switch(k, "embed-lyrics", label, s.settings.lyrics.embed, |s: &mut App| {
                s.settings.lyrics.embed = !s.settings.lyrics.embed;
                s.save_settings();
            })));
    }
    let body = col()
        .key("settings-list")
        .gap(FLACORA.spacing.row)
        .child(reset_section(k, "Downloads", "reset-download-settings", downloads_changed, |s| {
            s.confirm_action = Some(ConfirmAction::ResetDownloadSettings);
        }))
        .child(group(k, "group-downloads", downloads))
        .child(reset_section(k, "Appearance", "reset-appearance", appearance_changed, App::reset_appearance_settings))
        .child(group(k, "group-appearance", vec![theme_preset_row(s, k, dark), theme_row(s, k)]))
        .child(reset_section(k, "Default Extension", "reset-default-extensions", !s.settings.preferred.is_empty(), App::reset_preferred_extensions))
        .child(group(k, "group-defaults", default_rows(s, k, overlays)))
        .child(helpers_heading(s, k))
        .child(group(k, "group-helpers", vec![ffmpeg_row(s, k), browser_row(s, k)]))
        .child(reset_section(k, "Queue", "reset-queue", s.settings.max_concurrent_jobs != defaults.max_concurrent_jobs || s.settings.resume_queue_on_start
            || s.settings.resolver_failover != defaults.resolver_failover || s.settings.retry_limit != defaults.retry_limit
            || s.settings.job_timeout_seconds != defaults.job_timeout_seconds || s.settings.downloader_failover != defaults.downloader_failover || !s.settings.destination_services.is_empty() || s.settings.force_destination, App::reset_queue_settings))
        .child(group(k, "group-queue", vec![concurrency_row(s, k), queue_startup_row(s, k), destination_row(s, k, overlays), destination_fallback_row(s, k), force_destination_row(s, k), resolver_failover_row(s, k), downloader_failover_row(s, k), retry_limit_row(s, k)]))
        .child(section(k, "Storage", None))
        .child(group(k, "group-storage", vec![cover_cache_row(s, k), history_row(s, k)]));
    if downloads_changed && s.confirm_action == Some(ConfirmAction::ResetDownloadSettings) {
        overlays.push(reset_downloads_dialog(k));
    }
    widgets::page("settings-page").child(head).child(widgets::page_scroll(k, body))
}

fn reset_section(k: &Kit, title: &str, key: &str, changed: bool, reset: impl Fn(&mut App) + 'static) -> El {
    let mut heading = row().w_full().min_h(CONTROL_HEIGHT).center_y().justify_between()
        .child(section(k, title, None));
    if changed {
        heading = heading.child(reset_button(k, title, key, reset));
    }
    heading
}

fn reset_button(k: &Kit, title: &str, key: &str, reset: impl Fn(&mut App) + 'static) -> El {
    widgets::button(k, key, "Reset to Default", Some(&icons::ROTATE_CCW), ButtonVariant::GhostMuted, reset)
        .label(format!("Reset {title} to Default"))
}

fn helpers_heading(s: &App, k: &Kit) -> El {
    let mut actions = row().gap(FLACORA.spacing.small).center_y();
    if s.settings.helpers != store::HelperPaths::default() {
        actions = actions.child(reset_button(k, "Helpers", "reset-helpers", App::reset_helpers));
    }
    actions = actions.child(widgets::icon_button(k, "refresh-tools", &icons::REFRESH_CW, "Refresh Helpers", |s: &mut App| {
        s.refresh_tools();
        s.check_helpers(true);
    }));
    row().w_full().center_y().justify_between().child(section(k, "Helpers", None)).child(actions)
}

fn reset_downloads_dialog(k: &Kit) -> El {
    let cancel = widgets::button(k, "cancel-reset-download-settings", "Cancel", None, ButtonVariant::Neutral, |s: &mut App| {
        s.confirm_action = None;
    });
    let reset = Button::new("Reset to Default")
        .variant(ButtonVariant::Submit)
        .control_size(ControlSize::Regular)
        .on_press_tx(|s: &mut App, tx: &mut Tx| {
            s.confirm_action = None;
            s.reset_download_settings();
            tx.focus_when_shown("change-output", false);
        })
        .action().build(k).key("confirm-reset-download-settings");
    widgets::confirmation_dialog(
        k,
        "reset-download-settings",
        "Reset download settings?",
        "This restores the default download folder, file naming, folder organization, tagging and lyrics settings.".into(),
        "reset-download-settings",
        cancel,
        reset,
    )
}

fn group(k: &Kit, key: &str, rows: Vec<El>) -> El {
    let mut body = col();
    let last = rows.len().saturating_sub(1);
    for (i, row) in rows.into_iter().enumerate() {
        body = body.child(row);
        if i < last {
            body = body.child(Divider::horizontal().build(k));
        }
    }
    card(k, key, body)
}

fn setting(k: &Kit, key: &str, title: &str, help: impl Into<String>, control: El) -> El {
    let label = setting_help(k, &format!("{key}-help"), title, setting_title(k, title), help);
    setting_with_title(key, label, None, control)
}

fn setting_with_title(key: &str, title: El, detail: Option<El>, control: El) -> El {
    let label = col().gap(FLACORA.spacing.text).child(title).children(detail);
    setting_row(key, label, control)
}

fn setting_title(k: &Kit, title: &str) -> El {
    text(title.to_owned()).font(k.ty.ui_medium).color(k.c.text_strong)
}

fn setting_help(k: &Kit, key: &str, label: &str, content: El, help: impl Into<String>) -> El {
    let help = help.into();
    row().key(key.to_owned()).role("group").label(label.to_owned())
        .self_start().gap(FLACORA.spacing.label).center_y()
        .description(help.clone()).help(help).help_side(rune::Side::Right)
        .child(content.a11y_hidden())
        .child(icon(&icons::CIRCLE_INFO, FLACORA.icons.inline).color(k.c.text_muted).a11y_hidden())
}

fn setting_row(key: &str, label: El, control: El) -> El {
    row()
        .key(key.to_owned())
        .w_full()
        .px(FLACORA.spacing.small)
        .py(FLACORA.spacing.row)
        .gap(FLACORA.spacing.section)
        .center_y()
        .flex_wrap()
        .child(label.w(FLACORA.settings.label_width).grow(1.0).shrink().min_w(FLACORA.settings.label_width))
        .child(control)
}

fn muted(k: &Kit, t: impl Into<String>) -> El {
    text(t.into()).font(k.ty.small).color(k.c.text_muted).wrap()
}

fn folder_row(s: &App, k: &Kit) -> El {
    let change = Button::new("Change…")
        .icon(&icons::FOLDER)
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Regular)
        .on_press_tx(|s: &mut App, tx: &mut Tx| {
            let options = FileDialogOptions { title: "Save Downloads To".into(), directory: Some(s.settings.output.clone()), ..Default::default() };
            tx.open_folder(options, |s: &mut App, result, _: &mut Tx| match result {
                Ok(Some(path)) => s.set_output(path),
                Ok(None) => {}
                Err(e) => s.error(format!("Folder picker: {e}")),
            });
        })
        .action().build(k)
        .key("change-output");
    let open = widgets::icon_button(k, "open-output", &icons::SQUARE_ARROW_UP_RIGHT, "Open Folder", |s: &mut App| s.open_output());
    let controls = row().gap(FLACORA.spacing.small).center_y().child(change).child(open);
    let output_text = s.settings.output.to_string_lossy().into_owned();
    setting_with_title(
        "setting-folder",
        setting_title(k, "Download Folder"),
        Some(text(output_text.clone())
            .font(k.ty.mono)
            .color(k.c.text_muted)
            .truncate()
            .help_when_truncated(output_text)),
        controls,
    )
}

fn filename_row(s: &App, k: &Kit, overlays: &mut Vec<El>) -> El {
    let labels = Filename::ALL.map(|value| value.label().to_owned());
    let selected = Filename::ALL.iter().position(|value| *value == s.settings.layout.filename).unwrap_or_default();
    let detail = if s.settings.layout.filename == Filename::NumberedArtistTitle {
        "Uses the file's track number when available."
    } else {
        "Choose how new audio files are named."
    };
    let control = Dropdown::new("filename", "File Name", &labels)
        .selected(selected)
        .open(s.settings_picker_open == Some("filename"))
        .width(FLACORA.settings.layout_picker_width)
        .build(k, overlays,
            |s: &mut App, open| s.settings_picker_open = open.then_some("filename"),
            |s: &mut App, i| {
                s.set_output_layout(Layout { filename: Filename::ALL[i], ..s.settings.layout.clone() });
            },
        );
    setting(k, "setting-filename", "File Name", detail, control)
}

fn folders_row(s: &App, k: &Kit, overlays: &mut Vec<El>) -> El {
    let labels = Folders::ALL.map(|value| value.label().to_owned());
    let selected = Folders::ALL.iter().position(|value| *value == s.settings.layout.folders).unwrap_or_default();
    let control = Dropdown::new("folders", "Folder Organization", &labels)
        .selected(selected)
        .open(s.settings_picker_open == Some("folders"))
        .width(FLACORA.settings.layout_picker_width)
        .build(k, overlays,
            |s: &mut App, open| s.settings_picker_open = open.then_some("folders"),
            |s: &mut App, i| {
                s.set_output_layout(Layout { folders: Folders::ALL[i], ..s.settings.layout.clone() });
            },
        );
    setting(k, "setting-folders", "Folder Organization", "Group new downloads inside the selected folder.", control)
}

fn template_row(s: &App, k: &Kit) -> El {
    let input = crate::astryx::TextInput::new(&s.template_draft).label("Relative Path Template")
        .on_edit(|s: &mut App| &mut s.template_draft)
        .on_submit(|s: &mut App, _| s.apply_template())
        .build(k).key("template-input").grow(1.0).min_w(0.0);
    let validation = crate::output::template::preview(&s.template_draft.text);
    let apply = widgets::button(k, "apply-template", "Apply", None, ButtonVariant::Submit, App::apply_template)
        .disabled(validation.is_err() || s.settings.layout.template == s.template_draft.text);
    let help = match validation {
        Ok(_) => muted(k, "Use / for folders and {artist}, {album_artist}, {album}, {year}, {disc}, {track:02}, {title} or {original}."),
        Err(error) => text(error).key("template-error").font(k.ty.small).color(k.c.danger.fg).wrap(),
    };
    col().key("setting-template").w_full().px(FLACORA.spacing.small).py(FLACORA.spacing.row).gap(FLACORA.spacing.small)
        .child(row().w_full().gap(FLACORA.spacing.inline).center_y().child(input).child(apply)).child(help)
}

fn preview_row(s: &App, k: &Kit) -> El {
    let example = if s.settings.layout.filename == Filename::Custom {
        crate::output::template::preview(&s.template_draft.text).map(|parts| {
            let file = parts.iter().fold(s.settings.output.clone(), |p, name| p.join(name));
            format!("{}.flac", file.display())
        }).unwrap_or_else(|_| "Fix the template to preview".to_owned())
    } else { layout_preview(&s.settings.output, &s.settings.layout) };
    row()
        .key("setting-preview")
        .w_full()
        .px(FLACORA.spacing.small)
        .py(FLACORA.spacing.inline)
        .gap(FLACORA.spacing.row)
        .center_y()
        .child(text("Path Preview").font(k.ty.small_medium).color(k.c.text_muted))
        .child(
            el().grow(1.0)
                .min_w(0.0)
                .px(FLACORA.spacing.row)
                .py(FLACORA.spacing.label)
                .radius(k.radius.xs)
                .fill(k.c.bg_deep)
                .border(FLACORA.border.normal, k.c.border_base)
                .child(
                    text(example.clone())
                        .key("layout-preview")
                        .font(k.ty.mono)
                        .color(k.c.text_base)
                        .truncate()
                        .help_when_truncated(example),
                ),
        )
}

fn concurrency_row(s: &App, k: &Kit) -> El {
    let labels = ["1", "2", "3", "4"];
    let current = Some(s.settings.max_concurrent_jobs.clamp(1, 4) - 1);
    setting(
        k,
        "setting-concurrency",
        "Concurrent Downloads",
        "Run up to this many downloads at once. Browser-backed extensions still run one at a time.",
        widgets::segmented(
            k,
            "concurrent-jobs",
            SegmentedControl::new(&labels, current)
                .label("Concurrent Downloads")
                .on_pick(|s: &mut App, i: usize, _: &mut Tx| s.set_max_concurrent_jobs(i + 1)),
        ),
    )
}

fn auto_tag_row(s: &App, k: &Kit) -> El {
    let label = "Automatically Tag Downloads";
    let on = s.settings.auto_tag;
    setting(k, "setting-auto-tag", label,
        "Update tags and cover art on new FLACs with a matching Web extension.",
        crate::astryx::switch(k, "auto-tag", label, on, App::toggle_auto_tag))
}

fn auto_lyrics_row(s: &App, k: &Kit, overlays: &mut Vec<El>) -> El {
    let label = "Automatically Get Lyrics";
    let mut labels = vec!["Off".to_owned()];
    let mut ids = vec![None];
    for item in s.lyrics_providers() {
        labels.push(item.manifest.name.clone());
        ids.push(Some(item.manifest.id.clone()));
    }
    let selected = ids.iter().position(|id| id == &s.settings.lyrics.provider).unwrap_or_else(|| {
        labels.push("Unavailable".to_owned());
        ids.push(s.settings.lyrics.provider.clone());
        ids.len() - 1
    });
    let control = Dropdown::new("auto-lyrics", label, &labels).selected(selected)
        .open(s.settings_picker_open == Some("auto-lyrics")).width(FLACORA.settings.default_picker_width)
        .build(k, overlays, |s: &mut App, open| s.settings_picker_open = open.then_some("auto-lyrics"),
            move |s: &mut App, index| {
                s.settings.lyrics.provider.clone_from(&ids[index]);
                s.save_settings();
            });
    setting(k, "setting-auto-lyrics", label, "Choose a lyrics extension for new downloads. It runs after automatic tagging.", control)
}

fn queue_startup_row(s: &App, k: &Kit) -> El {
    let label = "Start Restored Queue Automatically";
    setting(k, "setting-queue-startup", label,
        "Start queued work after reopening the app. Interrupted transfers restart unless the extension supports recovery.",
        crate::astryx::switch(k, "queue-startup", label, s.settings.resume_queue_on_start, |s: &mut App| {
            s.set_resume_queue_on_start(!s.settings.resume_queue_on_start);
        }))
}

fn resolver_failover_row(s: &App, k: &Kit) -> El {
    let label = "Try Another Link Resolver";
    setting(k, "setting-resolver-failover", label, "Try another compatible installed resolver when the preferred one fails.",
        crate::astryx::switch(k, "resolver-failover", label, s.settings.resolver_failover, |s: &mut App| {
            s.set_resolver_failover(!s.settings.resolver_failover);
        }))
}

fn destination_row(s: &App, k: &Kit, overlays: &mut Vec<El>) -> El {
    let mut labels = vec!["Ask Each Time".to_owned()];
    labels.extend(SERVICES[..crate::services::PRIMARY_DOWNLOAD_COUNT].iter().map(|service| service.name.to_owned()));
    let current = s.settings.destination_services.first().and_then(|key| SERVICES[..crate::services::PRIMARY_DOWNLOAD_COUNT].iter().position(|service| service.key == key)).map_or(0, |index| index+1);
    let control = Dropdown::new("resolved-destination", "Service After Resolving", &labels).selected(current)
        .open(s.settings_picker_open == Some("destination")).width(FLACORA.settings.default_picker_width)
        .build(k, overlays, |s: &mut App, open| s.settings_picker_open = open.then_some("destination"),
            |s: &mut App, index| s.set_destination(index.checked_sub(1).and_then(|index| SERVICES[..crate::services::PRIMARY_DOWNLOAD_COUNT].get(index))));
    setting(k, "setting-destination", "Service After Resolving", "Choose a destination for future resolved links. Missing services remain waiting for your choice.", control)
}

fn destination_fallback_row(s: &App, k: &Kit) -> El {
    let mut buttons = row().gap(FLACORA.spacing.label).flex_wrap();
    for service in &SERVICES[..crate::services::PRIMARY_DOWNLOAD_COUNT] {
        let index = s.settings.destination_services.iter().position(|key| key == service.key);
        let label = index.map_or_else(|| service.name.to_owned(), |index| format!("{}. {}", index+1, service.name));
        buttons = buttons.child(Button::new(label).variant(if index.is_some() { ButtonVariant::Submit } else { ButtonVariant::Neutral })
            .control_size(ControlSize::Small).disabled(s.settings.destination_services.is_empty() || index == Some(0))
            .on_press(move |s: &mut App| s.toggle_destination_fallback(service)).compact().build(k).key(format!("destination-fallback-{}",service.key)));
    }
    setting(k, "setting-destination-fallback", "Allowed Alternatives", "Click services in the order you allow. Used when an earlier destination is absent. A failed download can change platforms only with a known ISRC and compatible quality. Click again to remove.", buttons)
}

fn force_destination_row(s: &App, k: &Kit) -> El {
    let label = "Resolve All Links to Selected Service";
    setting(k, "setting-force-destination", label, "Also resolve directly downloadable links through your selected destination policy. Requires a compatible resolver.",
        crate::astryx::switch(k,"force-destination", label,s.settings.force_destination, App::toggle_force_destination))
}

fn downloader_failover_row(s: &App, k: &Kit) -> El {
    let label = "Try Another Downloader";
    setting(k, "setting-downloader-failover", label,"Try another installed extension on the same platform, preserving declared quality and options. Completed audio is kept for local recovery.",
        crate::astryx::switch(k,"downloader-failover",label,s.settings.downloader_failover,App::toggle_downloader_failover))
}

fn retry_limit_row(s: &App, k: &Kit) -> El {
    let labels = ["1", "2", "3", "4", "5"];
    setting(k, "setting-retry-limit", "Automatic Attempt Limit", "Maximum attempts per stage, including alternative extensions. Rate limits retain their waiting period.",
        widgets::segmented(k, "retry-limit", SegmentedControl::new(&labels, Some(s.settings.retry_limit.saturating_sub(1) as usize))
            .label("Automatic Attempt Limit").on_pick(|s: &mut App, index, _| s.set_retry_limit(index+1))))
}

fn layout_preview(output: &std::path::Path, layout: &Layout) -> String {
    let stem = layout.filename.stem("HUNTR_X - Golden", "HUNTR_X", "Golden", Some(1));
    let file = format!("{stem}.flac");
    let path = match layout.folders {
        Folders::Single => output.join(file),
        Folders::Artist => output.join("HUNTR_X").join(file),
        Folders::ArtistAlbum | Folders::TrackArtistAlbum => output.join("HUNTR_X").join("KPop Demon Hunters").join(file),
    };
    path.to_string_lossy().into_owned()
}

fn theme_preset_row(s: &App, k: &Kit, dark: bool) -> El {
    let choices = ThemePreset::ALL.into_iter().map(|preset| {
        crate::astryx::theme_option(k, &format!("theme-preset-{}", preset.key()), preset, dark,
            s.settings.theme_preset == preset, move |s: &mut App, _| s.set_theme_preset(preset))
    });
    col().key("setting-theme-preset").w_full().px(FLACORA.spacing.small).py(FLACORA.settings.preset_padding_y).gap(FLACORA.spacing.label)
        .child(setting_title(k, "Theme"))
        .child(row().key("theme-presets").role("radiogroup").label("Theme")
            .focus_group().w_full().gap(FLACORA.spacing.label).flex_wrap().children(choices))
}

fn theme_row(s: &App, k: &Kit) -> El {
    let labels = Theme::ALL.map(Theme::label);
    let current = Theme::ALL.iter().position(|t| *t == s.settings.theme);
    let detail = if s.settings.theme_preset == ThemePreset::Gothic {
        "Gothic uses a dark palette in every mode."
    } else {
        "Follow the system, or always use light or dark."
    };
    setting(
        k,
        "setting-theme",
        "Color Mode",
        detail,
        widgets::segmented(k, "theme", SegmentedControl::new(&labels, current)
            .label("Color Mode")
            .on_pick(|s: &mut App, i: usize, _: &mut Tx| s.set_theme(Theme::ALL[i])))
            .w(FLACORA.settings.mode_width),
    )
}

/// One row per service that two or more installed extensions can handle.
fn default_rows(s: &App, k: &Kit, overlays: &mut Vec<El>) -> Vec<El> {
    let mut rows = Vec::new();
    for service in &SERVICES[..crate::services::PRIMARY_DOWNLOAD_COUNT] {
        let Some(host) = service.primary_host() else { continue };
        if s.installed_downloaders_for(host).len() < 2 {
            continue;
        }
        let candidates = s.candidates_for(host);
        let help = match candidates.len() {
            0 => format!("No extensions can currently download from {}.", service.name),
            1 => format!("One extension can currently download from {}.", service.name),
            count => format!("{count} extensions can currently download from {}.", service.name),
        };
        rows.push(default_setting(
            s,
            k,
            service.key,
            service.name,
            help,
            candidates,
            overlays,
        ));
    }
    // The resolver to use when two or more are installed.
    let mut resolvers: Vec<_> = s.enabled_extensions()
        .filter(|i| i.manifest.kind == Kind::Resolver && !i.manifest.requires_update())
        .collect();
    resolvers.sort_by_key(|i| (crate::extensions::rank(&i.manifest), i.manifest.name.to_lowercase()));
    if resolvers.len() > 1 {
        rows.push(default_setting(
            s,
            k,
            RESOLVER_KEY,
            Kind::Resolver.label(),
            "Finds Spotify, Apple Music and YouTube tracks on a service you can download from.",
            resolvers,
            overlays,
        ));
    }
    if rows.is_empty() {
        rows.push(setting(
            k,
            "setting-defaults-empty",
            "One Extension per Service",
            "When two installed extensions can download from the same service, choose which one to use here.",
            el(),
        ));
    }
    rows
}

fn default_setting(
    s: &App,
    k: &Kit,
    pref_key: &'static str,
    title: &str,
    help: impl Into<String>,
    candidates: Vec<&Installed>,
    overlays: &mut Vec<El>,
) -> El {
    let key = format!("default-{pref_key}");
    let mut labels = vec!["Automatic".to_owned()];
    labels.extend(candidates.iter().map(|i| i.manifest.name.clone()));
    let ids: Vec<String> = candidates.iter().map(|i| i.manifest.id.clone()).collect();
    let current = s.settings.preferred.get(pref_key)
        .and_then(|id| ids.iter().position(|candidate| candidate == id))
        .map_or(0, |i| i + 1);
    let control = Dropdown::new(&key, title, &labels)
        .selected(current)
        .open(s.settings_picker_open == Some(pref_key))
        .width(FLACORA.settings.default_picker_width)
        .build(
            k,
            overlays,
            move |s: &mut App, open| s.settings_picker_open = open.then_some(pref_key),
            move |s: &mut App, i| {
                let chosen = i.checked_sub(1).and_then(|index| ids.get(index).cloned());
                s.set_preferred(pref_key, chosen);
            },
        );
    let label = setting_help(k, &format!("{key}-help"), title, setting_title(k, title), help);
    setting_with_title(&format!("setting-{key}"), label, None, control).justify_end()
}

fn ffmpeg_row(s: &App, k: &Kit) -> El {
    let path = s.settings.helpers.ffmpeg_dir.as_deref();
    let (status, glyph, color, version, help) = match s.tools.as_ref().map(|t| t.ffmpeg.as_deref()) {
        None => ("Checking", &icons::CLOCK, k.c.text_muted, None, None),
        Some(Some(version)) => ("Ready", &icons::CIRCLE_CHECK, k.c.success.fg, Some(version), None),
        Some(None) if path.is_some() => ("Unavailable", &icons::TRIANGLE_ALERT, k.c.warning.fg, None, None),
        Some(None) if store::CAN_DOWNLOAD_FFMPEG => (
            "On Demand", &icons::DOWNLOAD, k.c.text_muted, None,
            Some("Extensions that need FFmpeg download FFmpeg and ffprobe on first use."),
        ),
        Some(None) => (
            "Missing", &icons::TRIANGLE_ALERT, k.c.warning.fg, None,
            Some("Install FFmpeg and ffprobe and add them to PATH."),
        ),
    };
    let browse = helper_browse(k, "browse-ffmpeg", "Browse for FFmpeg", |s, tx| {
        let options = FileDialogOptions {
            title: "Select a Folder with FFmpeg and ffprobe".into(),
            directory: s.settings.helpers.ffmpeg_dir.clone(),
            ..Default::default()
        };
        tx.open_folder(options, |s: &mut App, result, _| match result {
            Ok(Some(path)) => s.choose_ffmpeg(path),
            Ok(None) => {}
            Err(error) => s.error(format!("FFmpeg folder picker: {error}")),
        });
    });
    let update = helper_update(s, k, Helper::Ffmpeg, version);
    let (status, glyph, color, version) = update.status.unwrap_or((status.to_owned(), glyph, color, version.map(str::to_owned)));
    let title = helper_title(k, "FFmpeg", &status, glyph, color);
    let title = match help.filter(|_| update.control.is_none()) {
        Some(help) => setting_help(k, "setting-ffmpeg-help", &format!("FFmpeg, {status}"), title, help),
        None => title,
    };
    setting_with_title("setting-ffmpeg", title, helper_detail(k, path, version.as_deref()), helper_controls(update.control, browse))
}

fn browser_row(s: &App, k: &Kit) -> El {
    let path = s.settings.helpers.browser_executable.as_deref();
    let (status, glyph, color, version, help) = match s.tools.as_ref().map(|t| t.browser.as_deref()) {
        None => ("Checking", &icons::CLOCK, k.c.text_muted, None, None),
        Some(Some(version)) => ("Installed", &icons::CIRCLE_CHECK, k.c.success.fg, Some(version), None),
        Some(None) if path.is_some() => ("Unavailable", &icons::TRIANGLE_ALERT, k.c.warning.fg, None, None),
        Some(None) => (
            "On Demand", &icons::DOWNLOAD, k.c.text_muted, None,
            Some("CloakBrowser downloads the first time an extension needs it."),
        ),
    };
    let browse = helper_browse(k, "browse-cloakbrowser", "Browse for CloakBrowser", |s, tx| {
        let options = FileDialogOptions {
            title: "Select the CloakBrowser Executable".into(),
            directory: Some(s.settings.helpers.browser_executable.as_deref().and_then(Path::parent)
                .map(Path::to_path_buf).unwrap_or_else(|| s.paths.browser())),
            ..Default::default()
        };
        #[cfg(windows)]
        let options = options.filter("Executables", &["exe"]);
        tx.open_file(options, |s: &mut App, result, _| match result {
            Ok(Some(path)) => s.choose_browser(path),
            Ok(None) => {}
            Err(error) => s.error(format!("CloakBrowser file picker: {error}")),
        });
    });
    let update = helper_update(s, k, Helper::Browser, version);
    let (status, glyph, color, version) = update.status.unwrap_or((status.to_owned(), glyph, color, version.map(str::to_owned)));
    let title = helper_title(k, "CloakBrowser", &status, glyph, color);
    let title = match help.filter(|_| update.control.is_none()) {
        Some(help) => setting_help(k, "setting-browser-help", &format!("CloakBrowser, {status}"), title, help),
        None => title,
    };
    setting_with_title("setting-browser", title, helper_detail(k, path, version.as_deref()), helper_controls(update.control, browse))
}

struct HelperUpdate {
    /// Status and version text replacing the row's own.
    status: Option<(String, &'static Icon, Color, Option<String>)>,
    control: Option<El>,
}

/// Install or update progress, or the button for a newer published build.
fn helper_update(s: &App, k: &Kit, helper: Helper, installed: Option<&str>) -> HelperUpdate {
    let id = match helper {
        Helper::Ffmpeg => "ffmpeg",
        Helper::Browser => "browser",
    };
    if let Some(progress) = s.helper_installs.get(&helper) {
        let percent = (progress * 100.0).round() as u32;
        let verb = if installed.is_some() { "Updating" } else { "Installing" };
        let target = s.helper_latest.as_ref().and_then(|latest| latest.get(helper)).map(|build| build.version.clone());
        let bar = crate::astryx::progress_bar(k, format!("helper-progress-{id}"), format!("{} {verb}", helper.name()), Some(*progress))
            .w(FLACORA.settings.default_picker_width);
        return HelperUpdate { status: Some((format!("{verb} {percent}%"), &icons::DOWNLOAD, k.c.text_muted, target)), control: Some(bar) };
    }
    let Some((action, build)) = s.helper_action(helper) else {
        return HelperUpdate { status: None, control: None };
    };
    let (label, status, version) = match action {
        HelperAction::Install => ("Install", None, format!("{} available", build.version)),
        HelperAction::Update => (
            "Update",
            Some("Update Available"),
            format!("{} → {}", installed.unwrap_or_default(), build.version),
        ),
    };
    let accessible = format!("{label} {} {}", helper.name(), build.version);
    let button = Button::new(label).icon(&icons::DOWNLOAD).variant(ButtonVariant::Outline).control_size(ControlSize::Regular)
        .on_press(move |s: &mut App| s.install_helper(helper)).action().build(k)
        .key(format!("{}-{id}", label.to_ascii_lowercase())).label(accessible);
    let status = status.map(|status| (status.to_owned(), &icons::CLOUD_DOWNLOAD, k.c.info.fg, Some(version.clone())));
    let status = status.or_else(|| (action == HelperAction::Install).then(|| ("Not Installed".to_owned(), &icons::DOWNLOAD, k.c.text_muted, Some(version))));
    HelperUpdate { status, control: Some(button) }
}

fn helper_controls(update: Option<El>, browse: El) -> El {
    row().gap(FLACORA.spacing.small).center_y().children(update).child(browse)
}

fn helper_browse(k: &Kit, key: &str, label: &str, press: impl Fn(&mut App, &mut Tx) + 'static) -> El {
    Button::new("Browse…").icon(&icons::FOLDER).variant(ButtonVariant::Neutral).control_size(ControlSize::Regular)
        .on_press_tx(press).action().build(k).key(key.to_owned()).label(label.to_owned())
}

fn helper_detail(k: &Kit, path: Option<&Path>, version: Option<&str>) -> Option<El> {
    if let Some(path) = path {
        let path = path.to_string_lossy().into_owned();
        Some(text(path.clone()).font(k.ty.mono).color(k.c.text_muted).truncate().help_when_truncated(path))
    } else {
        version.map(|value| muted(k, value))
    }
}

fn helper_title(k: &Kit, title: &str, status: &str, glyph: &'static Icon, color: Color) -> El {
    let status = row().gap(FLACORA.spacing.small).center_y()
        .child(icon(glyph, FLACORA.icons.inline).color(color))
        .child(text(status.to_owned()).font(k.ty.small_medium).color(color));
    row().gap(FLACORA.spacing.inline).center_y().child(setting_title(k, title)).child(status)
}

fn cover_cache_row(_s: &App, k: &Kit) -> El {
    let clear = widgets::button(
        k,
        "clear-cover-cache",
        "Clean Cache",
        Some(&icons::TRASH_2),
        ButtonVariant::Outline,
        App::clear_cover_cache,
    );
    setting(
        k,
        "setting-cover-cache",
        "Cover Art Cache",
        "Remove unused cached album artwork from the data folder.",
        clear,
    )
}

fn history_row(s: &App, k: &Kit) -> El {
    let count = s.history.len();
    let control = if count > 0 {
        widgets::button(k, "settings-clear-history", "Clear", Some(&icons::TRASH_2), ButtonVariant::Danger, |s: &mut App| s.clear_history())
    } else {
        el()
    };
    setting(
        k,
        "setting-history",
        "Library History",
        format!("{count} track{} in the Library. Clearing it keeps the files.", if count == 1 { "" } else { "s" }),
        control,
    )
}
