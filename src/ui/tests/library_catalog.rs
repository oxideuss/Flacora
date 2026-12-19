use super::*;
use crate::{fixtures, jobs::Status};

#[test]
fn catalog_header_artwork_preserves_geometry_and_selection_when_resized() {
    let mut rt = runtime(|s| {
        fixtures::catalog_results(s);
        s.catalog.result.as_mut().unwrap().artwork = Some("https://example.com/catalog-cover.png".into());
    });
    for size in [crate::MIN_WINDOW_SIZE, (1280.0, 720.0), (2560.0, 1440.0)] {
        rt.set_viewport(size, 1.0);
        rt.frame(0.0);
        rt.frame(0.6);
        let (cover, _) = rt.presented("catalog-cover").expect("catalog header artwork");
        let (page, _) = rt.presented("catalog-result-page").unwrap();
        let (select, _) = rt.presented("catalog-select-all").unwrap();
        assert_eq!((cover[2], cover[3]), (64.0, 64.0));
        assert!(cover[0] >= page[0] && cover[0] + cover[2] <= page[0] + page[2]);
        assert!(select[0] > cover[0] + cover[2], "selection stays beside the artwork");
    }
    tap(&mut rt, "catalog-select-all");
    assert!(!rt.state.catalog.selected.is_empty());
    tap(&mut rt, "catalog-use");
    assert_eq!(rt.state.page, crate::app::Page::Downloads);
    assert!(!rt.state.url.text.is_empty());
}

#[test]
fn the_library_shows_its_recorded_source_and_leaves_older_links_generic() {
    let mut rt = runtime(|s| {
        fixtures::library_sources(s);
        s.images(std::sync::Arc::new(|| {}));
        for image in s.provider_logos.values() {
            image.wait().expect("embedded provider logo decodes");
        }
    });
    tap(&mut rt, "nav-downloads");
    tap(&mut rt, "nav-library");

    let elements = rt.elements();
    let mut source_positions = Vec::new();
    for (row, key, name) in [("entry-0", "provider-icon-tidal", "Tidal"), ("entry-3", "source-link", "Audio Source")] {
        let source = elements.iter().find(|el| el.path.contains(row) && el.key.as_deref() == Some(key)).unwrap();
        assert_eq!(source.role, "img");
        assert_eq!(source.help.as_deref(), Some(name));
        assert_eq!(source.fill, rune::Color::TRANSPARENT);
        assert!(!elements.iter().any(|el| el.path.contains(row) && el.text.as_deref() == Some(name)));
        source_positions.push(source.rect[0]);
    }
    assert_eq!(source_positions[0], source_positions[1]);
}

#[test]
fn download_progress_follows_astryx_and_switches_between_reported_stages() {
    let mut rt = runtime(fixtures::queue_indeterminate);
    let track_and_fill = |rt: &Runtime<App>, fill_key: &str| {
        let elements = rt.elements();
        let track = elements.iter().find(|el| el.path.ends_with("/progress-1/track")).unwrap();
        let fill = elements.iter().find(|el| el.key.as_deref() == Some(fill_key) && el.path.contains("/progress-1/track/")).unwrap();
        assert_eq!(track.radius, 4.0);
        assert_eq!(fill.radius, 4.0);
        assert_eq!(track.target[3], 8.0);
        assert_eq!(track.fill, theme::kit(ThemePreset::Neutral, true).c.border_strong);
        (fill.loop_phase, fill.target[2], track.target[2])
    };
    let (loop_phase, segment_width, track_width) = track_and_fill(&rt, "moving-fill");
    assert!(loop_phase.is_some());
    assert!((segment_width / track_width - 0.30).abs() < 0.01);
    let event = |line: &str| crate::app::Msg::Job(1, crate::runner::JobEvent::Line(line.to_owned()));
    rt.state.apply(event(r#"@flacora {"event":"progress","value":0.5}"#));
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    let (loop_phase, fill_width, track_width) = track_and_fill(&rt, "fill");
    assert!(loop_phase.is_none());
    assert!((fill_width / track_width - 0.5).abs() < 0.01);
    assert!(rt.elements().iter().any(|el| el.path.contains("/progress-1/") && el.text.as_deref() == Some("50%")));

    rt.state.apply(event(r#"@flacora {"event":"stage","text":"Writing tags"}"#));
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    assert!(track_and_fill(&rt, "moving-fill").0.is_some());
    assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some("progress-1")
        && el.label.as_deref() == Some("Writing Tags")));
    assert!(!rt.elements().iter().any(|el| el.path.contains("/progress-1/") && el.text.as_deref() == Some("50%")));
}

#[test]
fn downloader_progress_uses_the_installed_name_and_keeps_its_actions() {
    let mut rt = runtime(fixtures::downloader_names);
    assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some("progress-1")
        && el.label.as_deref() == Some("Verifying with Hera")));
    assert!(!rt.elements().iter().any(|el| el.text.as_deref().is_some_and(|text| text.contains("hera.example"))));
    tap(&mut rt, "log-1");
    assert!(rt.find("log-view-1").is_some());
    tap(&mut rt, "log-1");
    assert!(rt.find("log-view-1").is_none());
    rt.state.jobs[0].status = Status::Failed("Hera could not prepare this track".into());
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    assert!(rt.elements().iter().any(|el| el.text.as_deref() == Some("Hera could not prepare this track")));
    assert!(rt.find("retry-1").is_some());
}

#[test]
fn destructive_buttons_use_the_danger_palette() {
    let danger = theme::kit(ThemePreset::Neutral, true).c.danger;
    for (scene, key, filled) in [
        (fixtures::queue_cancel_confirmation as fn(&mut App), "confirm-cancel-all", true),
        (fixtures::queue, "cancel-1", false),
        (fixtures::queue, "remove-4", false),
        (fixtures::library, "clear-history", true),
        (fixtures::library, "remove-entry-0", false),
        (fixtures::extensions_page, "remove-hermes", false),
        (fixtures::settings, "settings-clear-history", true),
    ] {
        let rt = runtime(scene);
        let elements = rt.elements();
        let (index, button) = elements.iter().enumerate().find(|(_, el)| el.key.as_deref() == Some(key)).unwrap();
        assert_eq!(button.fill, if filled { danger.bg } else { rune::Color::TRANSPARENT }, "{key}");
        let icon = elements.iter().find(|el| el.parent == Some(index) && el.key.as_deref() == Some("icon")).unwrap();
        assert_eq!(icon.text_color, Some(danger.fg), "{key}");
    }
}

