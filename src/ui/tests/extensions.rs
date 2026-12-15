use super::*;
use crate::{extensions::Kind, fixtures};
use std::path::PathBuf;

fn select_category(rt: &mut Runtime<App>, category: &str) {
    tap(rt, &format!("ext-filter-{category}"));
    for _ in 0..36 {
        rt.frame(1.0 / 60.0);
    }
}

#[test]
fn old_extensions_are_blocked_until_replaced() {
    let mut rt = runtime(fixtures::required_extension_updates);
    assert!(rt.find("required-updates").is_some());
    tap(&mut rt, "download");
    assert!(rt.state.jobs.is_empty());
    rt.state.enqueue();
    assert!(rt.state.jobs.is_empty());
    assert!(rt.state.resolvers_for("open.spotify.com").is_empty());
    assert!(rt.state.catalog_providers().next().is_none());
    assert!(!rt.state.installed.iter().any(|item| item.manifest.supports_lookup()));

    tap(&mut rt, "open-required-updates");
    assert_eq!(rt.state.page, Page::Extensions);
    assert!(rt.find("required-update-apollo").is_some());
    assert!(rt.find("online-status-apollo").is_none());
    select_category(&mut rt, "resolvers");
    assert!(rt.find("required-update-odesli").is_some());
    select_category(&mut rt, "downloaders");
    rt.state.apply(crate::app::Msg::Imported(
        PathBuf::from("update.fext"),
        Ok(Box::new(fixtures::installed("apollo"))),
    ));
    rt.invalidate();
    rt.frame(1.0);
    assert!(rt.find("required-update-apollo").is_none());
    assert!(rt.find("online-status-apollo").is_some());
    tap(&mut rt, "nav-downloads");
    tap(&mut rt, "download");
    assert_eq!(rt.state.jobs[0].extension.manifest.id, "apollo");
}

#[test]
fn extension_details_disable_routing_and_restore_portable_choices(){
    let mut rt=runtime_at(fixtures::extension_details,(1200.,860.));
    assert!(rt.find("changelog-apollo").is_some());
    assert!(rt.find("stats-apollo").is_some());
    assert!(rt.find("verify-apollo").is_some());
    assert!(rt.find("disabled-hermes").is_some());
    let dir=tempfile::tempdir().unwrap();
    let path=dir.path().join("options.json");
    rt.state.settings.preferred.insert("tidal".into(),"nereus".into());
    tap(&mut rt,"backup-options");
    rt.resolve_file_dialog(Some(path.clone())).unwrap();rt.frame(0.);
    let data=std::fs::read_to_string(&path).unwrap();
    assert!(data.contains("nereus") && !data.contains("output") && !data.contains("stats"));
    tap(&mut rt,"enable-apollo");
    assert!(rt.state.settings.disabled.contains("apollo"));
    assert!(!rt.state.candidates_for("tidal.com").iter().any(|i|i.manifest.id=="apollo"));
    tap(&mut rt,"restore-options");
    rt.resolve_file_dialog(Some(path)).unwrap();rt.frame(0.);
    tap(&mut rt,"confirm-restore");
    assert!(!rt.state.settings.disabled.contains("apollo"));
    assert!(rt.state.candidates_for("tidal.com").iter().any(|i|i.manifest.id=="apollo"));
}

#[test]
fn version_updates_are_informational_and_disappear_after_manual_replacement() {
    use crate::{app::Msg, extension_updates::{self, CheckState}};
    let mut rt = runtime(fixtures::extensions_page);
    let installed_before: Vec<_> = rt.state.installed.iter().map(|i| i.manifest.clone()).collect();
    let feed = extension_updates::parse(br#"{"schema_version":1,"extensions":{"hermes":{"version":"1.0.3"},"nereus":{"version":"1.0.2+same"},"unknown":{"version":"9.0.0"}}}"#).unwrap();
    rt.state.apply(Msg::ExtensionVersionsChecked(Ok(feed)));
    rt.invalidate();
    rt.frame(1.0);
    assert!(rt.find("extension-update-hermes").is_some());
    assert!(rt.find("extension-update-nereus").is_none());
    assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some("extension-update-summary") && el.text.as_deref() == Some("1 update available. Download packages manually.")));
    assert_eq!(rt.state.installed.iter().map(|i| i.manifest.clone()).collect::<Vec<_>>(), installed_before);
    assert_eq!(rt.state.importing, 0);
    tap(&mut rt, "check-extension-updates");
    assert_eq!(rt.state.extension_update_check, CheckState::Checking);
    rt.state.apply(Msg::ExtensionVersionsChecked(Err("offline".into())));
    rt.invalidate();
    rt.frame(1.0);
    assert!(rt.find("extension-update-hermes").is_some(), "failed checks keep last known information");
    assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some("extension-update-summary") && el.text.as_deref().is_some_and(|t| t.contains("Could not check updates"))));
    let mut replacement = fixtures::installed("hermes");
    replacement.manifest.version = "1.0.3".into();
    rt.state.apply(Msg::Imported(PathBuf::from("update.fext"), Ok(Box::new(replacement))));
    rt.invalidate();
    rt.frame(1.0);
    assert!(rt.find("extension-update-hermes").is_none());

    let mut current = runtime(fixtures::extension_updates_current);
    for item in &current.state.installed {
        assert!(current.find(&format!("extension-update-{}", item.manifest.id)).is_none());
    }
    tap(&mut current, "check-extension-updates");
    assert_eq!(current.state.extension_update_check, CheckState::Checking);
}

