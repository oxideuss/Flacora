use super::*;

#[test]
fn restored_queue_startup_is_an_explicit_saved_setting() {
    let mut rt = runtime_at(fixtures::settings, (1080.0, 2000.0));
    assert!(!rt.state.settings.resume_queue_on_start);
    tap(&mut rt, "queue-startup");
    assert!(rt.state.settings.resume_queue_on_start);
    tap(&mut rt, "reset-queue");
    assert!(!rt.state.settings.resume_queue_on_start);
}
use crate::{app::Msg, fixtures, helpers::Helper, jobs::Status};
use std::path::PathBuf;

#[test]
fn automatic_lyrics_and_embedding_are_independent_and_resettable() {
    let mut rt = runtime_at(|s| {
        fixtures::lyrics_settings(s);
        s.settings.lyrics = Default::default();
    }, (1080.0, 820.0));
    tap(&mut rt, "auto-lyrics");
    tap(&mut rt, "option-2");
    assert_eq!(rt.state.settings.lyrics.provider.as_deref(), Some("musixmatch"));
    assert!(!rt.state.settings.lyrics.embed);
    tap(&mut rt, "embed-lyrics");
    assert!(rt.state.settings.lyrics.embed);
    tap(&mut rt, "auto-lyrics");
    tap(&mut rt, "option-0");
    assert!(rt.state.settings.lyrics.provider.is_none());
    assert!(rt.state.settings.lyrics.embed);
    tap(&mut rt, "reset-download-settings");
    tap(&mut rt, "confirm-reset-download-settings");
    assert_eq!(rt.state.settings.lyrics, Default::default());
    assert!(runtime(fixtures::settings).find("auto-lyrics").is_none());
}

#[test]
fn automatic_tagging_is_off_until_enabled() {
    let mut rt = runtime(fixtures::auto_tag_available_settings);
    let check_size = |rt: &Runtime<App>, thumb_size| {
        let elements = rt.elements();
        let track = elements.iter().find(|el| el.path.ends_with("/auto-tag/track")).unwrap();
        let thumb = elements.iter().find(|el| el.path.ends_with("/auto-tag/track/thumb")).unwrap();
        assert_eq!((track.rect[2], track.rect[3], track.radius), (40.0, 24.0, 12.0));
        assert_eq!((thumb.target[2], thumb.target[3]), (thumb_size, thumb_size));
    };
    assert!(!rt.state.settings.auto_tag);
    check_size(&rt, 16.0);
    tap(&mut rt, "auto-tag");
    assert!(rt.state.settings.auto_tag);
    check_size(&rt, 20.0);
    tap(&mut rt, "auto-tag");
    assert!(!rt.state.settings.auto_tag);
}

#[test]
fn the_tagging_switch_appears_only_when_a_compatible_extension_is_available() {
    let mut rt = runtime(fixtures::settings);
    assert!(rt.find("setting-auto-tag").is_none());

    let mut old = fixtures::installed("tidal-web");
    old.manifest.version = "1.0.0".into();
    rt.state.installed.push(old);
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    assert!(rt.find("setting-auto-tag").is_none());

    *rt.state.installed.last_mut().unwrap() = fixtures::installed("tidal-web");
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    let (x, y) = rt.find("setting-auto-tag-help").unwrap();
    rt.pointer_move(x, y);
    rt.frame(0.0);
    rt.frame(rt.help_delay + 0.2);
    assert_eq!(
        rt.help_tooltip().map(|(text, _)| text),
        Some("Update tags and cover art on new FLACs with a matching Web extension."),
    );
    tap(&mut rt, "auto-tag");
    assert!(rt.state.settings.auto_tag);

    rt.state.removing.insert("tidal-web".into());
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    assert!(rt.find("setting-auto-tag").is_none());
    assert!(rt.state.settings.auto_tag);
}

#[test]
fn settings_change_file_naming_and_folder_organization() {
    let mut rt = runtime_at(fixtures::settings, (1280.0, 720.0));
    tap(&mut rt, "filename");
    tap(&mut rt, "option-2");
    tap(&mut rt, "folders");
    tap(&mut rt, "option-2");
    assert_eq!(rt.state.settings.layout, crate::output::Layout {
        filename: crate::output::Filename::TitleArtist, folders: crate::output::Folders::ArtistAlbum, template: String::new(),
    });

    tap(&mut rt, "change-output");
    assert_eq!(rt.file_dialog().unwrap().0, rune::FileDialogKind::Folder);
    let folder = PathBuf::from("C:/Music/Organized");
    rt.resolve_file_dialog(Some(folder.clone())).unwrap();
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.settings.output, folder);
}

#[test]
fn custom_paths_preview_before_applying_and_reject_invalid_fields() {
    let mut rt = runtime(fixtures::settings);
    tap(&mut rt, "filename");
    tap(&mut rt, "option-5");
    assert!(rt.find("setting-template").is_some());
    tap(&mut rt, "template-input");
    rt.state.template_draft = rune::TextEdit::new("{bad}");
    rt.invalidate();
    rt.frame(0.0);
    assert!(rt.find("template-error").is_some());
    rt.state.template_draft = rune::TextEdit::new("{disc:02}/{track:02} {title}");
    rt.invalidate();
    for _ in 0..40 {rt.frame(1.0/60.0);}
    tap(&mut rt, "apply-template");
    assert_eq!(rt.state.settings.layout.template, "{disc:02}/{track:02} {title}");
    assert!(rt.elements().iter().any(|e| e.key.as_deref()==Some("layout-preview")
        && e.text.as_deref().is_some_and(|v|v.ends_with("01 Golden.flac"))));
}

