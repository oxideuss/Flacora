//! Settings in Winc's style: a menu on the left and the chosen section's rows on the right, each
//! row a title and description with its control at the end.

use super::icons::{self, Lucide};
use super::kit::{self, As, Tone, Variant, pal};
use super::theme::{self, Palette};
use crate::finishing;
use crate::app::{App, ConfirmAction, HelperAction, RESOLVER_KEY, SettingsSection};
use crate::compat::{FileDialogOptions, TextEdit, Tx};
use crate::extensions::Kind;
use crate::helpers::Helper;
use crate::output::{Filename, Folders, Layout};
use crate::preset::ThemePreset;
use crate::services::{self, PRIMARY_DOWNLOAD_COUNT, SERVICES, Service};
use crate::store::{self, Installed, Theme};
use cpui::Ui;
use std::path::Path;

const EXTENSIONS_URL: &str = "https://rentry.org/flacora";
const PALETTE: Lucide = Lucide::new("palette", r#"<path d="M12 22a1 1 0 0 1 0-20 10 9 0 0 1 10 9 5 5 0 0 1-5 5h-2.25a1.75 1.75 0 0 0-1.4 2.8l.3.4a1.75 1.75 0 0 1-1.4 2.8z"/><circle cx="13.5" cy="6.5" r=".5" fill="currentColor"/><circle cx="17.5" cy="10.5" r=".5" fill="currentColor"/><circle cx="6.5" cy="12.5" r=".5" fill="currentColor"/><circle cx="8.5" cy="7.5" r=".5" fill="currentColor"/>"#);
const WRENCH: Lucide = Lucide::new("wrench", r#"<path d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.106-3.105c.32-.322.863-.22.983.218a6 6 0 0 1-8.259 7.057l-7.91 7.91a1 1 0 0 1-2.999-3l7.91-7.91a6 6 0 0 1 7.057-8.259c.438.12.54.662.219.984z"/>"#);
const LIST_ORDERED: Lucide = Lucide::new("list-ordered", r#"<path d="M11 5h10"/><path d="M11 12h10"/><path d="M11 19h10"/><path d="M4 4h1v5"/><path d="M4 9h2"/><path d="M6.5 20H3.4c0-1 2.6-1.925 2.6-3.5a1.5 1.5 0 0 0-2.6-1.02"/>"#);

/// The menu, in order.
const SECTIONS: [(SettingsSection, &str, &str, Lucide); 7] = [
    (SettingsSection::Downloads, "downloads", "Downloads", icons::DOWNLOAD),
    (SettingsSection::Appearance, "appearance", "Appearance", PALETTE),
    (SettingsSection::Defaults, "defaults", "Default Extensions", icons::PUZZLE),
    (SettingsSection::Helpers, "helpers", "Helpers", WRENCH),
    (SettingsSection::Queue, "queue", "Queue", LIST_ORDERED),
    (SettingsSection::Storage, "storage", "Storage", icons::HARD_DRIVE),
    (SettingsSection::About, "about", "About", icons::CIRCLE_INFO),
];

/// What a frame asked for; applied once the page is built.
enum Intent {
    Section(SettingsSection),
    AskResetDownloads,
    ResetDownloads,
    CloseConfirm,
    ResetAppearance,
    ResetDefaults,
    ResetHelpers,
    ResetQueue,
    ChangeOutput,
    OpenOutput,
    Layout(Layout),
    Draft(TextEdit),
    ApplyTemplate,
    AutoTag,
    LyricsProvider(Option<String>),
    EmbedLyrics,
    Finishing(finishing::Preferences),
    Preset(ThemePreset),
    Theme(Theme),
    Preferred(&'static str, Option<String>),
    RefreshTools,
    BrowseFfmpeg,
    BrowseBrowser,
    InstallHelper(Helper),
    Concurrency(usize),
    QueueStartup(bool),
    Destination(Option<&'static Service>),
    Fallback(&'static Service),
    ForceDestination,
    ResolverFailover(bool),
    DownloaderFailover,
    RetryLimit(usize),
    ClearCovers,
    ClearHistory,
    CheckUpdate,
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
        Intent::Section(section) => s.settings_section = section,
        Intent::AskResetDownloads => s.confirm_action = Some(ConfirmAction::ResetDownloadSettings),
        Intent::ResetDownloads => {
            s.confirm_action = None;
            s.reset_download_settings();
            tx.focus_when_shown("change-output", false);
        }
        Intent::CloseConfirm => s.confirm_action = None,
        Intent::ResetAppearance => s.reset_appearance_settings(),
        Intent::ResetDefaults => s.reset_preferred_extensions(),
        Intent::ResetHelpers => s.reset_helpers(),
        Intent::ResetQueue => s.reset_queue_settings(),
        Intent::ChangeOutput => {
            let options = FileDialogOptions { title: "Save Downloads To".into(), directory: Some(s.settings.output.clone()), ..Default::default() };
            tx.open_folder(options, |s: &mut App, result, _: &mut Tx| match result {
                Ok(Some(path)) => s.set_output(path),
                Ok(None) => {}
                Err(e) => s.error(format!("Folder picker: {e}")),
            });
        }
        Intent::OpenOutput => s.open_output(),
        Intent::Layout(layout) => s.set_output_layout(layout),
        Intent::Draft(draft) => s.template_draft = draft,
        Intent::ApplyTemplate => s.apply_template(),
        Intent::AutoTag => s.toggle_auto_tag(),
        Intent::Finishing(finishing) => s.set_finishing(finishing),
        Intent::LyricsProvider(provider) => {
            s.settings.lyrics.provider = provider;
            s.save_settings();
        }
        Intent::EmbedLyrics => {
            s.settings.lyrics.embed = !s.settings.lyrics.embed;
            s.save_settings();
        }
        Intent::Preset(preset) => s.set_theme_preset(preset),
        Intent::Theme(theme) => s.set_theme(theme),
        Intent::Preferred(key, id) => s.set_preferred(key, id),
        Intent::RefreshTools => {
            s.refresh_tools();
            s.check_helpers(true);
        }
        Intent::BrowseFfmpeg => {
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
        }
        Intent::BrowseBrowser => {
            let directory = s.settings.helpers.browser_executable.as_deref().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_else(|| s.paths.browser());
            let options = FileDialogOptions { title: "Select the CloakBrowser Executable".into(), directory: Some(directory), ..Default::default() };
            #[cfg(windows)]
            let options = options.filter("Executables", &["exe"]);
            tx.open_file(options, |s: &mut App, result, _| match result {
                Ok(Some(path)) => s.choose_browser(path),
                Ok(None) => {}
                Err(error) => s.error(format!("CloakBrowser file picker: {error}")),
            });
        }
        Intent::InstallHelper(helper) => s.install_helper(helper),
        Intent::Concurrency(n) => s.set_max_concurrent_jobs(n),
        Intent::QueueStartup(on) => s.set_resume_queue_on_start(on),
        Intent::Destination(service) => s.set_destination(service),
        Intent::Fallback(service) => s.toggle_destination_fallback(service),
        Intent::ForceDestination => s.toggle_force_destination(),
        Intent::ResolverFailover(on) => s.set_resolver_failover(on),
        Intent::DownloaderFailover => s.toggle_downloader_failover(),
        Intent::RetryLimit(n) => s.set_retry_limit(n),
        Intent::ClearCovers => s.clear_cover_cache(),
        Intent::ClearHistory => s.clear_history(),
        Intent::CheckUpdate => s.recheck_app_update(),
        Intent::Open(url) => super::open_url(s, tx, &url),
    }
}

fn build(s: &App, ui: &mut Ui<'_>, out: &mut Vec<Intent>) {
    let current = s.settings_section;
    ui.key("settings-page", |ui| {
        ui.row().fill().pt(theme::PAGE_TOP).children(|ui| {
            kit::fit_page(ui);
            ui.column().h_fill().pl(kit::page_side()).children(|ui| nav(ui, current, out));
            // Keyed by section, so each has its own scroll position.
            ui.key(("settings-section", current as usize), |ui| {
                kit::page_scroll(ui, theme::PAGE_PAD, |ui| match current {
                    SettingsSection::Downloads => downloads(s, ui, out),
                    SettingsSection::Appearance => appearance(s, ui, out),
                    SettingsSection::Defaults => defaults(s, ui, out),
                    SettingsSection::Helpers => helpers(s, ui, out),
                    SettingsSection::Queue => queue(s, ui, out),
                    SettingsSection::Storage => storage(s, ui, out),
                    SettingsSection::About => about(s, ui, out),
                })
            });
        });
    });
    let open = downloads_changed(s, &store::Settings::default()) && s.confirm_action == Some(ConfirmAction::ResetDownloadSettings);
    match kit::confirm(
        ui,
        "reset-download-settings-dialog",
        open,
        "Reset download settings?",
        "This restores the default download folder, file naming, folder organization, tagging and lyrics settings.",
        "Cancel",
        "Reset to Default",
        false,
    ) {
        Some(true) => out.push(Intent::ResetDownloads),
        Some(false) => out.push(Intent::CloseConfirm),
        None => {}
    }
}

/// The menu; a click shows that section alone.
fn nav(ui: &mut Ui<'_>, current: SettingsSection, out: &mut Vec<Intent>) {
    let p = pal();
    kit::choices(ui, "Settings Section", |ui| {
        let menu = ui.column().w(160).gap(2).children_with_response(|ui| {
            for (section, id, label, glyph) in SECTIONS {
                let selected = current == section;
                let response = kit::pressable(ui, format!("settings-nav-{id}"), As::Choice(selected), label, |ui| {
                    kit::icon(ui, glyph, 15.0, if selected { p.accent } else { p.text_muted });
                    ui.text(label).w_fill().truncate().font_medium().text_color(if selected { p.text } else { p.text_muted });
                });
                if response.clicked() {
                    out.push(Intent::Section(section));
                }
            }
        });
        menu.1
    });
}

/// The rows of a section, level with the menu, and its optional actions under them. The menu names
/// the section.
fn section(ui: &mut Ui<'_>, id: &'static str, actions: impl FnOnce(&mut Ui<'_>), rows: impl FnOnce(&mut Ui<'_>)) {
    ui.key(("group", id), |ui| kit::group(ui, rows));
    ui.key(("section", id), |ui| {
        ui.row().w_fill().gap(6).items_center().children(|ui| {
            ui.spacer();
            actions(ui);
        });
    });
}

/// A row: title and description on the left, control on the right.
fn setting(ui: &mut Ui<'_>, key: &str, title: &str, detail: &str, control: impl FnOnce(&mut Ui<'_>)) {
    ui.key(key, |ui| {
        kit::group_row(ui, |ui| {
            kit::row_text(ui, title, Some(detail));
            ui.row().gap(6).items_center().children(control);
        });
    });
}

fn reset_button(ui: &mut Ui<'_>, key: &str, title: &str) -> bool {
    let bitmap = kit::glyph(ui, icons::ROTATE_CCW, pal().text_muted);
    kit::keyed(ui, key, |ui| ui.button("Reset to Default").icon(&bitmap).ghost().small().aria_label(format!("Reset {title} to Default")).response()).clicked()
}

fn switch(ui: &mut Ui<'_>, key: &str, label: &str, on: bool) -> bool {
    let mut value = on;
    kit::keyed(ui, key, |ui| ui.switch(&mut value, "").aria_label(label).response()).changed()
}

/// The primary download services as `'static` references.
fn primary_services() -> Vec<&'static Service> {
    SERVICES[..PRIMARY_DOWNLOAD_COUNT].iter().filter_map(|service| services::by_name(service.key)).collect()
}

fn downloads_changed(s: &App, defaults: &store::Settings) -> bool {
    s.settings.output != defaults.output || s.settings.layout != defaults.layout || s.settings.auto_tag != defaults.auto_tag || s.settings.lyrics != defaults.lyrics
        || s.settings.finishing != defaults.finishing
}

fn downloads(s: &App, ui: &mut Ui<'_>, out: &mut Vec<Intent>) {
    let p = pal();
    let defaults = store::Settings::default();
    let changed = downloads_changed(s, &defaults);
    let mut ask = false;
    section(
        ui,
        "downloads",
        |ui| {
            if changed && reset_button(ui, "reset-download-settings", "Downloads") {
                ask = true;
            }
        },
        |ui| {
            ui.key("setting-folder", |ui| {
                kit::group_row(ui, |ui| {
                    let path = s.settings.output.to_string_lossy().into_owned();
                    ui.column().w_fill().gap(2).layout_priority(0.5).children(|ui| {
                        ui.text("Download Folder").font_medium().text_color(p.text);
                        kit::line(ui, &path, |ui| {
                            ui.text(&path).text_sm().mono().truncate().text_color(p.text_muted);
                        });
                    });
                    if kit::button(ui, "change-output", "Change…", Some(icons::FOLDER), Variant::Outline).clicked() {
                        out.push(Intent::ChangeOutput);
                    }
                    if kit::icon_button(ui, "open-output", icons::SQUARE_ARROW_UP_RIGHT, "Open Folder").clicked() {
                        out.push(Intent::OpenOutput);
                    }
                });
            });
            kit::separator(ui);
            let detail = if s.settings.layout.filename == Filename::NumberedArtistTitle {
                "Uses the file's track number when available."
            } else {
                ""
            };
            setting(ui, "setting-filename", "File Name", detail, |ui| {
                let mut value = s.settings.layout.filename;
                let items: Vec<(Filename, &str)> = Filename::ALL.iter().map(|f| (*f, f.label())).collect();
                if kit::keyed(ui, "filename", |ui| ui.select(&mut value, &items).w(220).aria_label("File Name").response()).changed() {
                    out.push(Intent::Layout(Layout { filename: value, ..s.settings.layout.clone() }));
                }
            });
            kit::separator(ui);
            if s.settings.layout.filename == Filename::Custom {
                template_row(s, ui, out);
            } else {
                setting(ui, "setting-folders", "Folder Organization", "", |ui| {
                    let mut value = s.settings.layout.folders;
                    let items: Vec<(Folders, &str)> = Folders::ALL.iter().map(|f| (*f, f.label())).collect();
                    if kit::keyed(ui, "folders", |ui| ui.select(&mut value, &items).w(220).aria_label("Folder Organization").response()).changed() {
                        out.push(Intent::Layout(Layout { folders: value, ..s.settings.layout.clone() }));
                    }
                });
            }
            if s.settings.layout.has_album_folder() {
                kit::separator(ui);
                setting(ui, "setting-disc-folders", "Disc Folders", "CD1, CD2… for albums with several discs.", |ui| {
                    if switch(ui, "disc-folders", "Disc Folders", s.settings.layout.disc_folders) {
                        out.push(Intent::Layout(Layout { disc_folders: !s.settings.layout.disc_folders, ..s.settings.layout.clone() }));
                    }
                });
            }
            kit::separator(ui);
            preview_row(s, ui);
            if s.download_tag_writers().next().is_some() {
                kit::separator(ui);
                setting(ui, "setting-auto-tag", "Automatically Tag Downloads", "Uses a matching Web extension.", |ui| {
                    if switch(ui, "auto-tag", "Automatically Tag Downloads", s.settings.auto_tag) {
                        out.push(Intent::AutoTag);
                    }
                });
            }
            if s.lyrics_providers().next().is_some() || s.settings.lyrics != defaults.lyrics {
                kit::separator(ui);
                lyrics_row(s, ui, out);
                kit::separator(ui);
                setting(
                    ui,
                    "setting-embed-lyrics",
                    "Embed Lyrics in FLAC",
                    "The separate lyrics file and any existing lyrics tag stay.",
                    |ui| {
                        if switch(ui, "embed-lyrics", "Embed Lyrics in FLAC", s.settings.lyrics.embed) {
                            out.push(Intent::EmbedLyrics);
                        }
                    },
                );
            }
            finishing_rows(s, ui, out);
        },
    );
    if ask {
        out.push(Intent::AskResetDownloads);
    }
}

/// What happens to a downloaded FLAC last: ReplayGain and cover art.
fn finishing_rows(s: &App, ui: &mut Ui<'_>, out: &mut Vec<Intent>) {
    let current = &s.settings.finishing;
    kit::separator(ui);
    let detail = if current.gain == finishing::Gain::Album { "Album gain is added once every track of the album is downloaded." } else { "" };
    setting(ui, "setting-gain", "ReplayGain", detail, |ui| {
        let mut gain = current.gain;
        if kit::keyed(ui, "gain", |ui| ui.select(&mut gain, &finishing::Gain::ALL).w(200).aria_label("ReplayGain").response()).changed() {
            out.push(Intent::Finishing(finishing::Preferences { gain, ..current.clone() }));
        }
    });
    if s.settings.layout.has_album_folder() {
        kit::separator(ui);
        setting(ui, "setting-cover-file", "Save cover.jpg", "The full-size cover, once per album folder.", |ui| {
            if switch(ui, "cover-file", "Save cover.jpg", current.cover_file) {
                out.push(Intent::Finishing(finishing::Preferences { cover_file: !current.cover_file, ..current.clone() }));
            }
        });
    }
    kit::separator(ui);
    setting(ui, "setting-cover-side", "Embedded Cover Size", "", |ui| {
        let mut cover_side = current.cover_side;
        if kit::keyed(ui, "cover-side", |ui| ui.select(&mut cover_side, &finishing::COVER_SIDES).w(200).aria_label("Embedded Cover Size").response()).changed() {
            out.push(Intent::Finishing(finishing::Preferences { cover_side, ..current.clone() }));
        }
    });
}

fn template_row(s: &App, ui: &mut Ui<'_>, out: &mut Vec<Intent>) {
    let p = pal();
    ui.key("setting-template", |ui| {
        ui.column().w_fill().px(14).py(10).gap(6).children(|ui| {
            ui.text("Relative Path Template").font_medium().text_color(p.text);
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                let mut draft = s.template_draft.clone();
                let response = kit::text_field(ui, "template-input", &mut draft, "Relative Path Template", None);
                let valid = crate::output::template::preview(&draft.text).is_ok();
                let differs = s.settings.layout.template != draft.text;
                if draft != s.template_draft {
                    out.push(Intent::Draft(draft));
                }
                if response.submitted() {
                    out.push(Intent::ApplyTemplate);
                }
                if kit::button_if(ui, "apply-template", "Apply", None, Variant::Primary, valid && differs) {
                    out.push(Intent::ApplyTemplate);
                }
            });
            match crate::output::template::preview(&s.template_draft.text) {
                Ok(_) => {
                    ui.text("Use / for folders and {artist}, {album_artist}, {album}, {year}, {disc}, {track:02}, {title} or {original}.")
                        .text_sm()
                        .text_color(p.text_muted);
                }
                Err(error) => {
                    ui.key("template-error", |ui| {
                        ui.text(error).text_sm().text_color(p.error);
                    });
                }
            }
        });
    });
}

fn preview_row(s: &App, ui: &mut Ui<'_>) {
    let p = pal();
    let example = if s.settings.layout.filename == Filename::Custom {
        crate::output::template::preview(&s.template_draft.text)
            .map(|parts| {
                let file = parts.iter().fold(s.settings.output.clone(), |p, name| p.join(name));
                format!("{}.flac", file.display())
            })
            .unwrap_or_else(|_| "Fix the Template to Preview".to_owned())
    } else {
        layout_preview(&s.settings.output, &s.settings.layout)
    };
    ui.key("setting-preview", |ui| {
        kit::group_row(ui, |ui| {
            ui.text("Path Preview").text_sm().font_medium().text_color(p.text_muted);
            let (_, field) = ui.row().w_fill().px(10).py(5).rounded(theme::RADIUS_ROW).bg(p.card).border(1, p.separator).children_with_response(|ui| {
                ui.key("layout-preview", |ui| {
                    ui.text(&example).text_sm().mono().truncate().text_color(p.text);
                });
            });
            kit::tip(ui, &field, &example);
        });
    });
}

fn layout_preview(output: &Path, layout: &Layout) -> String {
    let stem = layout.filename.stem("HUNTR_X - Golden", "HUNTR_X", "Golden", Some(1));
    let file = format!("{stem}.flac");
    let path = match layout.folders {
        Folders::Single => output.join(file),
        Folders::Artist => output.join("HUNTR_X").join(file),
        Folders::ArtistAlbum | Folders::TrackArtistAlbum => output.join("HUNTR_X").join("KPop Demon Hunters").join(file),
    };
    path.to_string_lossy().into_owned()
}

fn lyrics_row(s: &App, ui: &mut Ui<'_>, out: &mut Vec<Intent>) {
    let mut items: Vec<(Option<String>, String)> = vec![(None, "Off".to_owned())];
    items.extend(s.lyrics_providers().map(|item| (Some(item.manifest.id.clone()), item.manifest.name.clone())));
    if !items.iter().any(|(id, _)| *id == s.settings.lyrics.provider) {
        items.push((s.settings.lyrics.provider.clone(), "Unavailable".to_owned()));
    }
    setting(ui, "setting-auto-lyrics", "Automatically Get Lyrics", "", |ui| {
        let mut value = s.settings.lyrics.provider.clone();
        if kit::keyed(ui, "auto-lyrics", |ui| ui.select(&mut value, &items).w(200).aria_label("Automatically Get Lyrics").response()).changed() {
            out.push(Intent::LyricsProvider(value));
        }
    });
}

fn appearance(s: &App, ui: &mut Ui<'_>, out: &mut Vec<Intent>) {
    let p = pal();
    let defaults = store::Settings::default();
    let changed = s.settings.theme != defaults.theme || s.settings.theme_preset != defaults.theme_preset;
    let mut reset = false;
    section(
        ui,
        "appearance",
        |ui| {
            if changed && reset_button(ui, "reset-appearance", "Appearance") {
                reset = true;
            }
        },
        |ui| {
            ui.key("setting-theme-preset", |ui| {
                ui.column().w_fill().px(14).py(10).gap(10).children(|ui| {
                    kit::row_text(ui, "Theme", None);
                    kit::choices(ui, "Theme", |ui| {
                        let cards = ui.flow().w_fill().gap(8).children_with_response(|ui| {
                            for preset in ThemePreset::ALL {
                                if swatch(ui, preset, p.dark, s.settings.theme_preset == preset) {
                                    out.push(Intent::Preset(preset));
                                }
                            }
                        });
                        cards.1
                    });
                });
            });
            kit::separator(ui);
            let detail = if s.settings.theme_preset == ThemePreset::Gothic {
                "Gothic uses a dark palette in every mode."
            } else {
                ""
            };
            setting(ui, "setting-theme", "Color Mode", detail, |ui| {
                let mut value = s.settings.theme;
                let items: Vec<(Theme, &str)> = Theme::ALL.iter().map(|t| (*t, t.label())).collect();
                if kit::tabs(ui, "theme", "Color Mode", &mut value, &items) {
                    out.push(Intent::Theme(value));
                }
            });
        },
    );
    if reset {
        out.push(Intent::ResetAppearance);
    }
}

/// A preset card: a small window drawn in its colours, and its name. Returns whether it was chosen.
fn swatch(ui: &mut Ui<'_>, preset: ThemePreset, dark: bool, selected: bool) -> bool {
    let p = pal();
    let colors = Palette::new(preset, dark);
    let response = kit::keyed(ui, format_args!("theme-preset-{}", preset.key()), |ui| {
        let area = ui
            .column()
            .w(88)
            .p(6)
            .gap(6)
            .rounded(theme::RADIUS_GROUP)
            .bg(if selected { p.selected } else { p.card })
            .border(if selected { 2 } else { 1 }, if selected { p.accent } else { p.separator })
            .hover(|st| if selected { st } else { st.bg(p.press_over(p.card)) });
        kit::press(area, As::Choice(selected), theme::RADIUS_GROUP, preset.label(), |ui| {
            ui.row().w_fill().h(46).p(4).gap(4).rounded(theme::RADIUS_ROW).bg(colors.frame).children(|ui| {
                ui.column().w(22).h_fill().rounded(4).bg(colors.card).p(4).gap(3).children(|ui| {
                    ui.row().w_fill().h(4).rounded(2).bg(colors.accent).children(|_| {});
                    ui.row().w_fill().h(4).rounded(2).bg(colors.text_dim).children(|_| {});
                    ui.row().w_fill().h(4).rounded(2).bg(colors.text_dim).children(|_| {});
                });
                ui.column().w_fill().h_fill().rounded(4).bg(colors.card).p(5).gap(4).children(|ui| {
                    ui.row().w(36).h(5).rounded(2).bg(colors.text).children(|_| {});
                    ui.row().w_fill().h(4).rounded(2).bg(colors.text_dim).children(|_| {});
                    ui.row().w(18).h(8).rounded(3).bg(colors.accent_fill).children(|_| {});
                });
            });
            ui.row().w_fill().gap(4).items_center().children(|ui| {
                ui.text(preset.label()).text_sm().font_medium().w_fill().truncate().text_color(if selected { p.text } else { p.text_muted });
                if selected {
                    kit::icon(ui, icons::CHECK, 13.0, p.accent);
                }
            });
        })
    });
    crate::ui::kit::tip(ui, &response, preset.label());
    response.clicked()
}

fn defaults(s: &App, ui: &mut Ui<'_>, out: &mut Vec<Intent>) {
    let mut rows: Vec<(&'static str, String, String, Vec<&Installed>)> = Vec::new();
    for service in primary_services() {
        let Some(host) = service.primary_host() else { continue };
        if s.installed_downloaders_for(host).len() < 2 {
            continue;
        }
        let candidates = s.candidates_for(host);
        let help = match candidates.len() {
            0 => "No extension is available right now.".to_owned(),
            _ => String::new(),
        };
        rows.push((service.key, service.name.to_owned(), help, candidates));
    }
    let mut resolvers: Vec<&Installed> = s.enabled_extensions().filter(|i| i.manifest.kind == Kind::Resolver && !i.manifest.requires_update()).collect();
    resolvers.sort_by_key(|i| (crate::extensions::rank(&i.manifest), i.manifest.name.to_lowercase()));
    if resolvers.len() > 1 {
        rows.push((RESOLVER_KEY, Kind::Resolver.label().to_owned(), "For Spotify, Apple Music and YouTube links.".to_owned(), resolvers));
    }
    let mut reset = false;
    section(
        ui,
        "defaults",
        |ui| {
            if !s.settings.preferred.is_empty() && reset_button(ui, "reset-default-extensions", "Default Extensions") {
                reset = true;
            }
        },
        |ui| {
            if rows.is_empty() {
                setting(
                    ui,
                    "setting-defaults-empty",
                    "One Extension per Service",
                    "With two or more, choose which one to use here.",
                    |_| {},
                );
            }
            for (i, (pref_key, title, help, candidates)) in rows.iter().enumerate() {
                if i > 0 {
                    kit::separator(ui);
                }
                let pref_key: &'static str = pref_key;
                let mut items: Vec<(Option<String>, String)> = vec![(None, "Automatic".to_owned())];
                items.extend(candidates.iter().map(|c| (Some(c.manifest.id.clone()), c.manifest.name.clone())));
                let current = s.settings.preferred.get(pref_key).filter(|id| items.iter().any(|(v, _)| v.as_ref() == Some(*id))).cloned();
                ui.key(format!("setting-default-{pref_key}"), |ui| {
                    kit::group_row(ui, |ui| {
                        let logo = services::by_name(pref_key).filter(|_| pref_key != RESOLVER_KEY).and_then(|service| s.provider_logos.get(service.key));
                        if logo.is_some() {
                            kit::logo(ui, logo, 18.0);
                        } else {
                            kit::icon(ui, icons::SHARE_2, 16.0, pal().text_muted);
                        }
                        kit::row_text(ui, title, Some(help));
                        let mut value = current.clone();
                        if kit::keyed(ui, format!("default-{pref_key}"), |ui| ui.select(&mut value, &items).w(200).aria_label(title).response()).changed() {
                            out.push(Intent::Preferred(pref_key, value));
                        }
                    });
                });
            }
        },
    );
    if reset {
        out.push(Intent::ResetDefaults);
    }
}

fn helpers(s: &App, ui: &mut Ui<'_>, out: &mut Vec<Intent>) {
    let refresh = kit::glyph(ui, icons::REFRESH_CW, pal().text_muted);
    let mut head = Vec::new();
    section(
        ui,
        "helpers",
        |ui| {
            if s.settings.helpers != store::HelperPaths::default() && reset_button(ui, "reset-helpers", "Helpers") {
                head.push(Intent::ResetHelpers);
            }
            if kit::keyed(ui, "refresh-tools", |ui| ui.button("Refresh").icon(&refresh).ghost().small().aria_label("Refresh Helpers").response()).clicked() {
                head.push(Intent::RefreshTools);
            }
        },
        |ui| {
            helper_row(s, ui, Helper::Ffmpeg, out);
            kit::separator(ui);
            helper_row(s, ui, Helper::Browser, out);
        },
    );
    out.extend(head);
}

fn helper_row(s: &App, ui: &mut Ui<'_>, helper: Helper, out: &mut Vec<Intent>) {
    let p = pal();
    let ffmpeg = helper == Helper::Ffmpeg;
    let (id, key, path) = if ffmpeg {
        ("ffmpeg", "setting-ffmpeg", s.settings.helpers.ffmpeg_dir.as_deref())
    } else {
        ("browser", "setting-browser", s.settings.helpers.browser_executable.as_deref())
    };
    let tool = s.tools.as_ref().map(|t| if ffmpeg { t.ffmpeg.as_deref() } else { t.browser.as_deref() });
    let (mut status, mut glyph, mut tone, mut version, help): (String, Lucide, Tone, Option<String>, Option<&str>) = match tool {
        None => ("Checking".into(), icons::CLOCK, Tone::Neutral, None, None),
        Some(Some(v)) => ((if ffmpeg { "Ready" } else { "Installed" }).into(), icons::CIRCLE_CHECK, Tone::Success, Some(v.to_owned()), None),
        Some(None) if path.is_some() => ("Unavailable".into(), icons::TRIANGLE_ALERT, Tone::Warning, None, None),
        Some(None) if !ffmpeg => ("On Demand".into(), icons::DOWNLOAD, Tone::Neutral, None, Some("CloakBrowser downloads the first time an extension needs it.")),
        Some(None) if store::CAN_DOWNLOAD_FFMPEG => {
            ("On Demand".into(), icons::DOWNLOAD, Tone::Neutral, None, Some("Extensions that need FFmpeg download FFmpeg and ffprobe on first use."))
        }
        Some(None) => ("Missing".into(), icons::TRIANGLE_ALERT, Tone::Warning, None, Some("Install FFmpeg and ffprobe and add them to PATH.")),
    };
    let installed = version.clone();
    let mut progress = None;
    let mut button = None;
    if let Some(fraction) = s.helper_installs.get(&helper) {
        let verb = if installed.is_some() { "Updating" } else { "Installing" };
        status = format!("{verb} {}%", (fraction * 100.0).round() as u32);
        glyph = icons::DOWNLOAD;
        tone = Tone::Accent;
        version = s.helper_latest.as_ref().and_then(|latest| latest.get(helper)).map(|build| build.version.clone());
        progress = Some(*fraction);
    } else if let Some((action, build)) = s.helper_action(helper) {
        match action {
            HelperAction::Install => {
                status = "Not Installed".into();
                glyph = icons::DOWNLOAD;
                tone = Tone::Neutral;
                version = Some(format!("{} Available", build.version));
                button = Some(("Install", format!("install-{id}"), format!("Install {} {}", helper.name(), build.version)));
            }
            HelperAction::Update => {
                status = "Update Available".into();
                glyph = icons::CLOUD_DOWNLOAD;
                tone = Tone::Accent;
                version = Some(format!("{} → {}", installed.as_deref().unwrap_or_default(), build.version));
                button = Some(("Update", format!("update-{id}"), format!("Update {} {}", helper.name(), build.version)));
            }
        }
    }
    let help = help.filter(|_| button.is_none() && progress.is_none());
    ui.key(key, |ui| {
        kit::group_row(ui, |ui| {
            ui.column().w_fill().gap(3).layout_priority(0.5).children(|ui| {
                ui.row().gap(8).items_center().children(|ui| {
                    ui.text(helper.name()).font_medium().text_color(p.text);
                    kit::pill_icon(ui, glyph, &status, tone);
                });
                if let Some(path) = path {
                    kit::line(ui, path.display(), |ui| {
                        ui.text(path.display()).text_sm().mono().truncate().text_color(p.text_muted);
                    });
                } else if let Some(version) = &version {
                    ui.text(version).text_sm().text_color(p.text_muted);
                }
                if let Some(help) = help {
                    ui.text(help).text_sm().text_color(p.text_muted);
                }
            });
            if let Some(fraction) = progress {
                ui.column().w(160).children(|ui| {
                    ui.key(format!("helper-progress-{id}"), |ui| kit::progress(ui, Some(fraction)));
                });
            }
            if let Some((label, key, accessible)) = &button {
                let bitmap = kit::glyph(ui, icons::DOWNLOAD, p.text);
                if kit::keyed(ui, key, |ui| ui.button(*label).icon(&bitmap).outline().aria_label(accessible).response()).clicked() {
                    out.push(Intent::InstallHelper(helper));
                }
            }
            let (browse_key, label) = if ffmpeg { ("browse-ffmpeg", "Browse for FFmpeg") } else { ("browse-cloakbrowser", "Browse for CloakBrowser") };
            let bitmap = kit::glyph(ui, icons::FOLDER, p.text);
            if kit::keyed(ui, browse_key, |ui| ui.button("Browse…").icon(&bitmap).outline().aria_label(label).response()).clicked() {
                out.push(if ffmpeg { Intent::BrowseFfmpeg } else { Intent::BrowseBrowser });
            }
        });
    });
}

fn queue(s: &App, ui: &mut Ui<'_>, out: &mut Vec<Intent>) {
    let d = store::Settings::default();
    let st = &s.settings;
    let changed = st.max_concurrent_jobs != d.max_concurrent_jobs
        || st.resume_queue_on_start
        || st.resolver_failover != d.resolver_failover
        || st.retry_limit != d.retry_limit
        || st.job_timeout_seconds != d.job_timeout_seconds
        || st.downloader_failover != d.downloader_failover
        || !st.destination_services.is_empty()
        || st.force_destination;
    let mut reset = false;
    let primary = primary_services();
    section(
        ui,
        "queue",
        |ui| {
            if changed && reset_button(ui, "reset-queue", "Queue") {
                reset = true;
            }
        },
        |ui| {
            setting(ui, "setting-concurrency", "Concurrent Downloads", "Browser-backed extensions still run one at a time.", |ui| {
                let mut value = st.max_concurrent_jobs.clamp(1, 4);
                if kit::tabs(ui, "concurrent-jobs", "Concurrent Downloads", &mut value, &[(1, "1"), (2, "2"), (3, "3"), (4, "4")]) {
                    out.push(Intent::Concurrency(value));
                }
            });
            kit::separator(ui);
            setting(
                ui,
                "setting-queue-startup",
                "Start Restored Queue Automatically",
                "",
                |ui| {
                    if switch(ui, "queue-startup", "Start Restored Queue Automatically", st.resume_queue_on_start) {
                        out.push(Intent::QueueStartup(!st.resume_queue_on_start));
                    }
                },
            );
            kit::separator(ui);
            setting(
                ui,
                "setting-destination",
                "Service After Resolving",
                "Tracks missing there wait for your choice.",
                |ui| {
                    let mut items: Vec<(Option<&'static str>, &str)> = vec![(None, "Ask Each Time")];
                    items.extend(primary.iter().map(|service| (Some(service.key), service.name)));
                    let mut value = st.destination_services.first().and_then(|key| primary.iter().find(|service| service.key == key)).map(|service| service.key);
                    if kit::keyed(ui, "resolved-destination", |ui| ui.select(&mut value, &items).w(200).aria_label("Service After Resolving").response()).changed() {

                        out.push(Intent::Destination(value.and_then(services::by_name)));
                    }
                },
            );
            kit::separator(ui);
            ui.key("setting-destination-fallback", |ui| {
                ui.column().w_fill().px(14).py(10).gap(8).children(|ui| {
                    kit::row_text(
                        ui,
                        "Allowed Alternatives",
                        Some("Used in the order you click. A failed download switches services only for the same recording and quality."),
                    );
                    ui.flow().w_fill().gap(6).children(|ui| {
                        for service in &primary {
                            let index = st.destination_services.iter().position(|key| key == service.key);
                            let label = index.map_or_else(|| service.name.to_owned(), |index| format!("{}. {}", index + 1, service.name));
                            let enabled = !st.destination_services.is_empty() && index != Some(0);
                            let variant = if index.is_some() { Variant::Primary } else { Variant::Outline };
                            if kit::button_if(ui, &format!("destination-fallback-{}", service.key), &label, None, variant, enabled) {
                                out.push(Intent::Fallback(service));
                            }
                        }
                    });
                });
            });
            kit::separator(ui);
            setting(
                ui,
                "setting-force-destination",
                "Resolve All Links to Selected Service",
                "Includes links that could be downloaded directly.",
                |ui| {
                    if switch(ui, "force-destination", "Resolve All Links to Selected Service", st.force_destination) {
                        out.push(Intent::ForceDestination);
                    }
                },
            );
            kit::separator(ui);
            setting(ui, "setting-resolver-failover", "Try Another Link Resolver", "When the preferred one fails.", |ui| {
                if switch(ui, "resolver-failover", "Try Another Link Resolver", st.resolver_failover) {
                    out.push(Intent::ResolverFailover(!st.resolver_failover));
                }
            });
            kit::separator(ui);
            setting(
                ui,
                "setting-downloader-failover",
                "Try Another Downloader",
                "Stays on the same service, quality and options.",
                |ui| {
                    if switch(ui, "downloader-failover", "Try Another Downloader", st.downloader_failover) {
                        out.push(Intent::DownloaderFailover);
                    }
                },
            );
            kit::separator(ui);
            setting(
                ui,
                "setting-retry-limit",
                "Automatic Attempt Limit",
                "Includes attempts with other extensions.",
                |ui| {
                    let mut value = usize::from(st.retry_limit).clamp(1, 5);
                    if kit::tabs(ui, "retry-limit", "Automatic Attempt Limit", &mut value, &[(1, "1"), (2, "2"), (3, "3"), (4, "4"), (5, "5")]) {
                        out.push(Intent::RetryLimit(value));
                    }
                },
            );
        },
    );
    if reset {
        out.push(Intent::ResetQueue);
    }
}

fn storage(s: &App, ui: &mut Ui<'_>, out: &mut Vec<Intent>) {
    section(ui, "storage", |_| {}, |ui| {
        setting(ui, "setting-cover-cache", "Cover Art Cache", "Only unused covers are removed.", |ui| {
            if kit::button(ui, "clear-cover-cache", "Clean Cache", Some(icons::TRASH_2), Variant::Outline).clicked() {
                out.push(Intent::ClearCovers);
            }
        });
        kit::separator(ui);
        let count = s.history.len();
        let detail = format!("{count} track{} in the Library. Clearing it keeps the files.", if count == 1 { "" } else { "s" });
        setting(ui, "setting-history", "Library History", &detail, |ui| {
            if count > 0 && kit::button(ui, "settings-clear-history", "Clear", Some(icons::TRASH_2), Variant::Danger).clicked() {
                out.push(Intent::ClearHistory);
            }
        });
    });
}

fn about(s: &App, ui: &mut Ui<'_>, out: &mut Vec<Intent>) {
    let p = pal();
    section(ui, "about", |_| {}, |ui| {
        ui.key("setting-app-version", |ui| {
            kit::group_row(ui, |ui| {
                ui.row().size(32, 32).rounded(theme::RADIUS_GROUP).bg(p.card).border(1, p.separator).center().children(|ui| {
                    if !kit::logo(ui, s.logo.as_ref(), 20.0) {
                        kit::icon(ui, icons::DISC, 18.0, p.accent);
                    }
                });
                ui.column().w_fill().gap(2).layout_priority(0.5).children(|ui| {
                    ui.row().gap(8).items_center().children(|ui| {
                        ui.text("Flacora").font_semibold().text_color(p.text);
                        kit::pill(ui, &format!("v{}", crate::updates::CURRENT_VERSION), Tone::Neutral);
                        if let Some(release) = &s.available_update {
                            kit::pill_icon(ui, icons::CLOUD_DOWNLOAD, &format!("v{} Available", release.version), Tone::Accent);
                        }
                    });
                    let detail = if s.checking_app_update {
                        "Checking for a Newer Release…"
                    } else {
                        ""
                    };
                    if !detail.is_empty() {
                        ui.text(detail).text_sm().text_color(p.text_muted);
                    }
                });
                if let Some(release) = &s.available_update {
                    if kit::button(ui, "open-app-update", "Get Update", Some(icons::EXTERNAL_LINK), Variant::Primary).clicked() {
                        out.push(Intent::Open(release.url.to_string()));
                    }
                } else if s.checking_app_update {
                    ui.spinner().size(14);
                } else if kit::button(ui, "check-app-update", "Check for Updates", Some(icons::REFRESH_CW), Variant::Outline).clicked() {
                    out.push(Intent::CheckUpdate);
                }
            });
        });
        kit::separator(ui);
        setting(ui, "setting-links", "Get Extensions", "Download a .fext package and drop it on the Extensions page.", |ui| {
            if kit::button(ui, "open-rentry", "Open Rentry", Some(icons::EXTERNAL_LINK), Variant::Outline).clicked() {
                out.push(Intent::Open(EXTENSIONS_URL.into()));
            }
        });
    });
}