#[test]
fn update_indicators_and_refresh_stay_accessible_at_supported_widths() {
    for size in [crate::MIN_WINDOW_SIZE, (1280.0, 820.0), (1920.0, 1080.0)] {
        let mut rt = runtime_at(fixtures::extension_updates_available, size);
        assert!(rt.find("check-extension-updates").is_some());
        assert!(rt.find("check-extension-status").is_some());
        assert!(rt.find("install-extension").is_some());
        assert!(rt.find("extension-update-hermes").is_some());
        let ([x, _, width, _], _) = rt.presented("ext-hermes").unwrap();
        let ([ux, _, uw, _], _) = rt.presented("extension-update-hermes").unwrap();
        assert!(ux >= x && ux + uw <= x + width);
        tap(&mut rt, "check-extension-updates");
        assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some("extension-update-summary") && el.text.as_deref() == Some("Checking extension versions…")));
    }
}

#[test]
fn extensions_lists_local_installs_and_keeps_the_header_actions_visible() {
    let mut empty = runtime(fixtures::extensions_empty);
    assert!(empty.find("drop-zone").is_some());
    assert!(empty.find("ext-athena").is_none());
    tap(&mut empty, "nav-downloads");
    tap(&mut empty, "go-extensions");
    assert_eq!(empty.state.page, Page::Extensions);

    let mut rt = runtime_at(fixtures::extensions_page, (1080.0, 490.0));
    assert!(rt.find("drop-zone").is_none());
    for id in rt.state.installed.iter().filter(|item| item.manifest.kind == Kind::Downloader).map(|item| &item.manifest.id) {
        assert!(rt.find(&format!("ext-{id}")).is_some(), "{id} is listed");
        assert!(rt.find(&format!("site-{id}")).is_some(), "{id} links from its name");
    }
    for key in ["install-file", "refresh", "ext-zeus", "install-nereus"] {
        assert!(rt.find(key).is_none(), "{key} is absent");
    }
    assert!(rt.find("kind-odesli").is_none() && rt.find("kind-athena").is_some());
    let install = rt.find("install-extension").unwrap();
    let check = rt.find("check-extension-status").unwrap();
    assert!(install.0 > check.0 && install.1 == check.1);
    let ([_, head_y, _, head_h], _) = rt.presented("page-head").unwrap();
    assert_eq!(rt.presented("extension-filters").unwrap().0[1], head_y + head_h + 16.0);
    rt.wheel(760.0, 415.0, -2000.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.scroll_at_bottom("extension-list"), Some(true));
    assert_eq!(rt.find("install-extension"), Some(install));
}