#[test]
fn settings_preview_numbered_tracks_in_track_artist_and_album_folders() {
    let mut rt = runtime_at(fixtures::settings, crate::MIN_WINDOW_SIZE);
    tap(&mut rt, "filename");
    tap(&mut rt, "option-4");
    tap(&mut rt, "folders");
    tap(&mut rt, "option-3");
    assert_eq!(rt.state.settings.layout, crate::output::Layout {
        filename: crate::output::Filename::NumberedArtistTitle,
        folders: crate::output::Folders::TrackArtistAlbum,
        template: String::new(),
    });
    let example = rt.state.settings.output.join("HUNTR_X").join("KPop Demon Hunters").join("01.HUNTR_X - Golden.flac");
    assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some("layout-preview")
        && el.text.as_deref() == example.to_str()));
}

#[test]
fn settings_change_the_theme() {
    let mut rt = runtime(fixtures::settings);
    assert!(rt.elements().iter().any(|el| el.text.as_deref() == Some("Default Extension")));
    assert!(rt.elements().iter().any(|el| el.text.as_deref() == Some("Link Resolver")));
    let ([outer_x, outer_y, outer_w, outer_h], _) = rt.presented("theme-track").unwrap();
    let ([inner_x, inner_y, inner_w, inner_h], _) = rt.presented("theme").unwrap();
    assert_eq!((inner_x - outer_x, inner_y - outer_y, outer_w - inner_w, outer_h - inner_h), (4.0, 4.0, 8.0, 8.0));
    let (x, y) = rt.find("theme/segment1").unwrap();
    rt.pointer_move(x, y);
    for _ in 0..12 {
        rt.frame(1.0 / 60.0);
    }
    let elements = rt.elements();
    let indicator = elements.iter().find(|el| el.path.ends_with("/theme/indicator")).unwrap();
    let selected = elements.iter().find(|el| el.path.ends_with("/theme/segment0")).unwrap();
    let hovered = elements.iter().find(|el| el.path.ends_with("/theme/segment1")).unwrap();
    assert_eq!(selected.rect, indicator.rect);
    assert!(hovered.hover > 0.5);
    assert!((hovered.rect[0] - indicator.rect[0] - indicator.rect[2] - 4.0).abs() < 1.0);
    tap(&mut rt, "theme/segment2");
    assert_eq!(rt.state.settings.theme, crate::store::Theme::Dark);
}

#[test]
fn theme_presets_apply_immediately_to_settings_and_download_rows() {
    let mut rt = runtime_at(fixtures::queue, crate::MIN_WINDOW_SIZE);
    tap(&mut rt, "nav-settings");

    let fill = |rt: &Runtime<App>, key: &str| {
        rt.elements().into_iter().find(|el| el.key.as_deref() == Some(key)).unwrap().fill
    };
    let settle = |rt: &mut Runtime<App>| {
        for _ in 0..40 {
            rt.frame(1.0 / 60.0);
        }
    };
    for preset in ThemePreset::ALL {
        tap(&mut rt, &format!("theme-preset-{}", preset.key()));
        settle(&mut rt);
        assert_eq!(rt.state.settings.theme_preset, preset);
        assert_eq!(rt.state.settings.theme, store::Theme::System);
        assert_eq!(fill(&rt, "window").hex(), theme::kit(preset, true).c.page.hex());
    }

    tap(&mut rt, "theme-preset-matcha");
    tap(&mut rt, "theme/segment1");
    settle(&mut rt);
    assert_eq!(rt.state.settings.theme_preset, ThemePreset::Matcha);
    assert_eq!(fill(&rt, "window").hex(), "#f0f0e0ff");
    tap(&mut rt, "nav-downloads");
    assert_eq!(fill(&rt, "job-1"), theme::kit(ThemePreset::Matcha, false).c.surface_raised_base);
}

#[test]
fn settings_explains_how_to_get_ffmpeg_when_it_is_missing() {
    let mut rt = runtime(fixtures::settings_without_ffmpeg);
    tap(&mut rt, "nav-downloads");
    tap(&mut rt, "nav-settings");
    assert!(rt.find("setting-ffmpeg").is_some());
    let expected = if store::CAN_DOWNLOAD_FFMPEG { "On Demand" } else { "Missing" };
    assert!(rt.elements().iter().any(|element| element.text.as_deref() == Some(expected)));
}

#[test]
fn helpers_show_status_beside_the_name_and_version_below() {
    let mut rt = runtime_at(fixtures::home, (1080.0, 1240.0));
    tap(&mut rt, "nav-settings");
    let elements = rt.elements();
    for (path, label, version, status) in [
        ("/setting-ffmpeg/", "FFmpeg", "9.0", "Ready"),
        ("/setting-browser/", "CloakBrowser", "145.0.7632.159.7", "Installed"),
    ] {
        let row_text = |value| elements.iter().find(|el| el.path.contains(path) && el.text.as_deref() == Some(value)).unwrap().target;
        let [name_x, name_y, name_width, name_height] = row_text(label);
        let [status_x, status_y, status_width, status_height] = row_text(status);
        let [_, version_y, _, _] = row_text(version);
        let [browse_x, _, _, _] = row_text("Browse…");
        assert!(status_x > name_x + name_width && browse_x > status_x + status_width);
        assert!((status_y + status_height * 0.5 - name_y - name_height * 0.5).abs() < 1.0);
        assert!(version_y >= name_y + name_height);
    }
}

#[test]
fn settings_shows_browser_status_without_a_remove_action() {
    for (scene, status) in [
        (fixtures::settings as fn(&mut App), "Installed"),
        (fixtures::settings_without_browser, "On Demand"),
    ] {
        let mut rt = runtime(scene);
        tap(&mut rt, "nav-downloads");
        tap(&mut rt, "nav-settings");
        assert!(rt.elements().iter().any(|el| {
            el.path.contains("/setting-browser/") && el.text.as_deref() == Some(status)
        }));
        assert!(rt.find("remove-browser").is_none());
    }
}