#[test]
fn recovered_jobs_can_restart_and_completed_cleanup_keeps_unsuccessful_work() {
    let mut rt = runtime(fixtures::queue_recovered);
    assert!(rt.find("status-1").is_some());
    assert!(rt.elements().iter().any(|el| el.text.as_deref() == Some("Interrupted") || el.label.as_deref() == Some("Interrupted")));
    tap(&mut rt, "retry-1");
    assert_eq!(rt.state.jobs[0].status, Status::Queued);
    assert!(rt.state.queue_paused);
    rt.state.clear_finished();
    assert!(rt.state.jobs.iter().any(|job| matches!(job.status, Status::Failed(_))));
    assert!(rt.state.jobs.iter().all(|job| job.status != Status::Done));
    tap(&mut rt, "toggle-pause");
    assert!(!rt.state.queue_paused);
}

#[test]
fn waiting_retries_can_be_cancelled_without_restarting_when_the_timer_expires() {
    let mut rt = runtime(fixtures::queue_retrying);
    assert!(rt.find("queue-filter-retrying").is_some());
    tap(&mut rt, "cancel-1");
    rt.state.promote_due_retries(crate::jobs::now()+60);
    assert_eq!(rt.state.jobs[0].status, Status::Cancelled);
}

#[test]
fn library_hover_highlights_actions_on_a_single_track() {
    let mut rt = runtime(fixtures::library_single);
    let (x, y) = rt.find("entry-0").unwrap();
    rt.pointer_move(x, y);
    for _ in 0..12 {
        rt.frame(1.0 / 60.0);
    }
    let elements = rt.elements();
    let entry = elements.iter().find(|el| el.key.as_deref() == Some("entry-0")).unwrap();
    assert_eq!(entry.hover, 0.0);
    assert_eq!(entry.fill, rune::Color::TRANSPARENT);

    let (x, y) = rt.find("remove-entry-0").unwrap();
    rt.pointer_move(x, y);
    for _ in 0..12 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some("remove-entry-0") && el.hover > 0.5));
    tap(&mut rt, "remove-entry-0");
    assert!(rt.state.history.is_empty());
}

#[test]
fn the_library_scrollbar_stays_visible_and_can_be_dragged_when_tracks_overflow() {
    let mut rt = runtime_at(fixtures::library_overflow, (1280.0, 720.0));
    rt.set_system_scroll_bars(rune::ScrollBars::Always);
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    let ([x, y, w, h], opacity) = rt.presented("thumb").unwrap();
    assert!(w > 0.0 && h > 0.0 && opacity > 0.5);
    let ([card_x, _, card_w, _], _) = rt.presented("library-list").unwrap();
    assert!((card_x + card_w - 1256.0).abs() < 1.0);
    assert!(x >= card_x + card_w);

    let (x, y) = (x + w / 2.0, y + h / 2.0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_move(x, 690.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(x, 690.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.scroll_at_bottom("library-scroll"), Some(true));

    let mut single = runtime(fixtures::library_single);
    single.set_system_scroll_bars(rune::ScrollBars::Always);
    single.frame(1.0 / 60.0);
    let (thumb, opacity) = single.presented("thumb").unwrap();
    assert!(thumb[3] == 0.0 || opacity == 0.0);
}

#[test]
fn the_library_prompts_to_update_outdated_web_metadata() {
    let mut rt = runtime(fixtures::library_outdated_metadata);
    tap(&mut rt, "lookup-0");
    tap(&mut rt, "lookup-0-tidal-web");
    assert!(rt.state.jobs.is_empty());
    assert_eq!(rt.state.page, Page::Library);
    assert!(rt.state.notice.as_ref().is_some_and(|notice| notice.message.contains("v1.0.1")));
}

#[test]
fn the_library_queues_the_chosen_lookup_and_keeps_one_history_entry_per_track() {
    let mut rt = runtime(fixtures::library_lookups);
    assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some("lookup-0") && el.label.as_deref() == Some("Lyrics & Metadata")));
    tap(&mut rt, "lookup-0");
    let elements = rt.elements();
    let card = elements.iter().find(|el| el.key.as_deref() == Some("library-list")).unwrap();
    let panel = elements.iter().find(|el| el.key.as_deref() == Some("lookup-providers-0")).unwrap();
    assert_ne!(card.fill, panel.fill, "lookup panel recesses inside library card");
    for action in ["Get Lyrics", "Tag FLAC", "Export JSON"] {
        assert!(elements.iter().any(|el| el.path.contains("/lookup-providers-0/") && el.text.as_deref() == Some(action)));
    }
    for provider in [
        "betterlyrics", "lrclib", "lrc-red", "lyricsplus", "musixmatch", "musicbrainz",
        "spotify-web", "tidal-web", "deezer-web", "qobuz-web", "amazon-web",
    ] {
        assert!(rt.find(&format!("lookup-0-{provider}")).is_some(), "{provider} is a choice");
    }
    assert!(rt.state.jobs.is_empty(), "opening the picker does not start a lookup");
    tap(&mut rt, "lookup-disclosure-0/trigger");
    assert!(rt.state.lookup_picker.is_none());
    assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some("lookup-0") && el.focused));
    tap(&mut rt, "lookup-0");
    tap(&mut rt, "lookup-0-musixmatch");
    assert_eq!(rt.state.page, Page::Downloads);
    let job = &mut rt.state.jobs[0];
    assert_eq!(job.extension.manifest.id, "musixmatch");
    assert_eq!(job.status, Status::Queued);
    assert!(job.lookup_file.as_ref().is_some_and(|p| p.extension().is_some_and(|ext| ext == "flac")));
    let id = job.id;
    job.status = Status::Running;
    job.handle = Some(crate::runner::JobHandle::detached());
    let count = rt.state.history.len();
    let saved = r#"@flacora {"event":"saved","path":"C:/Music/Golden.lrc"}"#;
    rt.state.job_event(id, crate::runner::JobEvent::Line(saved.into()));
    rt.state.job_event(id, crate::runner::JobEvent::Exit(Ok(0)));
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.jobs[0].status, Status::Done);
    assert_eq!(rt.state.history.len(), count);
    assert!(rt.find("lookup-source-1").is_some() && rt.find("reveal-1").is_some());
}