#[test]
fn remove_all_requires_confirmation_and_removes_packages_across_filters() {
    let root = tempfile::tempdir().unwrap();
    let mut rt = runtime_at(fixtures::extensions_page, crate::MIN_WINDOW_SIZE);
    rt.state.paths.root = root.path().to_path_buf();
    rt.state.link = Some(crate::app::Link::new(std::sync::Arc::new(|| {})));
    let ids: Vec<_> = rt.state.installed.iter().map(|item| item.manifest.id.clone()).collect();
    for id in &ids {
        std::fs::create_dir_all(rt.state.paths.extension(id)).unwrap();
    }
    let data = rt.state.paths.data("hermes");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("settings"), "keep").unwrap();
    let history = rt.state.history.clone();

    select_category(&mut rt, "lyrics");
    tap(&mut rt, "remove-all-extensions");
    let count = format!("This will uninstall {} installed extensions.", ids.len());
    assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some("remove-all-extensions-counts")
        && el.text.as_deref().is_some_and(|detail| detail.starts_with(&count))));
    rt.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods::default() });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.confirm_action.is_none());
    assert!(ids.iter().all(|id| rt.state.paths.extension(id).is_dir()));

    tap(&mut rt, "remove-all-extensions");
    tap(&mut rt, "confirm-remove-all-extensions");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while !rt.state.removing.is_empty() && std::time::Instant::now() < deadline {
        rt.update(|s, tx| { s.drain_with(0.0, tx); });
        rt.frame(1.0 / 60.0);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(rt.state.installed.is_empty() && rt.state.removing.is_empty());
    assert!(rt.find("drop-zone").is_some() && rt.find("remove-all-extensions").is_none());
    assert!(rt.state.extension_filter.is_none());
    assert!(ids.iter().all(|id| !rt.state.paths.extension(id).exists()));
    assert_eq!(std::fs::read_to_string(data.join("settings")).unwrap(), "keep");
    assert_eq!(rt.state.history, history);
}

#[test]
fn remove_all_explains_which_work_needs_to_finish() {
    let mut rt = runtime(fixtures::extensions_page);
    fixtures::job(&mut rt.state, "hermes", "https://music.amazon.com/tracks/B00GZKCOQM", Status::Queued);
    tap(&mut rt, "remove-all-extensions");
    assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some("remove-all-extensions-counts")
        && el.text.as_deref().is_some_and(|detail| detail.contains("Wait for active jobs"))));
    tap(&mut rt, "confirm-remove-all-extensions");
    assert_eq!(rt.state.confirm_action, Some(crate::app::ConfirmAction::RemoveAllExtensions));
    assert!(rt.state.removing.is_empty());
}

#[test]
fn old_athena_status_only_shows_current_service_badges() {
    let mut rt = runtime(fixtures::extensions_page);
    tap(&mut rt, "ext-filter-downloaders");
    let elements = rt.elements();
    assert!(elements.iter().any(|el| el.path.contains("services-athena/") && el.text.as_deref() == Some("Amazon Music")));
    assert!(elements.iter().all(|el| el.text.as_deref() != Some("Yandex Music")));
}

#[test]
fn extension_cards_are_alphabetical_within_each_category() {
    let mut rt = runtime(fixtures::extensions_page);
    tap(&mut rt, "nav-downloads");
    tap(&mut rt, "nav-extensions");
    for (category, order) in [
        ("downloaders", &["apollo", "athena", "hermes", "nereus", "poseidon"][..]),
        ("resolvers", &["odesli", "squigly"][..]),
        ("metadata", &["musicbrainz"][..]),
        ("lyrics", &["betterlyrics", "lrclib", "lyricsplus", "musixmatch"][..]),
    ] {
        select_category(&mut rt, category);
        let positions: Vec<_> = order.iter().map(|id| rt.presented(&format!("ext-{id}")).unwrap().0[1]).collect();
        assert!(positions.windows(2).all(|pair| pair[0] < pair[1]), "{positions:?}");
    }
}

#[test]
fn extension_settings_use_manifest_choices_and_update_the_composer() {
    let mut rt = runtime(|s| {
        fixtures::extension_options(s);
        s.extension_settings = None;
    });
    assert!(rt.find("configure-odesli").is_none());
    assert!(rt.find("extension-options-nereus").is_none());
    tap(&mut rt, "configure-nereus");
    for _ in 0..30 { rt.frame(1.0 / 60.0); }
    tap(&mut rt, "setting-nereus-quality/segment1");
    assert_eq!(rt.state.settings.options.get("nereus/quality").map(String::as_str), Some("hires"));

    tap(&mut rt, "configure-zeus");
    assert!(rt.find("extension-options-nereus").is_none());
    for _ in 0..30 { rt.frame(1.0 / 60.0); }
    tap(&mut rt, "setting-zeus-region/segment1");
    assert_eq!(rt.state.settings.options.get("zeus/region").map(String::as_str), Some("eu"));

    tap(&mut rt, "nav-downloads");
    assert!(rt.find("option-quality").is_some());
    let quality = rt.state.selected().unwrap().manifest.options.iter().find(|o| o.key == "quality").unwrap();
    assert_eq!(rt.state.pick_index("nereus", quality), 1);
}