#[test]
fn newer_helper_builds_offer_an_update_that_shows_progress() {
    let mut rt = runtime_at(fixtures::settings_helper_updates, (1080.0, 1360.0));
    tap(&mut rt, "nav-downloads");
    tap(&mut rt, "nav-settings");
    let has_text = |rt: &Runtime<App>, path: &str, value: &str| {
        rt.elements().iter().any(|el| el.path.contains(path) && el.text.as_deref() == Some(value))
    };
    assert!(has_text(&rt, "/setting-ffmpeg/", "Update Available"));
    assert!(has_text(&rt, "/setting-ffmpeg/", "9.0 → 9.1"));
    assert!(has_text(&rt, "/setting-browser/", "145.0.7632.159.7 → 159.0.8154.58.1"));
    tap(&mut rt, "update-browser");
    assert_eq!(rt.state.helper_installs.get(&Helper::Browser), Some(&0.0));
    rt.frame(0.0);
    assert!(rt.find("update-browser").is_none());
    assert!(rt.find("helper-progress-browser").is_some());
    assert!(has_text(&rt, "/setting-browser/", "Updating 0%"));
    assert!(rt.find("update-ffmpeg").is_some());

    rt.state.apply(Msg::HelperInstalled(Helper::Browser, Ok("159.0.8154.58.1".into())));
    assert!(rt.state.helper_installs.is_empty());
    assert!(rt.state.info.is_some());
}

#[test]
fn helpers_offer_installs_but_leave_chosen_and_current_builds_alone() {
    let latest = fixtures::settings_helper_updates_latest();
    let mut rt = runtime_at(fixtures::settings_without_browser, (1080.0, 1360.0));
    rt.state.helper_latest = Some(latest.clone());
    tap(&mut rt, "nav-downloads");
    tap(&mut rt, "nav-settings");
    assert!(rt.find("install-browser").is_some());
    assert!(rt.elements().iter().any(|el| el.path.contains("/setting-browser/") && el.text.as_deref() == Some("Not Installed")));

    let mut rt = runtime_at(fixtures::settings_helper_overrides, (1080.0, 1360.0));
    rt.state.helper_latest = Some(latest.clone());
    tap(&mut rt, "nav-downloads");
    tap(&mut rt, "nav-settings");
    assert!(rt.find("update-browser").is_none() && rt.find("update-ffmpeg").is_none());

    let mut rt = runtime_at(fixtures::settings, (1080.0, 1360.0));
    let mut current = latest;
    current.ffmpeg.as_mut().unwrap().version = "9.0".into();
    current.browser.as_mut().unwrap().version = "145.0.7632.159.7".into();
    rt.state.helper_latest = Some(current);
    tap(&mut rt, "nav-downloads");
    tap(&mut rt, "nav-settings");
    assert!(rt.find("update-browser").is_none() && rt.find("update-ffmpeg").is_none());
    // FFmpeg found on PATH is not Flacora's to update.
    rt.state.tools.as_mut().unwrap().ffmpeg_managed = None;
    rt.state.helper_latest = Some(fixtures::settings_helper_updates_latest());
    assert!(rt.state.helper_action(Helper::Ffmpeg).is_none());
}

#[test]
fn helpers_can_be_browsed_persisted_and_reset() {
    let mut rt = runtime_at(fixtures::settings, (1080.0, 1360.0));
    let root = tempfile::tempdir().unwrap();
    rt.state.paths.root = root.path().to_path_buf();
    let ffmpeg = root.path().join("FFmpeg");
    let bin = ffmpeg.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let executable = |dir: &std::path::Path, name: &str| {
        #[cfg(windows)]
        let name = format!("{name}.exe");
        let path = dir.join(name);
        std::fs::write(&path, []).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    };
    executable(&bin, "ffmpeg");
    executable(&bin, "ffprobe");
    let browser = executable(root.path(), "chrome");

    tap(&mut rt, "browse-ffmpeg");
    assert_eq!(rt.file_dialog().unwrap().0, rune::FileDialogKind::Folder);
    rt.resolve_file_dialog(Some(ffmpeg)).unwrap();
    rt.frame(0.0);
    assert_eq!(rt.state.settings.helpers.ffmpeg_dir.as_ref(), Some(&bin));

    tap(&mut rt, "browse-cloakbrowser");
    assert_eq!(rt.file_dialog().unwrap().0, rune::FileDialogKind::Open);
    rt.resolve_file_dialog(Some(browser.clone())).unwrap();
    rt.frame(0.0);
    assert_eq!(rt.state.settings.helpers.browser_executable.as_ref(), Some(&browser));

    tap(&mut rt, "browse-ffmpeg");
    rt.resolve_file_dialog(Some(root.path().to_path_buf())).unwrap();
    rt.frame(0.0);
    assert_eq!(rt.state.settings.helpers.ffmpeg_dir.as_ref(), Some(&bin));
    assert!(rt.state.notice.is_some());

    store::save_settings(&rt.state.paths, &rt.state.settings).unwrap();
    assert_eq!(store::load_settings(&rt.state.paths).helpers, rt.state.settings.helpers);
    tap(&mut rt, "reset-helpers");
    assert_eq!(rt.state.settings.helpers, store::HelperPaths::default());
    assert!(rt.find("reset-helpers").is_none());
}

#[test]
fn settings_has_a_bottom_gutter_at_the_end_of_the_list() {
    let mut rt = runtime(fixtures::settings);
    rt.wheel(760.0, 520.0, -2000.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.scroll_at_bottom("settings-list"), Some(true));
    assert!(rt.find("setting-data").is_none());
    assert!(rt.find("open-data").is_none());
    assert!(rt.find("setting-cover-cache").is_some());
    assert!(rt.find("setting-history").is_some());
    let ([_, y, _, h], _) = rt.presented("group-storage").unwrap();
    assert!((720.0 - (y + h) - 24.0).abs() < 1.0, "bottom edge was {}", y + h);
}