#[test]
fn a_catalog_lookup_receives_the_library_source_url() {
    let mut rt = runtime(fixtures::library_lookups);
    tap(&mut rt, "lookup-0");
    tap(&mut rt, "lookup-0-tidal-web");
    let [job] = rt.state.jobs.as_slice() else { panic!("expected one metadata lookup") };
    assert_eq!(job.extension.manifest.id, "tidal-web");
    assert_eq!(job.url, rt.state.history[0].url);
    assert!(job.lookup_file.is_some());
}

#[test]
fn one_service_choice_routes_a_fifty_track_catalog_batch() {
    let mut rt = runtime(fixtures::catalog_batch);
    tap(&mut rt, "catalog-use");
    assert!(rt.find("batch-service-manual").is_some());
    assert!(rt.state.batch_service().is_none());
    rt.state.settings.preferred.insert("tidal".into(), "nereus".into());
    tap(&mut rt, "batch-service-tidal");
    tap(&mut rt, "download");
    assert_eq!(rt.state.jobs.len(), 50);
    assert!(rt.state.batch_service().is_none(), "the draft choice was consumed");

    for id in 1..=50 {
        let job = &mut rt.state.jobs[(id - 1) as usize];
        assert_eq!(job.batch_service.map(|service| service.key), Some("tidal"));
        job.status = Status::Running;
        job.handle = Some(crate::runner::JobHandle::detached());
        let links = if id == 1 {
            r#"@flacora {"event":"links","links":{"Amazon Music":"https://music.amazon.com/tracks/B00GZKCOQM"}}"#
        } else {
            r#"@flacora {"event":"links","links":{"Amazon Music":"https://music.amazon.com/tracks/B00GZKCOQM","Tidal":"https://tidal.com/track/123"}}"#
        };
        rt.state.job_event(id, crate::runner::JobEvent::Line(links.into()));
        rt.state.job_event(id, crate::runner::JobEvent::Exit(Ok(0)));
    }

    let (fallback, queued) = rt.state.jobs.split_first().unwrap();
    assert_eq!(fallback.status, Status::Choosing);
    assert_eq!(fallback.choices.len(), 1);
    assert_eq!(fallback.choices[0].service.key, "amazon");
    assert!(queued.iter().all(|job| job.status == Status::Queued && job.extension.manifest.id == "nereus"
        && job.service.is_some_and(|service| service.key == "tidal")));
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some("choices-heading-1")
        && el.text.as_deref() == Some("Tidal is unavailable for this track. Choose a service.")));
    tap(&mut rt, "choose-1-0");
    assert_eq!(rt.state.jobs[0].service.map(|service| service.key), Some("amazon"));
}

#[test]
fn catalog_only_extensions_are_selectable_in_catalog_and_hidden_from_library_lookups() {
    let mut rt = runtime(fixtures::catalog_with_resolver_sources);
    tap(&mut rt, "catalog-provider-ytmusic-web");
    assert_eq!(rt.state.catalog.provider.as_deref(), Some("ytmusic-web"));
    tap(&mut rt, "catalog-provider-apple-web");
    assert_eq!(rt.state.catalog.provider.as_deref(), Some("apple-web"));

    tap(&mut rt, "nav-library");
    tap(&mut rt, "lookup-0");
    assert!(rt.find("lookup-0-deezer-web").is_some());
    assert!(rt.find("lookup-0-apple-web").is_none());
    assert!(rt.find("lookup-0-ytmusic-web").is_none());
}

#[test]
fn catalog_opens_spotify_home_and_switches_feeds_with_the_platform_below_search() {
    let directory = tempfile::tempdir().unwrap();
    let mut rt = runtime(fixtures::catalog_idle);
    rt.state.paths.root = directory.path().to_path_buf();
    for extension in &mut rt.state.installed {
        extension.dir = directory.path().join(&extension.manifest.id);
    }
    rt.state.link = Some(crate::app::Link::new(std::sync::Arc::new(|| {})));

    tap(&mut rt, "nav-downloads");
    tap(&mut rt, "nav-catalog");
    assert_eq!(rt.state.catalog.active_extension(), Some("spotify-web"));
    assert!(rt.find("catalog-home").is_none());
    let ([_, search_top, _, search_height], _) = rt.presented("catalog-input").unwrap();
    let ([_, platforms_top, _, _], _) = rt.presented("catalog-providers").unwrap();
    assert!(platforms_top > search_top + search_height);

    tap(&mut rt, "catalog-provider-tidal-web");
    assert_eq!(rt.state.catalog.provider.as_deref(), Some("tidal-web"));
    assert_eq!(rt.state.catalog.active_extension(), Some("tidal-web"));
}