#[test]
fn web_cover_size_is_saved_per_extension() {
    let mut rt = runtime(fixtures::cover_art_size);
    let picked = |rt: &Runtime<App>, id: &str| {
        let provider = rt.state.installed.iter().find(|i| i.manifest.id == id).unwrap();
        rt.state.pick_index(id, &provider.manifest.options[0])
    };
    assert_eq!(picked(&rt, "qobuz-web"), 1);
    assert!(rt.find("setting-qobuz-web-cover-size/segment2").is_none());
    tap(&mut rt, "setting-qobuz-web-cover-size/segment0");
    assert_eq!(picked(&rt, "qobuz-web"), 0);
    assert_eq!(picked(&rt, "tidal-web"), 2);
    assert_eq!(rt.state.settings.options["qobuz-web/cover-size"], "600");
}

#[test]
fn extension_settings_fold_without_moving_the_card_header() {
    let mut rt = runtime_at(|s| {
        fixtures::extension_options(s);
        s.extension_settings = None;
    }, (1280.0, 720.0));
    let height = |rt: &Runtime<App>| rt.presented("ext-hermes").unwrap().0[3];
    let next_top = |rt: &Runtime<App>| rt.presented("ext-zeus").unwrap().0[1];
    let trigger = rt.presented("configure-hermes").unwrap().0;
    let closed = height(&rt);
    let next_closed = next_top(&rt);
    let settle = |rt: &mut Runtime<App>| {
        for _ in 0..45 { rt.frame(1.0 / 60.0); }
    };

    tap(&mut rt, "configure-hermes");
    let opening = height(&rt);
    assert_eq!(rt.presented("configure-hermes").unwrap().0, trigger);
    assert!((next_top(&rt) - next_closed - (opening - closed)).abs() < 1.0);
    settle(&mut rt);
    let opened = height(&rt);
    assert!(closed < opening && opening < opened, "heights while opening: {closed}, {opening}, {opened}");

    tap(&mut rt, "configure-hermes");
    let closing = height(&rt);
    assert!(closed < closing && closing < opened, "height while closing: {closing}");
    assert_eq!(rt.presented("configure-hermes").unwrap().0, trigger);
    settle(&mut rt);
    assert_eq!(height(&rt), closed);
    assert_eq!(next_top(&rt), next_closed);
    assert!(rt.find("setting-hermes-quality").is_none());
}

#[test]
fn the_empty_extension_drop_zone_highlights_and_yields_to_the_install_button() {
    let mut rt = runtime(fixtures::extensions_empty);
    let (empty, _) = rt.presented("drop-zone").unwrap();
    assert_eq!(empty[3], 224.0);
    let content = rt.presented("extensions-page").unwrap().0;
    assert!((empty[0] + empty[2] / 2.0 - content[0] - content[2] / 2.0).abs() < 1.0);

    let package = PathBuf::from("C:/Downloads/odesli.fext");
    let at = Some((900.0, 620.0));
    rt.drag_files(vec![package.clone()], at);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.drop_over);
    assert!(rt.find("drop-overlay").is_none());
    assert!(rt.elements().iter().any(|element| element.text.as_deref() == Some("Drop to Install")));

    rt.drop_files(vec![package.clone()], at);
    rt.frame(1.0 / 60.0);
    assert!(rt.elements().iter().any(|element| element.text.as_deref() == Some("Installing Packages…")));

    rt.state.apply(crate::app::Msg::Imported(package, Ok(Box::new(fixtures::installed("odesli")))));
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    assert!(rt.find("drop-zone").is_none());
    assert!(rt.find("install-extension").is_some());
    assert!(rt.find("ext-odesli").is_some());
}

#[test]
fn both_extension_install_controls_can_browse_and_import_a_local_package() {
    for (scene, key) in [(fixtures::extensions_empty as fn(&mut App), "drop-zone"), (fixtures::extensions_page, "install-extension")] {
        let mut rt = runtime(scene);
        tap(&mut rt, key);
        let (kind, options) = rt.file_dialog().expect("the install control requests a file picker");
        assert_eq!(kind, rune::FileDialogKind::Open);
        assert_eq!(options.filters, [("Extension Packages (*.fext)".into(), vec!["fext".into()])]);

        rt.resolve_file_dialog(None).unwrap();
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.importing, 0);

        tap(&mut rt, key);
        rt.resolve_file_dialog(Some(PathBuf::from("C:/Downloads/legacy.zip"))).unwrap();
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.importing, 0);
        assert_eq!(rt.state.notice.as_ref().unwrap().message, "Select only .fext extension packages.");

        tap(&mut rt, key);
        rt.resolve_file_dialog(Some(PathBuf::from("C:/Downloads/zeus.fext"))).unwrap();
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.importing, 1);
    }
}