#[test]
fn settings_option_help_appears_in_tooltips() {
    let mut rt = runtime(fixtures::numbered_output_settings);
    for (key, help) in [
        ("setting-filename-help", "Uses the file's track number when available."),
        ("setting-folders-help", "Group new downloads inside the selected folder."),
        ("setting-theme-help", "Follow the system, or always use light or dark."),
    ] {
        assert!(rt.elements().iter().all(|el| el.text.as_deref() != Some(help)));
        let (x, y) = rt.find(key).unwrap();
        rt.pointer_move(x, y);
        rt.frame(0.0);
        rt.frame(rt.help_delay + 0.2);
        assert_eq!(rt.help_tooltip().map(|(text, _)| text), Some(help));
    }
    tap(&mut rt, "filename");
    assert!(rt.find("filename-list").is_some());
}

#[test]
fn default_dropdown_fits_beside_its_label_at_minimum_width() {
    let rt = runtime_at(fixtures::settings, crate::MIN_WINDOW_SIZE);
    let ([row_x, _, row_w, _], _) = rt.presented("setting-default-qobuz").unwrap();
    let ([label_x, label_y, label_w, label_h], _) = rt.presented("default-qobuz-help").unwrap();
    let ([x, y, width, height], _) = rt.presented("default-qobuz").unwrap();
    assert!(x >= label_x + label_w);
    assert!((y + height / 2.0 - (label_y + label_h / 2.0)).abs() < 0.1);
    assert!((x + width - (row_x + row_w - FLACORA.spacing.small)).abs() < 0.1);
    assert_eq!(width, 148.0);
}

#[test]
fn default_extension_controls_align_right_stay_compact_and_reveal_help_on_hover() {
    let mut rt = runtime_at(fixtures::settings, (1080.0, 1040.0));
    let ([x, _, width, height], _) = rt.presented("default-qobuz").unwrap();
    let right = x + width;
    let elements = rt.elements();
    for key in ["default-qobuz", "default-tidal", "default-deezer", "default-amazon", "default-resolver"] {
        let ([x, _, w, h], _) = rt.presented(key).unwrap();
        assert!((x + w - right).abs() < 0.1, "{key}");
        assert_eq!((w, h), (width, height), "{key}");
        assert!(rt.find(&format!("{key}-list")).is_none(), "{key}");
    }

    let help = "Finds Spotify, Apple Music and YouTube tracks on a service you can download from.";
    assert!(elements.iter().all(|el| el.text.as_deref() != Some(help)));
    let (x, y) = rt.find("default-resolver-help").unwrap();
    rt.pointer_move(x, y);
    rt.frame(0.0);
    rt.frame(rt.help_delay + 0.2);
    assert_eq!(rt.help_tooltip().map(|(text, _)| text), Some(help));

    tap(&mut rt, "default-resolver");
    tap(&mut rt, "option-1");
    assert_eq!(rt.state.settings.preferred.get(crate::app::RESOLVER_KEY).map(String::as_str), Some("odesli"));
    assert!(rt.find("default-resolver-list").is_none());
    assert!(rt.find("reset-default-extensions").is_some());
    tap(&mut rt, "default-resolver");
    tap(&mut rt, "option-0");
    assert!(!rt.state.settings.preferred.contains_key(crate::app::RESOLVER_KEY));
    assert!(rt.find("reset-default-extensions").is_none());
}

#[test]
fn default_dropdown_dismisses_without_changing_the_preference() {
    let mut rt = runtime_at(fixtures::settings_default_dropdown, (1080.0, 820.0));
    assert!(rt.find("default-tidal-list").is_some());
    rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::default() });
    rt.frame(1.0 / 60.0);
    assert!(rt.find("default-tidal-list").is_none());

    tap(&mut rt, "default-tidal");
    tap(&mut rt, "default-tidal-help");
    assert!(rt.find("default-tidal-list").is_none());
    assert_eq!(rt.state.settings.preferred.get("tidal").map(String::as_str), Some("nereus"));
}

#[test]
fn default_dropdowns_update_when_live_services_change() {
    let mut rt = runtime_at(fixtures::settings_live_defaults, (1080.0, 1040.0));
    let shows = |rt: &Runtime<App>, key: &str, label: &str| {
        rt.elements().iter().any(|el| el.path.contains(&format!("/{key}/")) && el.text.as_deref() == Some(label))
    };
    assert!(shows(&rt, "default-tidal-list", "Athena"));
    tap(&mut rt, "option-3");
    assert_eq!(rt.state.settings.preferred.get("tidal").map(String::as_str), Some("athena"));

    for key in ["default-qobuz", "default-deezer", "default-amazon"] {
        tap(&mut rt, key);
        assert!(rt.find(&format!("{key}-list")).is_some());
        assert!(!shows(&rt, &format!("{key}-list"), "Athena"));
        tap(&mut rt, "option-0");
    }

    tap(&mut rt, "default-tidal");
    for (check, services) in [(1, Vec::new()), (2, vec!["Tidal".into()])] {
        rt.state.checking.insert("athena".into(), check);
        rt.state.apply(crate::app::Msg::ExtensionStatus {
            id: "athena".into(),
            check,
            status: store::ExtensionStatus::Services(services),
        });
        rt.invalidate();
        rt.frame(1.0 / 60.0);
        assert_eq!(shows(&rt, "default-tidal-list", "Athena"), check == 2);
        let selected = if check == 1 { "Automatic" } else { "Athena" };
        assert!(shows(&rt, "default-tidal", selected));
        assert_eq!(rt.state.settings.preferred.get("tidal").map(String::as_str), Some("athena"));
    }
}