#[test]
fn catalog_search_back_restores_the_home_feed_and_its_selection() {
    use crate::{app::{Link, Msg}, runner::JobEvent};
    let directory = tempfile::tempdir().unwrap();
    let mut rt = runtime(fixtures::catalog_idle);
    rt.state.paths.root = directory.path().to_path_buf();
    for extension in &mut rt.state.installed {
        extension.dir = directory.path().join(&extension.manifest.id);
    }
    rt.state.link = Some(Link::new(std::sync::Arc::new(|| {})));
    let finish = |rt: &mut Runtime<App>, id, title, home| {
        let sections = if home {
            serde_json::json!([{ "title": "Featured Tracks", "urls": ["https://open.spotify.com/track/1CPZ5BxNNd0n0nF4Orb9JS"] }])
        } else {
            serde_json::json!([])
        };
        let result = serde_json::json!({"event": "catalog", "page": {
            "title": title, "sections": sections,
            "items": [{"kind": "track", "title": "Golden", "url": "https://open.spotify.com/track/1CPZ5BxNNd0n0nF4Orb9JS"}],
        }});
        rt.state.apply(Msg::Catalog(id, JobEvent::Line(format!("{}{result}", crate::protocol::PREFIX))));
        rt.state.apply(Msg::Catalog(id, JobEvent::Exit(Ok(0))));
        rt.invalidate();
        rt.frame(0.0);
    };

    tap(&mut rt, "nav-catalog");
    finish(&mut rt, 1, "Spotify Home", true);
    tap(&mut rt, "catalog-feed-item-0-0");
    let selected = rt.state.catalog.selected.clone();
    rt.state.catalog.input = rune::TextEdit::new("Golden");
    rt.invalidate();
    rt.frame(0.0);
    tap(&mut rt, "catalog-submit");
    finish(&mut rt, 2, "Search results", false);
    assert!(rt.find("catalog-results").is_some());
    tap(&mut rt, "catalog-back");
    assert!(rt.find("catalog-feed-item-0-0").is_some());
    assert_eq!(rt.state.catalog.selected, selected);
    assert!(!rt.state.catalog.busy());
}

#[test]
fn catalog_home_feed_scrolls_sideways_and_sends_selected_tracks_to_downloads() {
    let mut rt = runtime(fixtures::catalog_feed);
    let viewport = rt.presented("catalog-shelf-0").unwrap().0;
    let card = "catalog-feed-item-0-0";
    let first = rt.presented(card).unwrap().0;
    assert!(rt.find("catalog-feed").is_some() && rt.find("catalog-results").is_none());
    assert!(rt.presented("catalog-shelf-1").unwrap().0[1] > viewport[1] + viewport[3]);
    assert!(rt.presented("catalog-feed-item-0-8").unwrap().0[0] > viewport[0] + viewport[2]);

    tap(&mut rt, card);
    assert!(rt.state.catalog.selected.contains("https://www.deezer.com/track/3412534581"));
    tap(&mut rt, "catalog-shelf-0-next");
    for _ in 0..28 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.presented(card).unwrap().0[0] < first[0] - 100.0);
    tap(&mut rt, "catalog-shelf-0-prev");
    for _ in 0..28 {
        rt.frame(1.0 / 60.0);
    }
    assert!((rt.presented(card).unwrap().0[0] - first[0]).abs() < 1.0);

    tap(&mut rt, "catalog-use");
    assert_eq!(rt.state.page, Page::Downloads);
    assert!(rt.state.url.text.contains("https://www.deezer.com/track/3412534581"));
}

#[test]
fn catalog_selection_prepares_tracks_without_enqueuing_a_collection() {
    let mut rt = runtime(fixtures::catalog_link);
    tap(&mut rt, "download");
    assert_eq!(rt.state.page, Page::Catalog);
    assert!(rt.state.jobs.is_empty());
    assert!(rt.state.url.text.is_empty());

    let mut rt = runtime(fixtures::catalog_results);
    assert!(rt.find("catalog-item-1").is_some());
    assert!(rt.find("catalog-artwork-0").is_some() && rt.find("catalog-artwork-2").is_some());
    tap(&mut rt, "catalog-item-0");
    tap(&mut rt, "catalog-use");
    assert_eq!(rt.state.page, Page::Downloads);
    assert_eq!(rt.state.url.text, "https://www.deezer.com/track/3412534581");
    assert!(rt.state.jobs.is_empty());
    tap(&mut rt, "nav-catalog");
    tap(&mut rt, "catalog-provider-spotify-web");
    assert!(rt.state.catalog.result.is_none() && rt.state.catalog.selected.is_empty());
}