#[test]
fn populated_extensions_shows_a_drop_overlay_only_while_dragging_packages() {
    let mut rt = runtime(fixtures::extensions_page);
    let at = Some((120.0, 400.0));
    rt.drag_files(vec![PathBuf::from("C:/Downloads/song.flac")], at);
    rt.frame(1.0 / 60.0);
    assert!(rt.find("drop-overlay").is_none());

    let package = PathBuf::from("C:/Downloads/zeus.fext");
    rt.drag_files(vec![package.clone()], at);
    rt.frame(1.0 / 60.0);
    assert!(rt.find("drop-overlay").is_some());
    rt.drop_files(vec![package], at);
    rt.frame(1.0 / 60.0);
    assert!(rt.find("drop-overlay").is_none());
    assert_eq!(rt.state.importing, 1);
    assert!(rt.elements().iter().any(|element| element.text.as_deref() == Some("Installing Packages…")));
}

#[test]
fn extension_cards_show_kind_tiles_and_hide_lyrics_provider_badges() {
    let mut rt = runtime(|s| {
        fixtures::extension_badges(s);
        s.images(std::sync::Arc::new(|| {}));
        for image in s.provider_logos.values() {
            image.wait().expect("embedded provider logo decodes");
        }
    });
    tap(&mut rt, "nav-downloads");
    tap(&mut rt, "nav-extensions");

    let mut fills = Vec::new();
    for (category, kind, id, glyph, badges) in [
        ("downloaders", "Downloader", "apollo", "lucide-cloud-download", &[
            ("apollo", "qobuz", "Qobuz"), ("apollo", "tidal", "Tidal"),
            ("apollo", "deezer", "Deezer"), ("poseidon", "tidal", "Tidal"),
        ][..]),
        ("metadata", "Metadata", "musicbrainz", "lucide-tag", &[
            ("musicbrainz", "musicbrainz", "MusicBrainz"), ("spotify-web", "spotify", "Spotify"),
        ][..]),
        ("lyrics", "Lyrics", "betterlyrics", "lucide-mic-vocal", &[][..]),
        ("resolvers", "Link Resolver", "odesli", "lucide-share-2", &[
            ("odesli", "spotify", "Spotify"), ("odesli", "youtube-music", "YouTube Music"),
            ("odesli", "amazon", "Amazon Music"), ("odesli", "apple", "Apple Music"),
        ][..]),
    ] {
        select_category(&mut rt, category);
        let elements = rt.elements();
        let tile_key = format!("kind-{id}");
        assert!(rt.find(&format!("{tile_key}/{glyph}")).is_some());
        assert!(rt.find(&format!("kind-label-{id}")).is_none());
        let tile = elements.iter().find(|el| el.key.as_deref() == Some(tile_key.as_str())).unwrap();
        assert_eq!(tile.label.as_deref(), Some(kind));
        assert!(!fills.contains(&tile.fill), "{kind} has a distinct tile color");
        fills.push(tile.fill);
        assert!(tile.rect[0] < rt.presented(&format!("site-{id}")).unwrap().0[0]);

        if category == "lyrics" {
            for id in ["betterlyrics", "lrc-red", "lrclib", "lyricsplus", "musixmatch"] {
                assert!(rt.find(&format!("site-{id}")).is_some(), "{id} shows its name");
                assert!(rt.find(&format!("services-{id}")).is_none(), "{id} hides its provider badge");
            }
        }
        for (id, icon, label) in badges {
            let group = format!("/services-{id}/");
            let key = format!("provider-icon-{icon}");
            let logo = elements.iter().find(|el| el.path.contains(&group) && el.key.as_deref() == Some(key.as_str())).unwrap();
            let (title, _) = rt.presented(&format!("site-{id}")).unwrap();
            assert!(logo.rect[1] >= title[1] + title[3], "{label} is below the extension name");
            assert_eq!(elements[logo.parent.unwrap()].fill, rune::Color::TRANSPARENT);
            assert!(elements.iter().any(|el| el.path.contains(&group) && el.text.as_deref() == Some(*label)));
        }
    }
    let ([status_x, status_y, status_w, status_h], _) = rt.presented("online-status-odesli").unwrap();
    let ([remove_x, remove_y, _, remove_h], _) = rt.presented("remove-odesli").unwrap();
    assert!((remove_x - status_x - status_w - 8.0).abs() < 1.0);
    assert!((status_y + status_h / 2.0 - remove_y - remove_h / 2.0).abs() < 1.0);

    let elements = rt.elements();
    let (status_index, _) = elements.iter().enumerate()
        .find(|(_, el)| el.key.as_deref() == Some("online-status-odesli")).unwrap();
    let [badge_x, _, badge_w, _] = elements.iter().find(|el| el.parent == Some(status_index)).unwrap().rect;
    let padding = crate::astryx::theme::FLACORA.spacing.small;
    assert!((badge_x - status_x - padding).abs() < 1.0);
    assert!((status_x + status_w - badge_x - badge_w - padding).abs() < 1.0);
    rt.pointer_move(status_x + padding / 2.0, status_y + status_h / 2.0);
    for _ in 0..12 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some("online-status-odesli") && el.hover > 0.5));
}