#[test]
fn resets_restore_only_their_settings_group_and_hide_at_default() {
    let mut rt = runtime_at(fixtures::settings_customized, (1080.0, 1360.0));
    let defaults = store::Settings::default();
    rt.state.settings.options.insert("nereus/quality".into(), "high".into());
    let mut expected = rt.state.settings.clone();

    tap(&mut rt, "reset-download-settings");
    assert!(rt.find("reset-download-settings-dialog").is_some());
    assert_eq!(rt.state.settings, expected);
    tap(&mut rt, "cancel-reset-download-settings");
    assert!(rt.find("reset-download-settings-dialog").is_none());
    assert_eq!(rt.state.settings, expected);

    tap(&mut rt, "reset-download-settings");
    tap(&mut rt, "confirm-reset-download-settings");
    expected.output = defaults.output;
    expected.layout = defaults.layout;
    expected.auto_tag = defaults.auto_tag;
    assert_eq!(rt.state.settings, expected);
    assert!(rt.find("reset-download-settings-dialog").is_none());
    assert!(rt.find("reset-download-settings").is_none());

    tap(&mut rt, "reset-appearance");
    expected.theme_preset = defaults.theme_preset;
    expected.theme = defaults.theme;
    assert_eq!(rt.state.settings, expected);
    assert!(rt.find("reset-appearance").is_none());

    tap(&mut rt, "reset-default-extensions");
    expected.preferred.clear();
    assert_eq!(rt.state.settings, expected);
    assert!(rt.find("reset-default-extensions").is_none());

    tap(&mut rt, "reset-queue");
    expected.max_concurrent_jobs = defaults.max_concurrent_jobs;
    assert_eq!(rt.state.settings, expected);
    assert!(rt.find("reset-queue").is_none());
}

#[test]
fn light_theme_log_box_has_distinct_surface_and_bulk_queue_controls_work() {
    let mut rt = runtime(fixtures::light);
    let log_id = rt.state.jobs.iter().find(|j| !j.log.is_empty()).unwrap().id;
    rt.state.toggle_log(log_id);
    rt.invalidate();
    rt.frame(0.0);
    let elements = rt.elements();
    let card = elements.iter().find(|el| el.key.as_deref() == Some(&format!("job-{log_id}"))).unwrap();
    let log_box = elements.iter().find(|el| el.key.as_deref() == Some(&format!("log-view-{log_id}"))).unwrap();
    assert_ne!(card.fill, log_box.fill, "light-mode log box must contrast with its card");

    // The dialog defaults to keeping the queue running.
    assert!(rt.find("cancel-all").is_some());
    assert!(rt.find("retry-failed").is_some());
    tap(&mut rt, "cancel-all");
    assert_eq!(rt.state.confirm_action, Some(crate::app::ConfirmAction::CancelAll));
    assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some("keep-downloading") && el.focused));
    assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some("cancel-all-counts")
        && el.text.as_deref() == Some("3 jobs will be canceled (1 active, 2 queued).")));
    rt.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.confirm_action.is_none());
    assert_eq!(rt.state.jobs.iter().filter(|j| j.status == Status::Queued).count(), 2);
    tap(&mut rt, "cancel-all");
    tap(&mut rt, "confirm-cancel-all");
    assert!(rt.state.confirm_action.is_none());
    assert!(rt.state.jobs.iter().all(|j| j.status != Status::Queued && j.status != Status::Choosing));
    tap(&mut rt, "retry-failed");
    assert!(rt.state.jobs.iter().any(|j| j.status == Status::Queued));
}

#[test]
fn undo_toast_restores_cleared_history_and_finished_jobs_and_remove_requires_confirm() {
    let mut rt = runtime(fixtures::library);
    let original_len = rt.state.history.len();
    tap(&mut rt, "clear-history");
    assert!(rt.state.history.is_empty());
    assert!(rt.state.undo.is_some());
    assert!(rt.find("info").is_some());
    rt.state.undo_last();
    rt.invalidate();
    rt.frame(0.0);
    assert_eq!(rt.state.history.len(), original_len);

    let mut q = runtime(fixtures::queue);
    let original_jobs = q.state.jobs.len();
    tap(&mut q, "queue-more");
    tap(&mut q, "queue-actions-item2");
    assert!(q.state.jobs.len() < original_jobs);
    assert!(q.state.undo.is_some());
    q.state.undo_last();
    assert_eq!(q.state.jobs.len(), original_jobs);

    let mut exts = runtime(fixtures::extensions_page);
    exts.state.link = Some(crate::app::Link::new(std::sync::Arc::new(|| {})));
    exts.invalidate();
    exts.frame(0.0);
    tap(&mut exts, "remove-hermes");
    assert_eq!(exts.state.confirm_action, Some(crate::app::ConfirmAction::RemoveExtension("hermes".into())));
    assert!(!exts.state.removing.contains("hermes"), "first click arms removal without deleting");
    tap(&mut exts, "remove-hermes");
    assert!(exts.state.removing.contains("hermes"));
}

#[test]
fn settings_defaults_stay_visible_during_transient_outage_and_show_layout_preview() {
    let mut rt = runtime_at(fixtures::settings, (1080.0, 820.0));
    rt.state.extension_status.insert("apollo".into(), store::ExtensionStatus::Services(Vec::new()));
    rt.state.extension_status.insert("athena".into(), store::ExtensionStatus::Services(Vec::new()));
    rt.state.extension_status.insert("zeus".into(), store::ExtensionStatus::Services(Vec::new()));
    rt.invalidate();
    rt.frame(0.0);
    assert!(rt.find("setting-default-tidal").is_some(), "offline status must not hide default pickers");
    assert!(rt.find("layout-preview").is_some());
    assert!(rt.find("refresh-tools").is_some());

    tap(&mut rt, "default-tidal");
    assert!(rt.find("option-2").is_none());
    tap(&mut rt, "option-1");
    assert_eq!(rt.state.settings.preferred.get("tidal").map(String::as_str), Some("nereus"));
}