#[test]
fn catalog_scrollbar_reaches_the_centered_load_more_button() {
    let mut rt = runtime_at(fixtures::catalog_overflow, (1280.0, 720.0));
    rt.set_system_scroll_bars(rune::ScrollBars::Always);
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    let ([bar_x, bar_y, bar_w, bar_h], opacity) = rt.presented("thumb").unwrap();
    assert!(bar_w > 0.0 && bar_h > 0.0 && opacity > 0.5);
    let ([controls_x, _, controls_w, _], _) = rt.presented("catalog-controls").unwrap();
    assert!(bar_x >= controls_x + controls_w);

    let (x, y) = (bar_x + bar_w / 2.0, bar_y + bar_h / 2.0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_move(x, 690.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(x, 690.0);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.scroll_at_bottom("catalog-results"), Some(true));

    let ([more_x, _, more_w, _], _) = rt.presented("catalog-more").unwrap();
    assert!(more_w < controls_w / 4.0);
    assert!((more_x + more_w / 2.0 - (controls_x + controls_w / 2.0)).abs() < 1.0);
    tap(&mut rt, "catalog-item-11");
    assert!(rt.state.catalog.selected.contains("https://www.deezer.com/track/12"));
    assert!(rt.find("catalog-more").is_some());
}

#[test]
fn catalog_clear_search_has_padding_and_refocuses_the_empty_field() {
    let mut rt = runtime_at(fixtures::catalog_results, crate::MIN_WINDOW_SIZE);
    assert_clear_button_inset(&rt, "catalog-input", "catalog-clear-search");

    tap(&mut rt, "catalog-clear-search");
    assert!(rt.state.catalog.input.text.is_empty());
    assert!(rt.state.catalog.input.focused);
    assert!(rt.find("catalog-clear-search").is_none());
    assert!(rt.find("catalog-results").is_some());
}

#[test]
fn library_clear_search_refocuses_the_field_and_shows_all_entries() {
    let mut rt = runtime_at(fixtures::library_search, crate::MIN_WINDOW_SIZE);
    assert_eq!(rt.state.filtered_history().len(), 1);
    assert_clear_button_inset(&rt, "search", "library-clear-search");

    tap(&mut rt, "library-clear-search");
    assert!(rt.state.search.text.is_empty() && rt.state.search.focused);
    assert!(rt.find("library-clear-search").is_none());
    assert_eq!(rt.state.filtered_history().len(), rt.state.history.len());
}

#[test]
fn downloads_clear_links_refocuses_the_field_and_resets_the_batch_draft() {
    let mut rt = runtime_at(fixtures::downloads_batch_input, crate::MIN_WINDOW_SIZE);
    assert_eq!(rt.state.batch_service().map(|service| service.name), Some("Tidal"));
    assert_clear_button_inset(&rt, "url", "downloads-clear-links");
    let ([badge_x, _, badge_width, _], _) = rt.presented("batch-summary").unwrap();
    let ([clear_x, _, _, _], _) = rt.presented("downloads-clear-links").unwrap();
    assert!(clear_x - badge_x - badge_width >= 6.0);

    tap(&mut rt, "downloads-clear-links");
    assert!(rt.state.url.text.is_empty() && rt.state.url.focused);
    assert!(rt.state.batch_destination.is_none());
    assert!(rt.find("downloads-clear-links").is_none() && rt.find("batch-summary").is_none());
}

fn assert_clear_button_inset(rt: &Runtime<App>, field: &str, button: &str) {
    let ([field_x, _, field_width, _], _) = rt.presented(field).unwrap();
    let ([clear_x, _, clear_width, _], _) = rt.presented(button).unwrap();
    assert!(field_x + field_width - clear_x - clear_width >= 6.0);
}

#[test]
fn catalog_provider_selection_is_single_choice_and_supports_arrow_keys() {
    let mut rt = runtime(fixtures::catalog_results);
    tap(&mut rt, "catalog-provider-spotify-web");
    assert_eq!(rt.state.catalog.provider.as_deref(), Some("spotify-web"));

    rt.key(rune::KeyEvent { key: rune::Key::Right, mods: rune::Mods::default() });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.catalog.provider.as_deref(), Some("tidal-web"));

    let tree = rt.accessibility_json();
    fn checked_providers(node: &serde_json::Value) -> usize {
        let checked = node["key"].as_str().is_some_and(|key| key.starts_with("catalog-provider-"))
            && node["states"].as_array().is_some_and(|states| states.iter().any(|state| state == "checked"));
        usize::from(checked) + node["children"].as_array().into_iter().flatten().map(checked_providers).sum::<usize>()
    }
    assert_eq!(checked_providers(&tree), 1);
}

#[test]
fn catalog_reports_when_no_installed_extension_supports_a_link() {
    let mut rt = runtime(|s| {
        fixtures::catalog_missing_extension(s);
        s.catalog.error = None;
    });
    tap(&mut rt, "catalog-submit");
    assert!(rt.elements().iter().any(|el| el.key.as_deref() == Some("catalog-error")
        && el.text.as_deref() == Some(crate::catalog::MISSING_CATALOG_EXTENSION)));
    assert!(rt.state.catalog.result.is_none(), "stale results clear when opening an unsupported URL");
    assert!(rt.find("catalog-open-extensions").is_some());
    tap(&mut rt, "catalog-open-extensions");
    assert_eq!(rt.state.page, Page::Extensions);
}

#[test]
fn fresh_downloads_hides_composer_and_extension_cards_omit_the_catalog_badge() {
    let fresh = runtime(fixtures::fresh);
    assert!(fresh.find("composer").is_none(), "fresh onboarding hides disabled composer");
    assert!(fresh.find("go-extensions").is_some());

    let mut opts = runtime(fixtures::extension_options);
    opts.state.installed.push(fixtures::installed("deezer-web"));
    opts.invalidate();
    opts.frame(0.0);
    tap(&mut opts, "ext-filter-metadata");
    assert!(opts.find("ext-deezer-web").is_some());
    assert!(!opts.elements().iter().any(|el| el.text.as_deref() == Some("Catalog") && el.path.contains("/ext-deezer-web/")));
    assert!(opts.find("catalog-badge-deezer-web").is_none());
    tap(&mut opts, "ext-filter-downloaders");
    let elements = opts.elements();
    let open_gear = elements.iter().find(|el| el.key.as_deref() == Some("configure-nereus")).unwrap();
    let closed_gear = elements.iter().find(|el| el.key.as_deref() == Some("configure-hermes")).unwrap();
    assert_ne!(open_gear.fill, closed_gear.fill, "expanded settings gear has an active fill");
}

#[test]
fn a_resolved_link_offers_the_services_it_was_found_on() {
    let mut rt = runtime(fixtures::choose);
    let id = rt.state.jobs[0].id;
    assert_eq!(rt.state.jobs[0].status, Status::Choosing);
    for i in 0..3 {
        assert!(rt.find(&format!("choose-{id}-{i}")).is_some(), "choice {i} is offered");
    }
    assert!(rt.find(&format!("choose-{id}-3")).is_none(), "only downloadable results are offered");
    assert!(rt.elements().iter().all(|el| !el.text.as_deref().is_some_and(|text| text.contains("Pandora"))));
    tap(&mut rt, &format!("choose-{id}-1"));
    let job = &rt.state.jobs[0];
    assert_eq!((job.status.clone(), job.service.map(|s| s.key)), (Status::Queued, Some("deezer")));
}

#[test]
fn the_queue_reports_embedding_separately_from_saving_the_lyrics_file() {
    let mut rt = runtime(fixtures::embedded_lyrics_queue);
    assert!(rt.find("lyrics-result-1").is_some());
    tap(&mut rt, "remove-1");
    assert!(rt.state.jobs.is_empty());
    assert!(runtime(fixtures::lookup_queue).find("lyrics-result-1").is_none());
}