#[test]
fn offline_cards_move_to_the_bottom_and_return_after_a_successful_recheck() {
    use crate::{app::Msg, store::ExtensionStatus};

    let mut rt = runtime(fixtures::extension_offline_order);
    for item in &mut rt.state.installed {
        item.manifest.status.clear();
        item.manifest.description.clear();
        item.manifest.status_url = None;
    }
    rt.state.link = Some(crate::app::Link::new(std::sync::Arc::new(|| {})));

    let assert_order = |rt: &Runtime<App>, ids: &[&str]| {
        let positions: Vec<_> = ids.iter().map(|id| rt.presented(&format!("ext-{id}")).unwrap().0[1]).collect();
        assert!(positions.windows(2).all(|pair| pair[0] < pair[1]), "{ids:?}: {positions:?}");
    };
    let finish_check = |rt: &mut Runtime<App>, id: &str, status| {
        let check = rt.state.checking[id];
        rt.state.apply(Msg::ExtensionStatus { id: id.into(), check, status });
        rt.invalidate();
        for _ in 0..36 {
            rt.frame(1.0 / 60.0);
        }
    };
    let offline = ["poseidon", "zeus", "apollo", "athena"];
    assert_order(&rt, &offline);
    tap(&mut rt, "status-details-apollo/trigger");
    assert!(rt.find("status-detail-apollo").is_some());
    tap(&mut rt, "online-status-apollo");
    assert_order(&rt, &offline);
    assert!(rt.find("status-details-apollo").is_none());
    finish_check(&mut rt, "apollo", ExtensionStatus::Unknown("Could not confirm availability.".into()));
    assert_order(&rt, &offline);
    assert!(rt.find("status-details-apollo").is_some());
    assert!(rt.find("status-detail-apollo").is_none());

    tap(&mut rt, "online-status-apollo");
    finish_check(&mut rt, "apollo", ExtensionStatus::Online);
    assert_order(&rt, &["apollo", "poseidon", "zeus", "athena"]);

    tap(&mut rt, "online-status-athena");
    finish_check(&mut rt, "athena", ExtensionStatus::Services(vec!["Tidal".into()]));
    assert_order(&rt, &["apollo", "athena", "poseidon", "zeus"]);

    tap(&mut rt, "online-status-apollo");
    finish_check(&mut rt, "apollo", ExtensionStatus::Offline("The endpoint is unreachable.".into()));
    assert_order(&rt, &["athena", "poseidon", "zeus", "apollo"]);
}

#[test]
fn extension_status_refresh_checks_every_installed_category() {
    let mut rt = runtime(fixtures::extension_status);
    for (category, id, label) in [
        ("downloaders", "hermes", "Online"), ("downloaders", "athena", "Offline"),
        ("resolvers", "odesli", "Status Unknown"), ("metadata", "musicbrainz", "Online"),
        ("lyrics", "betterlyrics", "Degraded"),
    ] {
        select_category(&mut rt, category);
        let key = format!("online-status-{id}");
        assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some(&key) && el.label.as_deref() == Some(label)));
    }

    // Unknown legacy extensions without a domain finish without issuing a network request.
    for installed in &mut rt.state.installed {
        installed.manifest.id = format!("test-{}", installed.manifest.id);
        installed.manifest.status.clear();
        installed.manifest.description.clear();
        installed.manifest.status_url = None;
    }
    rt.state.link = Some(crate::app::Link::new(std::sync::Arc::new(|| {})));
    rt.frame(0.0);
    tap(&mut rt, "check-extension-status");
    assert!(rt.state.checking.len() <= 4, "status checks are concurrency-bounded");
    assert_eq!(rt.state.checking.len() + rt.state.status_queue.len(), rt.state.installed.len());
    assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some("online-status-test-betterlyrics")
        && el.label.as_deref() == Some("Checking…")));
}