#[test]
fn dark_theme_cards_lift_above_the_page_and_nested_panels_recess() {
    let rt = runtime(fixtures::choose);
    let elements = rt.elements();
    let window = elements.iter().find(|el| el.key.as_deref() == Some("window")).unwrap();
    let card = elements.iter().find(|el| el.key.as_deref() == Some("job-1")).unwrap();
    let panel = elements.iter().find(|el| el.key.as_deref() == Some("choices-panel-1")).unwrap();
    assert_ne!(window.fill, card.fill, "dark-mode cards must be distinct from the page");
    assert_ne!(card.fill, panel.fill, "nested choice panel must be distinct from its parent card");
    assert_eq!(panel.fill, window.fill, "nested choice panel recesses to page depth");
}

#[test]
fn global_keyboard_shortcuts_switch_pages_and_escape_dismisses_panels() {
    use rune::{Key, KeyEvent, Mods};
    let mut rt = runtime(fixtures::home);
    rt.on_key = Some(crate::on_key);
    let send = |rt: &mut Runtime<App>, key: Key| {
        let cmd = matches!(key, Key::Command(_));
        rt.key(KeyEvent { key, mods: Mods { cmd, ..Mods::default() } });
        rt.frame(1.0 / 60.0);
    };
    send(&mut rt, Key::Command('2'));
    assert_eq!(rt.state.page, Page::Catalog);
    send(&mut rt, Key::Command('3'));
    assert_eq!(rt.state.page, Page::Library);
    send(&mut rt, Key::Command('4'));
    assert_eq!(rt.state.page, Page::Extensions);
    send(&mut rt, Key::Command('5'));
    assert_eq!(rt.state.page, Page::Settings);
    send(&mut rt, Key::Command('l'));
    assert_eq!(rt.state.page, Page::Downloads);

    // Move off the focused text input, then verify Escape dismisses armed confirmations and panels.
    send(&mut rt, Key::Command('4'));
    rt.state.confirm_action = Some(crate::app::ConfirmAction::CancelAll);
    send(&mut rt, Key::Escape);
    assert!(rt.state.confirm_action.is_none());

    rt.state.extension_settings = Some("nereus".into());
    send(&mut rt, Key::Escape);
    assert!(rt.state.extension_settings.is_none());

    let mut queue = runtime(fixtures::queue);
    queue.on_key = Some(crate::on_key);
    tap(&mut queue, "queue-more");
    assert!(queue.state.queue_menu_open);
    send(&mut queue, Key::Escape);
    assert!(!queue.state.queue_menu_open);
    assert!(queue.elements().iter().any(|el| el.key.as_deref() == Some("queue-more") && el.focused));
}

#[test]
fn library_filters_by_service_sorts_tracks_and_displays_sidecars() {
    let mut rt = runtime(|s| {
        fixtures::library(s);
        s.history[0].title = "Zebra".into();
        s.history[1].title = "Alpha".into();
        s.history[0].artist = "Beta".into();
        s.history[1].artist = "Aaron".into();
        s.history[0].files = vec!["C:/Music/Zebra.flac".into()];
        s.history[1].files = vec!["C:/Music/Alpha.flac".into()];
        let first_file = s.history[0].main_file().unwrap().to_owned();
        let second_file = s.history[1].main_file().unwrap().to_owned();
        s.library_files.insert(first_file, crate::library::SidecarInfo {
            exists: true,
            sidecars: vec![("LRC".into(), "C:/Music/Zebra.lrc".into()), ("Meta".into(), "C:/Music/Zebra.json".into())],
        });
        s.library_files.insert(second_file, crate::library::SidecarInfo {
            exists: false,
            sidecars: Vec::new(),
        });
    });
    assert!(rt.find("sidecar-0-lrc").is_some());
    assert!(rt.find("sidecar-0-meta").is_some());
    assert!(rt.find("missing-entry-1").is_some());

    // Service filter narrows the visible entries.
    tap(&mut rt, "library-filter-tidal");
    assert_eq!(rt.state.filtered_history().len(), 1);
    tap(&mut rt, "library-filter-all");
    assert_eq!(rt.state.filtered_history().len(), 4);

    // Sort by Title puts "Alpha" first.
    tap(&mut rt, "library-sort/segment1");
    assert_eq!(rt.state.library_sort, crate::app::LibrarySort::Title);
    assert_eq!(rt.state.filtered_history()[0].1.title, "Alpha");

    // Sort by Artist puts "Aaron" first.
    tap(&mut rt, "library-sort/segment2");
    assert_eq!(rt.state.library_sort, crate::app::LibrarySort::Artist);
    assert_eq!(rt.state.filtered_history()[0].1.artist, "Aaron");
}

#[test]
fn queue_pause_copy_failed_batch_summary_and_duplicate_hint() {
    let mut rt = runtime(fixtures::queue);
    // Pause / Resume queue toggles state and shows indicator badge.
    assert!(rt.find("toggle-pause").is_some());
    tap(&mut rt, "toggle-pause");
    assert!(rt.state.queue_paused);
    assert!(rt.find("queue-paused-badge").is_some());
    tap(&mut rt, "toggle-pause");
    assert!(!rt.state.queue_paused);
    assert!(rt.find("queue-paused-badge").is_none());

    // Copy Failed Links copies failed job URLs and shows a success toast.
    tap(&mut rt, "queue-more");
    assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some("queue-actions-item0")
        && el.label.as_deref() == Some("Copy Failed Links")));
    tap(&mut rt, "queue-actions-item0");
    assert!(rt.state.info.as_ref().is_some_and(|n| n.message.contains("Copied 1 failed link")));

    // Multi-link batch summary + non-blocking duplicate hint.
    rt.state.history[0].url = "https://tidal.com/track/441821360".into();
    rt.state.url = rune::TextEdit::new("https://tidal.com/track/441821360 https://www.deezer.com/track/3412534581");
    rt.invalidate();
    rt.frame(0.0);
    assert!(rt.find("batch-summary").is_some());
    assert!(rt.find("duplicate-hint").is_some());

    // Queue status filter chips narrow visible jobs, and copy-log works.
    assert!(rt.find("queue-filter-failed").is_some());
    tap(&mut rt, "queue-filter-failed");
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.queue_filter, crate::app::QueueFilter::Failed);
    assert!(rt.find("job-5").is_some());
    assert!(rt.find("job-1").is_none());
    assert!(rt.find("copy-log-5").is_some());
    tap(&mut rt, "copy-log-5");
    assert!(rt.state.info.as_ref().is_some_and(|n| n.message.contains("Copied job log")));
    tap(&mut rt, "queue-filter-all");
    assert!(rt.find("job-1").is_some());
}