#[test]
fn track_details_offer_manual_embedding_without_a_provider() {
    let mut rt = runtime(fixtures::library_local_lyrics);
    assert!(rt.find("lookup-0").is_none());
    tap(&mut rt, "embed-0-lrc");
    assert_eq!(rt.state.pending_writes.len(), 1);
    assert!(rt.state.jobs.is_empty());
    let file = rt.state.history[0].files[0].clone();
    rt.state.track_specs.get_mut(&file).unwrap().as_mut().unwrap().embedded_lyrics = true;
    rt.invalidate();
    rt.frame(0.0);
    assert!(rt.find("embed-0-lrc").is_none());
    assert!(rt.find("embedded-lyrics-0").is_some());
}

#[test]
fn library_inspector_missing_actions_and_catalog_in_library_badge_work() {
    let mut rt = runtime(|s| {
        fixtures::library(s);
        s.history[0].files = vec!["C:/Music/Present.flac".into()];
        s.history[1].files = vec!["C:/Music/Missing.flac".into()];
        s.library_files.insert("C:/Music/Present.flac".into(), crate::library::SidecarInfo {
            exists: true,
            sidecars: Vec::new(),
        });
        s.library_files.insert("C:/Music/Missing.flac".into(), crate::library::SidecarInfo {
            exists: false,
            sidecars: Vec::new(),
        });
    });
    assert!(rt.find("inspect-entry-0").is_some());
    tap(&mut rt, "inspect-entry-0");
    assert!(rt.find("track-inspector-0").is_some());
    assert!(rt.find("redownload-entry-1").is_some());
    assert!(rt.find("remove-missing").is_some());
    tap(&mut rt, "remove-missing");
    assert_eq!(rt.state.history.len(), 3);
    assert!(rt.state.undo.is_some());

    let mut cat = runtime(|s| {
        fixtures::catalog_results(s);
        s.history[0].url = "https://www.deezer.com/track/3412534581".into();
    });
    assert!(cat.find("catalog-in-library-0").is_some());
    assert!(cat.find("catalog-quick-0").is_some());
    tap(&mut cat, "catalog-quick-0");
    assert_eq!(cat.state.page, Page::Catalog, "quick queue keeps user in Catalog");
    assert_eq!(cat.state.jobs.len(), 1);
    assert_eq!(cat.state.jobs[0].url, "https://www.deezer.com/track/3412534581");
}

#[test]
fn catalog_saved_lists_history_and_missing_use_source_links_and_keep_order(){
    let mut rt=runtime_at(fixtures::catalog_collection,(1200.,820.));
    tap(&mut rt,"later-3");
    tap(&mut rt,"catalog-saved");
    assert_eq!(rt.state.settings.saved.later.len(),2);
    tap(&mut rt,"saved-remove-0");
    assert_eq!(rt.state.settings.saved.later[0].title,"Soda Pop · HUNTR/X");
    tap(&mut rt,"later-all");
    assert_eq!(rt.state.url.text,"https://www.deezer.com/track/102");
    let mut rt=runtime_at(fixtures::catalog_collection,(1200.,820.));
    tap(&mut rt,"catalog-save-list");
    assert_eq!(rt.state.settings.saved.collections[0].tracks.len(),4);
    rt.state.settings.saved.collections[0].tracks.pop();
    rt.state.collect_catalog(crate::catalog::shelf::Action::Sync);
    assert_eq!(rt.state.catalog.selected.len(),1);
    assert_eq!(rt.state.catalog.shelf.updates.as_deref(),Some("1 new track since the last sync"));
    rt.invalidate();for _ in 0..36{rt.frame(1./60.);}
    tap(&mut rt,"catalog-missing");
    assert_eq!(rt.state.page,Page::Downloads);
    assert_eq!(rt.state.url.text,"https://www.deezer.com/track/100 https://www.deezer.com/track/102");
    let mut rt=runtime(fixtures::catalog_saved);
    tap(&mut rt,"saved-tabs/segment2");
    tap(&mut rt,"recent-0");
    assert_eq!(rt.state.catalog.input.text,"Golden");
    assert_eq!(rt.state.settings.saved.searches.len(),1);
}

#[test]
fn edit_multiple_flacs_and_extract_the_selected_artwork(){
    use std::fs;
    let dir=tempfile::tempdir().unwrap();
    let mut rt=runtime_at(|s|{fixtures::library(s);s.history.truncate(2);},(1200.,860.));
    rt.state.paths.root=dir.path().into();
    for (i,track) in rt.state.history.iter_mut().enumerate(){
        let path=dir.path().join(format!("track{i}.flac"));
        fs::write(&path,include_bytes!("../../fixtures/flac-checker-test.flac")).unwrap();
        track.files=vec![path.to_string_lossy().into_owned()];
    }
    rt.invalidate();rt.frame(0.);
    tap(&mut rt,"library-select-toggle");
    tap(&mut rt,"library-select-visible");
    tap(&mut rt,"edit-selected");
    assert_eq!(rt.state.editor.files.len(),2);
    tap(&mut rt,"edit-field-2");
    rt.state.editor.draft[2]=rune::TextEdit::new("Updated Album");
    tap(&mut rt,"editor-tabs/segment1");
    let art=dir.path().join("new.png");
    fs::write(&art,crate::LOGO).unwrap();
    tap(&mut rt,"choose-art");
    rt.resolve_file_dialog(Some(art)).unwrap();rt.frame(0.);
    tap(&mut rt,"extract-art");
    let copy=dir.path().join("copy.png");
    rt.resolve_file_dialog(Some(copy.clone())).unwrap();rt.frame(0.);
    assert_eq!(fs::read(copy).unwrap(),crate::LOGO);
    tap(&mut rt,"save-editor");
    for track in &rt.state.history {
        let path=track.flac_file().unwrap();
        let tag=metaflac::Tag::read_from_path(path).unwrap();
        assert_eq!(tag.get_vorbis("ALBUM").unwrap().next(),Some("Updated Album"));
        assert_eq!(tag.pictures().next().unwrap().data,crate::LOGO);
        crate::flac_checker::verify_complete(std::path::Path::new(path)).unwrap();
    }
    let mut rt=runtime(fixtures::gain_editor);
    tap(&mut rt,"album-gain");
    assert!(!rt.state.editor.album_gain);
    tap(&mut rt,"close-editor");
    assert!(rt.state.editor.files.is_empty());
}