#[test]
fn extension_filters_show_one_category_and_fall_back_when_it_is_removed() {
    let mut rt = runtime(fixtures::extension_badges);
    let categories = ["downloaders", "resolvers", "metadata", "lyrics"];
    let active = |rt: &Runtime<App>, category: &str| {
        let shown: Vec<_> = categories.iter().copied()
            .filter(|key| rt.find(&format!("extension-category-{key}")).is_some())
            .collect();
        assert_eq!(shown, [category]);
    };
    assert!(rt.find("ext-filter-all").is_none());
    active(&rt, "downloaders");
    for category in ["resolvers", "lyrics", "metadata"] {
        select_category(&mut rt, category);
        active(&rt, category);
    }
    rt.state.apply(crate::app::Msg::Removed("musicbrainz".into(), Ok(())));
    rt.state.apply(crate::app::Msg::Removed("spotify-web".into(), Ok(())));
    rt.invalidate();
    for _ in 0..36 {
        rt.frame(1.0 / 60.0);
    }
    active(&rt, "downloaders");
}

#[test]
fn changing_the_extension_category_resets_the_scroll_position() {
    let mut rt = runtime_at(fixtures::extensions_page, (1080.0, 430.0));
    let top = |rt: &Runtime<App>| rt.presented("extension-category-downloaders").unwrap().0[1];
    let list_top = rt.presented("extension-list").unwrap().0[1];
    rt.wheel(760.0, 390.0, -120.0);
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    assert!(top(&rt) < list_top - 60.0);
    select_category(&mut rt, "lyrics");
    select_category(&mut rt, "downloaders");
    assert!((top(&rt) - list_top).abs() < 1.0);
}

#[test]
fn offline_details_are_collapsed_and_only_one_card_opens_at_a_time() {
    let mut rt = runtime(fixtures::extension_offline_order);
    let reason = "The status endpoint returned HTTP 502.";
    assert!(rt.find("status-details-apollo/trigger").is_some());
    assert!(rt.find("status-detail-apollo").is_none());
    assert!(!rt.accessibility_json().to_string().contains(reason));
    assert!(rt.find("status-details-athena/trigger").is_some());
    assert!(rt.find("status-detail-athena").is_none());

    tap(&mut rt, "status-details-apollo/trigger");
    assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some("status-detail-apollo")
        && el.text.as_deref() == Some(reason)));

    tap(&mut rt, "status-details-athena/trigger");
    assert!(rt.find("status-detail-apollo").is_none());
    assert!(rt.find("status-detail-athena").is_some());
    tap(&mut rt, "status-details-athena/trigger");
    assert!(rt.find("status-detail-athena").is_none());
    assert!(rt.state.checking.is_empty());
}

#[test]
fn extensions_can_be_filtered_by_category_and_rechecked_individually() {
    let mut rt = runtime(fixtures::extension_status);
    select_category(&mut rt, "resolvers");
    assert!(rt.find("status-detail-odesli").is_none());
    tap(&mut rt, "status-details-odesli/trigger");
    assert!(rt.find("status-detail-odesli").is_some(), "unknown status reason displays below header");
    let ([_, remove_y, _, remove_h], _) = rt.presented("remove-odesli").unwrap();
    let ([_, detail_y, _, _], _) = rt.presented("status-detail-odesli").unwrap();
    assert!(
        detail_y >= remove_y + remove_h - 1.0,
        "status error text must sit below card actions without overlapping them: detail_y={detail_y}, actions_bottom={}",
        remove_y + remove_h
    );
    assert!(rt.find("ext-filter-lyrics").is_some());
    select_category(&mut rt, "lyrics");
    assert!(rt.find("ext-betterlyrics").is_some());
    assert!(rt.find("ext-hermes").is_none());
    select_category(&mut rt, "downloaders");
    assert!(rt.find("ext-hermes").is_some());

    // Clicking one extension's status badge re-checks only that extension.
    for installed in &mut rt.state.installed {
        installed.manifest.id = format!("one-{}", installed.manifest.id);
        installed.manifest.status.clear();
        installed.manifest.description.clear();
        installed.manifest.status_url = None;
    }
    rt.state.link = Some(crate::app::Link::new(std::sync::Arc::new(|| {})));
    rt.invalidate();
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    tap(&mut rt, "online-status-one-hermes");
    assert_eq!(rt.state.checking.len(), 1);
    assert!(rt.state.checking.contains_key("one-hermes"));
}