#[test]
fn settings_concurrency_and_cover_cache_controls_update_state() {
    let mut rt = runtime_at(fixtures::settings, (1280.0, 960.0));
    assert_eq!(rt.state.settings.max_concurrent_jobs, 1);
    rt.wheel(760.0, 520.0, -2000.0);
    rt.frame(1.0 / 60.0);
    tap(&mut rt, "concurrent-jobs/segment2");
    assert_eq!(rt.state.settings.max_concurrent_jobs, 3);

    assert!(rt.find("clear-cover-cache").is_some());
    tap(&mut rt, "clear-cover-cache");
    assert!(rt.state.info.as_ref().is_some_and(|n| n.message.contains("cover artwork")));
}

#[test]
fn fixture_manifests_have_unique_extension_ids() {
    let ids: std::collections::BTreeSet<_> = fixtures::MANIFESTS
        .iter()
        .map(|json| crate::extensions::parse_manifest(&json.to_string()).unwrap().id)
        .collect();
    assert_eq!(ids.len(), fixtures::MANIFESTS.len());
}

#[test]
fn opacity_roles_follow_the_palette_without_moving_the_drop_target() {
    for preset in ThemePreset::ALL {
        for dark in [false, true] {
            let mut state = App::default();
            fixtures::extensions_empty(&mut state);
            state.settings.theme_preset = preset;
            state.settings.theme = if dark { crate::store::Theme::Dark } else { crate::store::Theme::Light };
            let k = theme::kit(preset, dark);
            let mut rt = Runtime::new(state, view, (1080.0, 820.0), rune::Env { system_dark: dark, scale: 1.0 });
            rt.frame(0.0);
            let bounds = rt.presented("drop-zone").unwrap().0;
            let fill = |rt: &Runtime<App>| rt.elements().into_iter()
                .find(|el| el.key.as_deref() == Some("drop-zone")).unwrap().fill;
            assert_eq!(fill(&rt), k.c.bg_base);

            rt.state.drop_over = true;
            rt.invalidate();
            rt.frame(1.0);
            assert_eq!(fill(&rt), k.c.layer_04.alpha(0.35), "{preset:?}, dark={dark}");
            assert_eq!(rt.presented("drop-zone").unwrap().0, bounds);
            assert!(rt.find("drop-overlay").is_none(), "empty target stays unobscured");

            rt.state.drop_over = false;
            rt.invalidate();
            rt.frame(1.0);
            assert_eq!(fill(&rt), k.c.bg_base);
            assert_eq!(rt.presented("drop-zone").unwrap().0, bounds);
        }
    }
}

#[test]
fn custom_pickers_and_selectable_cards_expose_astryx_accessibility_and_target_sizes() {
    fn find_a11y<'a>(node: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
        if node.get("key").and_then(|v| v.as_str()) == Some(key) {
            return Some(node);
        }
        node.get("children")?.as_array()?.iter().find_map(|child| find_a11y(child, key))
    }

    let mut settings = runtime_at(fixtures::settings, (1080.0, 820.0));
    let tree = settings.accessibility_json();
    assert_eq!(find_a11y(&tree, "theme").and_then(|n| n.get("name")).and_then(|v| v.as_str()), Some("Color Mode"));
    assert_eq!(find_a11y(&tree, "theme-presets").and_then(|n| n.get("name")).and_then(|v| v.as_str()), Some("Theme"));
    assert_eq!(find_a11y(&tree, "default-tidal").and_then(|n| n.get("name")).and_then(|v| v.as_str()), Some("Tidal"));

    tap(&mut settings, "theme-preset-stone");
    let tree = settings.accessibility_json();
    let stone = find_a11y(&tree, "theme-preset-stone").unwrap();
    assert_eq!(stone.get("name").and_then(|v| v.as_str()), Some("Stone"));
    assert!(stone.get("states").and_then(|v| v.as_array()).is_some_and(|s| s.iter().any(|v| v.as_str() == Some("checked"))));

    tap(&mut settings, "default-tidal");
    tap(&mut settings, "option-2");
    let tree = settings.accessibility_json();
    let tidal = find_a11y(&tree, "default-tidal").expect("Tidal dropdown");
    assert_eq!(tidal.get("value").and_then(|v| v.as_str()), Some("Nereus"));

    tap(&mut settings, "default-tidal");
    let tree = settings.accessibility_json();
    let list = find_a11y(&tree, "default-tidal-list").expect("Tidal dropdown list");
    let picked = find_a11y(list, "option-2").expect("selected option");
    assert_eq!(picked.get("name").and_then(|v| v.as_str()), Some("Nereus"));
    assert!(picked.get("states").and_then(|v| v.as_array()).is_some_and(|s| s.iter().any(|v| v.as_str() == Some("selected"))));

    // Selectable track card in Catalog Feed exposes checked state and 28px scroll buttons.
    let mut feed = runtime(fixtures::catalog_feed);
    let ([_, _, prev_w, prev_h], _) = feed.presented("catalog-shelf-0-prev").unwrap();
    assert_eq!((prev_w, prev_h), (28.0, 28.0));
    tap(&mut feed, "catalog-feed-item-0-0");
    let feed_tree = feed.accessibility_json();
    let card = find_a11y(&feed_tree, "catalog-feed-item-0-0").expect("selected feed card");
    assert!(card.get("states").and_then(|v| v.as_array()).is_some_and(|s| s.iter().any(|v| v.as_str() == Some("checked"))));

    // Small filter buttons use Astryx sm height (28px).
    let library = runtime(fixtures::library);
    let ([_, _, _, filter_h], _) = library.presented("library-filter-all").unwrap();
    assert_eq!(filter_h, 28.0);
}