#[test]
fn playback_controls_seek_change_volume_and_survive_navigation(){
    let mut rt=runtime(fixtures::mini_player);
    tap(&mut rt,"transport-toggle");
    assert!(!rt.state.player.as_ref().unwrap().playing);
    tap(&mut rt,"player-seek");
    assert!(rt.state.player.as_ref().unwrap().position>70.);
    tap(&mut rt,"player-volume");
    assert!(rt.state.volume<0.65);
    tap(&mut rt,"transport-next");
    assert_eq!(rt.state.player.as_ref().unwrap().file,rt.state.history[3].files[0]);
    tap(&mut rt,"nav-settings");
    tap(&mut rt,"close-player");
    assert!(rt.state.player.is_none());
}

#[test]
fn export_catalog_preserves_track_order_across_aliases_and_filters_missing_files(){
    let dir=tempfile::tempdir().unwrap();
    let mut rt=runtime(fixtures::catalog_collection);
    let urls:Vec<_>=rt.state.catalog.result.as_ref().unwrap().items.iter().map(|i|i.url.clone()).collect();
    for (i,e) in rt.state.history.iter_mut().enumerate(){
        let file=dir.path().join(format!("{i}.flac"));
        if i!=2 {std::fs::write(&file,b"fLaC").unwrap();}
        e.files=vec![file.to_string_lossy().into_owned()];
        e.url=format!("{}?utm_source=link",urls[3-i]);
        e.source_url.clear();
    }
    rt.invalidate();
    for _ in 0..36 {rt.frame(1./60.);}
    tap(&mut rt,"catalog-export");
    let file=dir.path().join("tracks.m3u8");
    rt.resolve_file_dialog(Some(file.clone())).unwrap();rt.frame(0.);
    let list=std::fs::read_to_string(file).unwrap();
    assert_eq!(list.lines().filter(|l|!l.starts_with('#')).collect::<Vec<_>>(),["3.flac","1.flac","0.flac"]);
}

#[test]
fn upgrade_requests_are_strict_and_leave_the_original_alone(){
    let mut rt=runtime(fixtures::library_hires);
    let old=rt.state.history[0].clone();
    rt.state.settings.options.insert("nereus/fallback".into(),"cd".into());
    tap(&mut rt,"try-hires-0-nereus");
    assert_eq!(rt.state.history[0],old);
    let job=&rt.state.jobs[0];
    assert_eq!(job.control.quality,Some(crate::extensions::AudioQuality::Hires));
    assert!(!job.control.allow_lower_quality);
    assert_eq!(job.option_values["quality"],"hires");
    assert_eq!(job.option_values["fallback"],"off");
}

#[test]
fn upgrading_requires_an_explicit_decision() {
    let mut rt=runtime_at(fixtures::library_upgrade,(1180.,900.));
    tap(&mut rt,"cancel-upgrade");
    assert!(rt.state.browse.upgrade.is_none());
    assert_eq!(rt.state.history[0].audio.bits,16);
    for _ in 0..36{rt.frame(1./60.);}
    tap(&mut rt,"upgrade-0-3");
    assert!(rt.find("confirm-upgrade").is_some());
    assert_eq!(rt.state.browse.upgrade.as_ref().unwrap().source,rt.state.history[3].files[0]);
}

#[test]
fn track_details_put_actions_above_the_spec_table() {
    let mut rt = runtime_at(fixtures::library_upgrade, (1180., 900.));
    rt.state.browse.upgrade = None;
    rt.frame(1.0 / 60.0);
    let (_, actions) = rt.find("favorite-0").unwrap();
    let elements = rt.elements();
    let top = |label: &str| elements.iter().find(|e| e.text.as_deref() == Some(label)).unwrap_or_else(|| panic!("{label}")).rect[1];
    assert!(actions < top("File") && actions < top("Album Progress"));
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("3/14 tracks")), "album progress is a spec row");

    let rt = runtime(fixtures::library_local_lyrics);
    let (_, embed) = rt.find("embed-0-lrc").unwrap();
    let (_, favorite) = rt.find("favorite-0").unwrap();
    let elements = rt.elements();
    let lyrics = elements.iter().find(|e| e.text.as_deref() == Some("Separate LRC file")).expect("lyrics is a text row");
    assert!((embed - favorite).abs() < 1.0 && embed < lyrics.rect[1], "embed sits in the action toolbar");
}

#[test]
fn library_groups_favorites_grid_duplicates_and_resolution_filters() {
    let mut rt=runtime_at(fixtures::library_albums,(1180.,900.));
    assert!(rt.elements().iter().any(|e|e.text.as_deref().is_some_and(|v|v.contains("3/14 tracks"))));
    tap(&mut rt,"library-duplicates");
    assert_eq!(rt.state.filtered_history().len(),2);
    tap(&mut rt,"bits-24");
    assert_eq!(rt.state.filtered_history().len(),1);
    tap(&mut rt,"library-reset-view");
    tap(&mut rt,"rate-44100");
    assert_eq!(rt.state.filtered_history().len(),3);
    tap(&mut rt,"library-reset-view");
    tap(&mut rt,"library-group/segment2");
    tap(&mut rt,"library-display/segment1");
    assert!(rt.state.browse.grid);
    tap(&mut rt,"grid-track-0");
    for _ in 0..40 {rt.frame(1./60.);}
    tap(&mut rt,"favorite-0");
    tap(&mut rt,"library-favorites");
    assert_eq!(rt.state.filtered_history().len(),1);
}