#[test]
fn extensions_opens_rentry_in_both_states() {
    for scene in [fixtures::extensions_empty as fn(&mut App), fixtures::extensions_page] {
        let mut rt = runtime(scene);
        assert!(rt.elements().iter().any(|el| {
            el.key.as_deref() == Some("download-extensions") && el.text.as_deref() == Some("Get Extensions on Rentry")
        }));
        tap(&mut rt, "download-extensions");
        assert_eq!(rt.take_url_requests(), ["https://rentry.org/flacora"]);
    }
}

#[test]
fn extension_cards_omit_the_data_folder_button_in_every_category() {
    let mut rt = runtime(fixtures::extension_badges);
    for (category, id) in [
        ("downloaders", "apollo"),
        ("resolvers", "odesli"),
        ("metadata", "musicbrainz"),
        ("lyrics", "lrc-red"),
    ] {
        select_category(&mut rt, category);
        assert!(rt.find(&format!("remove-{id}")).is_some());
        assert!(rt.find(&format!("data-{id}")).is_none());
    }
}

#[test]
fn extension_card_remove_can_be_cancelled_inline() {
    let mut rt = runtime(fixtures::extensions_page);
    tap(&mut rt, "remove-hermes");
    assert_eq!(rt.state.confirm_action, Some(crate::app::ConfirmAction::RemoveExtension("hermes".into())));
    assert!(rt.find("cancel-remove-hermes").is_some());
    tap(&mut rt, "cancel-remove-hermes");
    assert!(rt.state.confirm_action.is_none());
}

#[test]
fn an_available_update_stays_in_the_sidebar_on_settings() {
    let rt = runtime(fixtures::settings_update_available);
    assert!(rt.find("sidebar-update").is_some());
    assert!(rt.find("check-for-updates").is_none());
    assert!(rt.find("app-update").is_none());
    assert!(rt.find("view-update-release").is_none());
}

#[test]
fn extension_names_open_websites_without_displaying_domains() {
    let mut rt = runtime(fixtures::extension_badges);
    for (id, name) in [("apollo", "Apollo"), ("poseidon", "Poseidon")] {
        let key = format!("site-{id}");
        assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some(key.as_str()) && el.text.as_deref() == Some(name)));
        tap(&mut rt, &key);
        assert!(rt.take_url_requests().is_empty(), "downloader names are plain text");
    }
    for (category, id, name, domain) in [
        ("resolvers", "odesli", "Odesli", "odesli.example"),
        ("lyrics", "lrc-red", "LRC Red", "lrc-red.example"),
        ("metadata", "musicbrainz", "MusicBrainz", "musicbrainz.example"),
    ] {
        select_category(&mut rt, category);
        let key = format!("site-{id}");
        let elements = rt.elements();
        assert!(elements.iter().any(|el| el.key.as_deref() == Some(key.as_str()) && el.text.as_deref() == Some(name)));
        assert!(elements.iter().all(|el| !el.text.as_deref().is_some_and(|text| text.contains(domain))));
        tap(&mut rt, &key);
        assert_eq!(rt.take_url_requests(), [format!("https://{domain}")]);
    }
}

#[test]
fn renamed_installations_use_canonical_controls_and_keep_queued_options() {
    let mut rt=runtime(fixtures::extension_identity_migration);
    assert!(rt.find("ext-hera").is_some());assert!(rt.find("ext-previous-downloader").is_none());
    assert_eq!(rt.state.settings.preferred["tidal"],"hera");assert_eq!(rt.state.jobs[0].extension.manifest.id,"hera");
    tap(&mut rt,"configure-hera");for _ in 0..30 {rt.frame(1.0/60.0);}
    tap(&mut rt,"setting-hera-quality/segment0");assert_eq!(rt.state.settings.options["hera/quality"],"cd");
    assert_eq!(rt.state.jobs[0].option_values["quality"],"hires");
    tap(&mut rt,"nav-downloads");tap(&mut rt,"retry-1");
    assert_eq!(rt.state.jobs[0].status,crate::jobs::Status::Queued);assert_eq!(rt.state.jobs[0].extension.manifest.id,"hera");
    assert_eq!(rt.state.jobs[0].option_values["quality"],"hires");
}