#[test]
fn astryx_metrics_preserve_control_geometry_across_presets_and_modes() {
    for preset in ThemePreset::ALL {
        for dark in [false, true] {
            let scene = |setup: fn(&mut App)| {
                let mut state = App::default();
                setup(&mut state);
                state.settings.theme_preset = preset;
                state.settings.theme = if dark { crate::store::Theme::Dark } else { crate::store::Theme::Light };
                let mut rt = Runtime::new(state, view, (1280.0, 820.0), rune::Env { system_dark: dark, scale: 1.0 });
                rt.frame(0.0);
                rt
            };
            let height = |rt: &Runtime<App>, key: &str, expected: f32| {
                let ([_, _, _, actual], _) = rt.presented(key).unwrap_or_else(|| panic!("{preset:?}, dark={dark}: {key}"));
                assert_eq!(actual, expected, "{preset:?}, dark={dark}: {key}");
            };

            let queue = scene(fixtures::queue);
            height(&queue, "url", 36.0);
            height(&queue, "download", 36.0);
            height(&queue, "cancel-all", 32.0);
            height(&queue, "toggle-pause", 28.0);
            height(&queue, "nav-downloads", 36.0);
            let ([_, _, logo_width, logo_height], _) = queue.presented("logo").unwrap();
            assert_eq!((logo_width, logo_height), (32.0, 32.0));
            let ([content_x, _, _, _], _) = queue.presented("content").unwrap();
            assert_eq!(content_x, 233.0, "232 px sidebar plus its divider");
            let elements = queue.elements();
            let track = elements.iter().find(|el| el.path.ends_with("/progress-1/track")).unwrap();
            assert_eq!((track.target[3], track.radius), (8.0, 4.0));

            let library = scene(fixtures::library);
            height(&library, "search", 32.0);
            height(&library, "clear-history", 32.0);
            height(&library, "library-filter-all", 28.0);
            height(&library, "play-entry-0", 28.0);
            height(&library, "library-sort", 28.0);

            let catalog = scene(fixtures::catalog_results);
            height(&catalog, "catalog-input", 36.0);
            height(&catalog, "catalog-submit", 36.0);
            let ([_, _, art_width, art_height], _) = catalog.presented("catalog-artwork-0").unwrap();
            assert_eq!((art_width, art_height), (44.0, 44.0));

            let settings = scene(fixtures::settings);
            height(&settings, "theme-preset-neutral", 30.0);
            height(&settings, "default-tidal", 32.0);
            height(&settings, "project-spotbye", 30.0);

            let mut tagging = scene(fixtures::auto_tag_available_settings);
            let switch_shape = |rt: &Runtime<App>| {
                let elements = rt.elements();
                let track = elements.iter().find(|el| el.path.ends_with("/auto-tag/track")).unwrap();
                let thumb = elements.iter().find(|el| el.path.ends_with("/auto-tag/track/thumb")).unwrap();
                assert_eq!((track.target[2], track.target[3], track.radius), (40.0, 24.0, 12.0));
                (thumb.target[2], thumb.target[3], thumb.target[0] - track.target[0], thumb.target[1] - track.target[1])
            };
            assert_eq!(switch_shape(&tagging), (16.0, 16.0, 4.0, 4.0));
            tap(&mut tagging, "auto-tag");
            assert!(tagging.state.settings.auto_tag);
            assert_eq!(switch_shape(&tagging), (20.0, 20.0, 18.0, 2.0));

            let dialog = scene(fixtures::queue_cancel_confirmation);
            let elements = dialog.elements();
            let panel = elements.iter().find(|el| el.key.as_deref() == Some("cancel-all-dialog")).unwrap();
            let title = elements.iter().find(|el| el.text.as_deref() == Some("Cancel all jobs?")).unwrap();
            assert_eq!(panel.target[2], 416.0);
            assert_eq!(title.target[0] - panel.target[0], 16.0);

            let mut choose = scene(fixtures::choose);
            height(&choose, "choose-1-0", 28.0);
            tap(&mut choose, "choose-1-0");
            assert_ne!(choose.state.jobs[0].status, crate::jobs::Status::Choosing);
        }
    }
}

#[test]
fn automation_settings_and_close_dialog_keep_the_users_decisions() {
    let mut rt=runtime_at(fixtures::settings_automation,(1080.0,3000.0));
    tap(&mut rt,"destination-fallback-deezer");
    assert_eq!(rt.state.settings.destination_services,["qobuz","tidal"]);
    tap(&mut rt,"destination-fallback-amazon");
    assert_eq!(rt.state.settings.destination_services,["qobuz","tidal","amazon"]);
    tap(&mut rt,"downloader-failover");assert!(!rt.state.settings.downloader_failover);
    tap(&mut rt,"force-destination");assert!(!rt.state.settings.force_destination);
    let mut close=runtime(fixtures::queue_close);
    assert!(close.find("save-exit").is_some());tap(&mut close,"keep-downloading");
    assert!(close.state.confirm_action.is_none());assert_eq!(close.state.jobs.len(),5);
    let mut cleanup=runtime(fixtures::queue_cleanup);
    tap(&mut cleanup,"confirm-clear-unsuccessful");assert_eq!(cleanup.state.jobs.len(),4);
    cleanup.state.undo_last();assert_eq!(cleanup.state.jobs.len(),5);
}