#[test]
fn scan_relink_and_export_a_local_playlist() {
    use std::{fs, io::Write};
    let root = tempfile::tempdir().unwrap();
    let album = root.path().join("Album");
    fs::create_dir(&album).unwrap();
    for (number, name) in [("2", "Second"), ("1", "Étoile")] {
        let mut tag = metaflac::Tag::new();
        tag.push_block(metaflac::Block::StreamInfo(metaflac::block::StreamInfo {
            sample_rate: 44100, bits_per_sample: 16, num_channels: 2, md5: vec![0;16],
            ..Default::default()
        }));
        tag.set_vorbis("TITLE",vec![name]);
        tag.set_vorbis("TRACKNUMBER",vec![number]);
        let mut file = fs::File::create(album.join(format!("{name}.flac"))).unwrap();
        tag.write_to(&mut file).unwrap();
        file.write_all(b"frames").unwrap();
    }
    fs::write(album.join("invalid.flac"), b"invalid").unwrap();
    let mut rt = runtime(|s| {fixtures::library(s); s.history.clear();});
    rt.state.paths.root = root.path().into();
    for _ in 0..2 {
        tap(&mut rt, "scan-folder");
        assert_eq!(rt.file_dialog().unwrap().0, rune::FileDialogKind::Folder);
        rt.resolve_file_dialog(Some(root.path().into())).unwrap();
        for _ in 0..48 { rt.frame(1.0 / 60.0); }
        assert_eq!(rt.state.history.len(),2);
        assert_eq!(rt.state.history[0].title,"Étoile");
        assert_eq!(rt.state.history[0].audio.bits,16);
    }
    let from = album.join("Étoile.flac");
    let to = album.join("#Moved.flac");
    fs::rename(&from,&to).unwrap();
    rt.state.library_files = crate::library::inspect_files(&[from.to_string_lossy().into_owned()]);
    rt.invalidate();
    for _ in 0..36 {rt.frame(1.0/60.0);}
    tap(&mut rt, "locate-entry-0");
    rt.resolve_file_dialog(Some(to.clone())).unwrap();
    for _ in 0..48 { rt.frame(1.0 / 60.0); }
    assert_eq!(rt.state.history[0].flac_file(),to.to_str());
    let playlist = album.join("test.m3u8");
    tap(&mut rt,"library-export");
    rt.resolve_file_dialog(Some(playlist.clone())).unwrap();
    rt.frame(1.0/60.0);
    let text = fs::read_to_string(playlist).unwrap();
    assert!(text.starts_with("#EXTM3U\n"));
    assert!(text.contains("Étoile\n./#Moved.flac\n"));
    assert!(text.ends_with("Second.flac\n"));
}

#[test]
fn library_batch_selection_status_filters_and_export_work() {
    let dir = tempfile::tempdir().unwrap();
    let mut rt = runtime(fixtures::library_batch);
    assert_eq!(rt.state.library_selected.len(), 2);
    assert!(rt.find("library-batch-bar").is_some());
    assert!(rt.find("library-status-lyrics").is_some());
    assert!(rt.find("library-status-missing").is_some());

    // Filter to Has Lyrics shows only the track with an .lrc sidecar.
    tap(&mut rt, "library-status-lyrics");
    assert_eq!(rt.state.filtered_history().len(), 1);
    tap(&mut rt, "library-status-missing");
    assert_eq!(rt.state.filtered_history().len(), 1);
    tap(&mut rt, "library-status-all");
    assert_eq!(rt.state.filtered_history().len(), 4);

    // Export saves selected tracks via the Save dialog.
    let export_path = dir.path().join("selected.csv");
    tap(&mut rt, "library-export");
    assert_eq!(rt.file_dialog().unwrap().0, rune::FileDialogKind::Save);
    rt.resolve_file_dialog(Some(export_path.clone())).unwrap();
    rt.frame(1.0 / 60.0);
    assert!(export_path.is_file());
    assert!(rt.state.info.as_ref().is_some_and(|n| n.message.contains("Exported 2 tracks")));

    // Batch lookup queues all selected non-missing FLACs and switches to Downloads.
    tap(&mut rt, "library-batch-lookup");
    assert!(rt.find("batch-lookup-lrclib").is_some());
    tap(&mut rt, "batch-lookup-lrclib");
    assert_eq!(rt.state.page, Page::Downloads);
    assert_eq!(rt.state.jobs.len(), 2);
    assert!(!rt.state.library_select_mode);

    // Batch remove supports Undo.
    let mut rt2 = runtime(fixtures::library_batch);
    tap(&mut rt2, "library-batch-remove");
    assert_eq!(rt2.state.history.len(), 2);
    assert!(rt2.state.undo.is_some());
    rt2.state.undo_last();
    assert_eq!(rt2.state.history.len(), 4);
}


#[test]
fn manual_batch_override_and_ambiguous_choices_require_explicit_user_actions() {
    let mut rt=runtime(fixtures::downloads_batch_policy);
    assert!(rt.find("batch-service-saved").is_some());
    tap(&mut rt,"batch-service-manual");
    assert!(rt.state.batch_is_manual());
    tap(&mut rt,"download");
    assert_eq!(rt.state.jobs.len(),2);
    assert!(rt.state.jobs.iter().all(|job|job.control.destinations.is_empty()));
    let mut choice=runtime(fixtures::choose_ambiguous);
    assert!(choice.elements().iter().any(|el|el.text.as_deref().is_some_and(|text|text.contains("conflicting recordings"))));
    tap(&mut choice,"choose-1-0");
    assert_eq!(choice.state.jobs[0].status,Status::Queued);
}

#[test]
fn completed_audio_recovery_changes_destination_without_requesting_a_transfer() {
    let mut rt=runtime(fixtures::queue_save_recovery);
    let recovery=rt.state.jobs[0].control.recovery.as_ref().unwrap().files.clone();
    tap(&mut rt,"save-current-1");
    assert_eq!(rt.state.jobs[0].output,rt.state.settings.output);
    assert_eq!(rt.state.jobs[0].control.recovery.as_ref().unwrap().files,recovery);
    assert!(matches!(rt.state.jobs[0].status,Status::Failed(_)),"fixtures have no process runner");
    tap(&mut rt,"restart-transfer-1");
    assert!(rt.state.jobs[0].control.recovery.is_none());
    assert_eq!(rt.state.jobs[0].status,Status::Queued);
}
