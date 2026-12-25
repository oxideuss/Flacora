//! The Downloads page and its queue.

use super::support::*;
use crate::app::{App, ConfirmAction, Msg, Page, QueueFilter, RESOLVER_KEY};
use crate::fixtures;
use crate::jobs::Status;
use crate::runner::{JobEvent, JobHandle};
use cpui::{FrameOutput, Key, Rect, Shortcut};
use cpui_test::{Harness, Role};
use std::time::{Duration, Instant};

const TIDAL: &str = "https://tidal.com/track/441821360";
const SPOTIFY: &str = "https://open.spotify.com/track/1CPZ5BxNNd0n0nF4Orb9JS";
/// The smallest window.
const SMALLEST: (f32, f32) = crate::ui::theme::MIN_WINDOW;

/// Clicks the widget keyed `key` and returns the click's frame. Unlike [`click_key`] no time
/// passes, so a toast it brings is still there.
fn press(harness: &mut Harness<App>, key: &str) -> FrameOutput {
    let at = key_center(harness, key);
    let output = harness.click_at(at);
    harness.frame();
    output
}

/// Replaces the text of the link box, as a user does.
fn type_links(harness: &mut Harness<App>, links: &str) {
    click_key(harness, "url");
    harness.shortcut(Shortcut::command('a'));
    harness.type_text(links);
    harness.frame();
}

/// Whether the last frame has exactly `text` within `rect`.
fn within(harness: &Harness<App>, rect: Rect, text: &str) -> bool {
    harness.all(Role::Label).iter().any(|label| {
        let (x, y) = label.center();
        label.name() == Some(text) && rect.contains(x, y)
    })
}

fn has_button(harness: &Harness<App>, name: &str) -> bool {
    harness.all(Role::Button).iter().any(|button| button.name() == Some(name))
}

/// Clicks the button `name` of the open dialog, which comes after those of the page.
fn answer(harness: &mut Harness<App>, name: &str) {
    harness.advance(Duration::from_millis(500));
    let at = harness.all(Role::Button).iter().rfind(|button| button.name() == Some(name)).expect(name).center();
    harness.click_at(at);
    harness.advance(Duration::from_millis(500));
}

fn job_ids(harness: &Harness<App>) -> Vec<u64> {
    harness.app.jobs.iter().map(|job| job.id).collect()
}

/// Sends a line of an extension's output to job `id`.
fn report(harness: &mut Harness<App>, id: u64, line: &str) {
    harness.app.apply(Msg::Job(id, JobEvent::Line(line.into())));
    harness.frame();
}

/// The queue's only progress bar and how full it says it is; spinners have the same role.
fn progress(harness: &Harness<App>) -> (Rect, Option<f64>) {
    let bars: Vec<_> = harness.all(Role::ProgressIndicator).into_iter().filter(|bar| bar.rect().w > 100.0).collect();
    assert_eq!(bars.len(), 1, "one job is running");
    (bars[0].rect(), bars[0].node.numeric_value())
}

/// Lets background work run, with a data folder of its own that goes when the result is dropped.
fn connect(harness: &mut Harness<App>) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    harness.app.paths.root = home.path().into();
    harness.app.link = Some(crate::app::Link::new(std::sync::Arc::new(|| {})));
    home
}

/// Waits until background work brings an error or a warning, and returns it.
fn notice(harness: &mut Harness<App>) -> String {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        harness.frame();
        if let Some(notice) = harness.app.notice.take() {
            return notice.message;
        }
        assert!(Instant::now() < deadline, "no notice came");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn shows_percent(harness: &Harness<App>) -> bool {
    harness.all(Role::Label).iter().any(|label| label.name().is_some_and(|name| name.ends_with('%')))
}

/// Asserts that the widgets keyed `keys` lie inside the page of a window of `size` and apart from
/// each other.
fn assert_apart(harness: &mut Harness<App>, size: (f32, f32), keys: &[String]) {
    use crate::ui::theme::{ISLAND_GAP, SIDEBAR};
    let rects: Vec<(&String, Rect)> = keys.iter().map(|key| (key, key_rect(harness, key))).collect();
    for (i, (key, a)) in rects.iter().enumerate() {
        assert!(a.x >= SIDEBAR + ISLAND_GAP && a.x + a.w <= size.0 - ISLAND_GAP, "{key} is cut off: {a:?}");
        for (other, b) in &rects[i + 1..] {
            let overlap = a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
            assert!(!overlap, "{key} {a:?} covers {other} {b:?}");
        }
    }
}

// ------------------------------------------------------------------ link box

#[test]
fn a_spotify_link_goes_through_the_resolver() {
    let mut harness = harness(fixtures::home);
    assert!(!has_key(&mut harness, "download"), "nothing to download yet");
    type_links(&mut harness, SPOTIFY);
    assert!(shows(&harness, "Odesli"), "the route names the resolver");
    assert!(!has_key(&mut harness, "resolver-pick/segment0"), "one resolver leaves nothing to pick");
    click_key(&mut harness, "download");
    let queued = |harness: &Harness<App>| harness.app.jobs.iter().map(|job| (job.extension.manifest.id.clone(), job.url.clone())).collect::<Vec<_>>();
    assert_eq!(queued(&harness), [("odesli".to_owned(), SPOTIFY.to_owned())]);
    assert!(harness.app.url.text.is_empty(), "the box is free for the next link");

    // Enter does the same as the button.
    let next = "https://open.spotify.com/track/3CPFHaVEHkkH26hAEPgMMp";
    type_links(&mut harness, next);
    harness.key(Key::Enter);
    assert_eq!(queued(&harness)[1..], [("odesli".to_owned(), next.to_owned())]);
}

#[test]
fn with_two_resolvers_the_composer_lets_you_pick_one() {
    let mut harness = harness(fixtures::resolvers);
    for (segment, name) in [(0, "Odesli"), (1, "Squigly")] {
        let rect = key_rect(&mut harness, &format!("resolver-pick/segment{segment}"));
        assert!(within(&harness, rect, name), "{name}");
    }
    click_key(&mut harness, "resolver-pick/segment1");
    assert_eq!(harness.app.settings.preferred.get(RESOLVER_KEY).map(String::as_str), Some("squigly"));
    click_key(&mut harness, "download");
    assert_eq!(harness.app.jobs.last().map(|job| job.extension.manifest.id.as_str()), Some("squigly"));
}

#[test]
fn a_link_without_an_installed_extension_opens_the_install_controls() {
    let mut harness = harness(fixtures::missing);
    assert!(shows(&harness, "No Extension for open.spotify.com"));
    assert!(!has_key(&mut harness, "download"), "the link cannot be queued");
    assert!(!has_key(&mut harness, "install-odesli"), "no extension is offered by name");
    click_key(&mut harness, "open-extensions");
    assert_eq!(harness.app.page, Page::Extensions);
    key_rect(&mut harness, "install-extension");
}

#[test]
fn picking_an_extension_is_remembered_for_the_service() {
    let mut harness = harness(fixtures::queue);
    assert_eq!(harness.app.selected().unwrap().manifest.id, "apollo");
    assert!(!has_key(&mut harness, "option-quality/segment0"), "Apollo has no quality option");
    click_key(&mut harness, "extension-pick/segment1");
    assert_eq!(harness.app.settings.preferred.get("tidal").map(String::as_str), Some("nereus"));
    assert!(has_key(&mut harness, "option-quality/segment1"), "Nereus shows its quality option");
    assert!(shows(&harness, "Hi-Res 24-bit"));

    // Links of other services keep their extension; the next Tidal link takes the pick.
    type_links(&mut harness, "https://www.deezer.com/track/2");
    assert_eq!(harness.app.selected().unwrap().manifest.id, "apollo");
    type_links(&mut harness, "https://tidal.com/track/2");
    assert!(has_key(&mut harness, "option-quality/segment1"));
    click_key(&mut harness, "download");
    assert_eq!(harness.app.jobs.last().unwrap().extension.manifest.id, "nereus");
}

#[test]
fn demeter_can_be_chosen_for_qobuz_and_queues_the_selected_quality() {
    use crate::extensions::{AudioQuality, Fill, command_args};
    fn preferring_hera(s: &mut App) {
        fixtures::qobuz_downloaders(s);
        s.settings.preferred.insert("qobuz".into(), "hera".into());
    }
    for (index, value, quality) in [(0, "best", AudioQuality::Best), (1, "cd", AudioQuality::Cd), (2, "hires", AudioQuality::Hires)] {
        let mut harness = harness_at(preferring_hera, SMALLEST);
        assert_eq!(harness.app.selected().unwrap().manifest.id, "hera");
        let position = harness.app.candidates().iter().position(|item| item.manifest.id == "demeter").unwrap();
        click_key(&mut harness, &format!("extension-pick/segment{position}"));
        assert_eq!(harness.app.settings.preferred["qobuz"], "demeter");

        // Six extensions and their options all fit the smallest window.
        let picks = (0..6).map(|i| format!("extension-pick/segment{i}"));
        let options = (0..3).map(|i| format!("option-quality/segment{i}"));
        let others = ["queue-options", "destination", "url", "download"].map(str::to_owned);
        let keys: Vec<String> = picks.chain(options).chain(others).collect();
        assert_apart(&mut harness, SMALLEST, &keys);

        // The best quality is the default.
        if index != 0 {
            click_key(&mut harness, &format!("option-quality/segment{index}"));
        }
        click_key(&mut harness, "download");
        let job = &harness.app.jobs[0];
        assert_eq!(job.extension.manifest.id, "demeter");
        assert_eq!(job.control.quality, Some(quality));
        let fill = Fill { url: &job.url, file: "", output: "out", data: "", browser: "" };
        assert_eq!(command_args(&job.extension.manifest, &fill, &job.picks), [job.url.as_str(), "--output", "out", "--quality", value]);
    }
}

#[test]
fn clearing_the_links_resets_the_batch_draft() {
    let mut harness = harness_at(fixtures::downloads_batch_input, SMALLEST);
    let links = harness.app.url.text.clone();
    assert_eq!(harness.app.batch_service().map(|service| service.name), Some("Tidal"));
    // The count, Clear and Download follow the field without covering each other.
    let badge = harness.get(Role::Label, "2 Links").rect();
    let [field, clear, download] = ["url", "downloads-clear-links", "download"].map(|key| key_rect(&mut harness, key));
    let row = [field, badge, clear, download];
    assert!(row.windows(2).all(|pair| pair[0].x + pair[0].w <= pair[1].x), "{row:?}");
    assert_apart(&mut harness, SMALLEST, &["url".to_owned(), "downloads-clear-links".into(), "download".into()]);

    click_key(&mut harness, "downloads-clear-links");
    assert!(harness.app.url.text.is_empty());
    assert!(harness.app.batch_destination.is_none());
    assert!(!has_key(&mut harness, "downloads-clear-links") && !shows(&harness, "2 Links"));
    // The same links start without the old choice.
    type_links(&mut harness, &links);
    assert_eq!(harness.app.url.text, links);
    assert!(shows(&harness, "2 Links") && harness.app.batch_service().is_none());
}

#[test]
fn clearing_the_links_keeps_the_keyboard_in_the_link_box() {
    let mut harness = harness(fixtures::downloads_batch_input);
    click_key(&mut harness, "downloads-clear-links");
    assert!(harness.app.url.text.is_empty());
    assert!(harness.app.url.focused, "the next link can be typed or pasted at once");
    harness.type_text(TIDAL);
    harness.frame();
    assert_eq!(harness.app.url.text, TIDAL);
}

#[test]
fn a_fresh_app_leads_to_the_extensions_instead_of_the_link_box() {
    let mut harness = harness(fixtures::fresh);
    assert!(!has_key(&mut harness, "url") && !has_key(&mut harness, "destination"), "no link box that could not download");
    assert!(shows(&harness, "Install an Extension to Start"));
    click_key(&mut harness, "go-extensions");
    assert_eq!(harness.app.page, Page::Extensions);
    key_rect(&mut harness, "install-extension");
}

#[test]
fn an_extension_row_omits_the_catalog_and_marks_its_open_settings() {
    fn scene(s: &mut App) {
        fixtures::extension_options(s);
        s.installed.push(fixtures::installed("deezer-web"));
    }
    let mut harness = harness(scene);
    // The gear of the open settings is lit, the others are not.
    let corner = |harness: &mut Harness<App>, key: &str| {
        let rect = key_rect(harness, key);
        pixel(harness, (rect.x + 4.0, rect.y + rect.h / 2.0))
    };
    let (open, closed) = (corner(&mut harness, "configure-nereus"), corner(&mut harness, "configure-hermes"));
    assert!(open.abs_diff(closed) >= 12, "{open} {closed}");

    // Downloaders, resolvers, metadata.
    click_key(&mut harness, "extension-filters/segment2");
    let row = key_rect(&mut harness, "details-deezer-web");
    let page = Rect::new(crate::ui::theme::SIDEBAR + 2.0 * crate::ui::theme::ISLAND_GAP, row.y - 40.0, 1180.0, 100.0);
    assert!(within(&harness, page, "Deezer Web"));
    assert!(!within(&harness, page, "Catalog"));
}

// ------------------------------------------------------------------ batches and choices

#[test]
fn manual_batch_override_and_ambiguous_choices_require_explicit_user_actions() {
    // The saved policy applies to a batch until the user takes the choice back.
    let mut saved = harness(fixtures::downloads_batch_policy);
    assert!(shows(&saved, "After Resolving: Qobuz → Tidal"));
    click_key(&mut saved, "download");
    assert_eq!(saved.app.jobs.len(), 2);
    assert!(saved.app.jobs.iter().all(|job| job.control.destinations == ["qobuz", "tidal"]));

    let mut manual = harness(fixtures::downloads_batch_policy);
    key_rect(&mut manual, "batch-service-saved");
    click_key(&mut manual, "batch-service-manual");
    assert!(manual.app.batch_is_manual());
    assert!(!shows(&manual, "After Resolving"), "the saved policy no longer applies");
    click_key(&mut manual, "download");
    assert_eq!(manual.app.jobs.len(), 2);
    assert!(manual.app.jobs.iter().all(|job| job.control.destinations.is_empty()));

    let mut choice = harness(fixtures::choose_ambiguous);
    assert!(shows(&choice, "conflicting recordings"));
    assert_eq!(choice.app.jobs[0].status, Status::Choosing);
    click_key(&mut choice, "choose-1-0");
    assert_eq!(choice.app.jobs[0].status, Status::Queued);
}

#[test]
fn a_resolved_link_offers_the_services_it_was_found_on() {
    let mut harness = harness(fixtures::choose);
    let id = harness.app.jobs[0].id;
    assert_eq!(harness.app.jobs[0].status, Status::Choosing);
    assert!(shows(&harness, "Choose a Service"));
    for (i, (service, by)) in [("Tidal", "Apollo"), ("Deezer", "Apollo"), ("Amazon Music", "Hermes")].into_iter().enumerate() {
        let rect = key_rect(&mut harness, &format!("choose-{id}-{i}"));
        assert!(within(&harness, rect, service) && within(&harness, rect, by), "{service} from {by} is offered");
    }
    assert!(!has_key(&mut harness, &format!("choose-{id}-3")), "only downloadable results are offered");
    assert!(!shows(&harness, "Pandora"));

    click_key(&mut harness, &format!("choose-{id}-1"));
    let job = &harness.app.jobs[0];
    assert_eq!((&job.status, job.service.map(|service| service.key)), (&Status::Queued, Some("deezer")));
    assert_eq!(job.url, "https://www.deezer.com/track/3412534581");
    assert!(!has_key(&mut harness, &format!("choose-{id}-0")), "the choice is made");
    assert!(shows(&harness, "Waiting"));
}

#[test]
fn one_click_sends_every_waiting_track_to_a_service() {
    fn two_waiting(s: &mut App) {
        fixtures::choose(s);
        let id = fixtures::job(s, "odesli", "https://open.spotify.com/track/3CPFHaVEHkkH26hAEPgMMp", Status::Running);
        let links = r#"@flacora {"event":"links","links":{"Deezer":"https://www.deezer.com/track/2","Tidal":"https://tidal.com/track/2"}}"#;
        s.apply(Msg::Job(id, JobEvent::Line(links.into())));
        s.apply(Msg::Job(id, JobEvent::Exit(Ok(0))));
    }
    let mut single = harness(fixtures::choose);
    assert!(!has_key(&mut single, "choose-all-deezer"), "one track needs no choice for all");
    let mut harness = harness(two_waiting);
    assert!(shows(&harness, "Use for These Batches (2 Waiting):"));
    click_key(&mut harness, "choose-all-deezer");
    let urls: Vec<&str> = harness.app.jobs.iter().filter(|job| job.status == Status::Queued).map(|job| job.url.as_str()).collect();
    assert_eq!(urls, ["https://www.deezer.com/track/3412534581", "https://www.deezer.com/track/2"]);
    assert!(!has_key(&mut harness, "choose-all-deezer"));
}

#[test]
fn one_service_choice_routes_a_fifty_track_catalog_batch() {
    let mut harness = harness(fixtures::catalog_batch);
    click_key(&mut harness, "catalog-use");
    assert_eq!(harness.app.page, Page::Downloads);
    key_rect(&mut harness, "batch-service-manual");
    assert!(harness.app.batch_service().is_none(), "no service is picked for the user");
    assert!(shows(&harness, "50 Links") && has_button(&harness, "Download (50)"));
    harness.app.settings.preferred.insert("tidal".into(), "nereus".into());
    click_key(&mut harness, "batch-service-tidal");
    click_key(&mut harness, "download");
    assert_eq!(harness.app.jobs.len(), 50);
    assert!(harness.app.batch_destination.is_none(), "the draft choice was consumed");

    for id in 1..=50 {
        let job = &mut harness.app.jobs[(id - 1) as usize];
        assert_eq!(job.batch_service.map(|service| service.key), Some("tidal"));
        job.status = Status::Running;
        job.handle = Some(JobHandle::detached());
        let links = if id == 1 {
            r#"@flacora {"event":"links","links":{"Amazon Music":"https://music.amazon.com/tracks/B00GZKCOQM"}}"#
        } else {
            r#"@flacora {"event":"links","links":{"Amazon Music":"https://music.amazon.com/tracks/B00GZKCOQM","Tidal":"https://tidal.com/track/123"}}"#
        };
        harness.app.apply(Msg::Job(id, JobEvent::Line(links.into())));
        harness.app.apply(Msg::Job(id, JobEvent::Exit(Ok(0))));
    }
    harness.frame();

    let (fallback, queued) = harness.app.jobs.split_first().unwrap();
    assert_eq!(fallback.status, Status::Choosing);
    assert_eq!(fallback.choices.iter().map(|choice| choice.service.key).collect::<Vec<_>>(), ["amazon"]);
    assert!(queued.iter().all(|job| job.status == Status::Queued && job.extension.manifest.id == "nereus"
        && job.service.is_some_and(|service| service.key == "tidal")));
    assert!(shows(&harness, "49 Queued · 1 Need Attention"));
    assert!(shows(&harness, "Tidal is unavailable for this track. Choose a service."));
    click_key(&mut harness, "choose-1-0");
    assert_eq!(harness.app.jobs[0].service.map(|service| service.key), Some("amazon"));
    assert_eq!(harness.app.jobs[0].status, Status::Queued);
}

// ------------------------------------------------------------------ progress and rows

#[test]
fn download_progress_switches_between_reported_stages() {
    let mut harness = harness(fixtures::queue_indeterminate);
    assert!(shows(&harness, "Getting a Download Token"));
    assert_eq!(progress(&harness).1, None, "no length is known yet");
    assert!(!shows_percent(&harness));
    // The bar moves while it waits.
    let bar = progress(&harness).0;
    let pixels = |harness: &Harness<App>| (0..bar.w as usize).map(|x| pixel(harness, (bar.x + x as f32, bar.y + bar.h / 2.0))).collect::<Vec<_>>();
    let before = pixels(&harness);
    harness.advance(Duration::from_millis(400));
    assert_ne!(pixels(&harness), before);

    report(&mut harness, 1, r#"@flacora {"event":"progress","value":0.25}"#);
    harness.advance(Duration::from_millis(500));
    assert_eq!(progress(&harness).1, Some(0.25));
    assert!(shows(&harness, "25%"));
    let row = pixels(&harness);
    let at = |share: f32| row[(bar.w * share) as usize];
    assert!(at(0.05) == at(0.2) && at(0.3) == at(0.95) && at(0.2) != at(0.3), "a quarter of the bar is filled");

    report(&mut harness, 1, r#"@flacora {"event":"stage","text":"Writing tags"}"#);
    assert!(shows(&harness, "Writing Tags"));
    assert_eq!(progress(&harness).1, None, "a new stage starts without a length");
    assert!(!shows_percent(&harness));
}

#[test]
fn downloader_progress_uses_the_installed_name_and_keeps_its_actions() {
    let mut harness = harness(fixtures::downloader_names);
    assert!(shows(&harness, "Verifying with Hera"));
    assert!(!shows(&harness, "hera.example"));
    click_key(&mut harness, "log-1");
    assert!(shows(&harness, "Checking the stream") && has_key(&mut harness, "copy-log-1"));
    click_key(&mut harness, "log-1");
    assert!(!shows(&harness, "Checking the stream") && !has_key(&mut harness, "copy-log-1"));

    harness.app.jobs[0].status = Status::Failed("Hera could not prepare this track".into());
    harness.frame();
    assert!(shows(&harness, "Hera could not prepare this track"));
    click_key(&mut harness, "retry-1");
    assert_eq!(harness.app.jobs[0].status, Status::Queued);
}

#[test]
fn queue_rows_offer_the_actions_their_state_allows() {
    let mut harness = harness(fixtures::queue);
    let offers = |harness: &mut Harness<App>, id: u64| {
        let keys = keys(harness);
        ["cancel", "retry", "play", "reveal", "remove"]
            .into_iter()
            .filter(|action| keys.iter().any(|(key, _)| *key == format!("{action}-{id}")))
            .collect::<Vec<_>>()
    };
    assert_eq!(offers(&mut harness, 1), ["cancel"], "running");
    assert!(shows(&harness, "Downloading Audio") && shows(&harness, "62%"));
    assert_eq!(offers(&mut harness, 2), ["cancel"], "queued");
    assert_eq!(offers(&mut harness, 3), ["cancel"], "queued");
    assert_eq!(offers(&mut harness, 4), ["play", "reveal", "remove"], "done");
    assert_eq!(offers(&mut harness, 5), ["retry", "remove"], "failed");
    assert!(shows(&harness, "Error: FLAC is not available for this track"), "details open");

    click_key(&mut harness, "cancel-2");
    assert_eq!(harness.app.jobs[1].status, Status::Cancelled);
    assert_eq!(offers(&mut harness, 2), ["retry", "remove"], "cancelled");
    assert!(harness.find(Role::Label, "Cancelled").is_some(), "the row says so, not only its filter");

    click_key(&mut harness, "play-4");
    assert_eq!(harness.app.player.as_ref().map(|player| &player.file), harness.app.jobs[3].saved.first());
    // The file of the scene does not exist, so Show in Folder says so instead of opening a window.
    harness.app.queue_paused = true;
    let _home = connect(&mut harness);
    click_key(&mut harness, "reveal-4");
    assert_eq!(notice(&mut harness), format!("File not found: {}", harness.app.jobs[3].saved[0]));
    harness.app.link = None;

    click_key(&mut harness, "clear-completed");
    assert_eq!(job_ids(&harness), [1, 2, 3, 5], "only completed work is cleared");
}

#[test]
fn a_later_download_can_move_to_the_front_of_the_queue() {
    let mut harness = harness(fixtures::queue);
    assert!(!has_key(&mut harness, "move-top-2"), "the next download is already in front");
    click_key(&mut harness, "move-top-3");
    assert_eq!(job_ids(&harness), [1, 3, 2, 4, 5]);
    assert!(has_key(&mut harness, "move-top-2") && !has_key(&mut harness, "move-top-3"));
}

#[test]
fn unsuccessful_jobs_are_removed_after_a_question() {
    let mut harness = harness(fixtures::queue);
    click_key(&mut harness, "cancel-2");
    for (choice, left) in [("Keep Jobs", vec![1, 2, 3, 4, 5]), ("Remove Jobs", vec![1, 3, 4])] {
        click_key(&mut harness, "queue-more");
        click_key(&mut harness, "remove-unsuccessful");
        assert_eq!(harness.app.confirm_action, Some(ConfirmAction::ClearUnsuccessful));
        answer(&mut harness, choice);
        assert!(harness.app.confirm_action.is_none());
        assert_eq!(job_ids(&harness), left, "{choice}");
    }
}

#[test]
fn details_open_a_long_log_at_its_last_line() {
    let mut harness = harness_at(fixtures::queue_long_log, (1180.0, 1000.0));
    assert!(!has_key(&mut harness, "copy-log-5"), "details start closed");
    click_key(&mut harness, "log-5");
    assert!(harness.app.jobs[4].show_log);
    assert!(shows(&harness, "Log (41 Lines)"));
    // The lines scroll in a box under the header.
    let copy = key_rect(&mut harness, "copy-log-5");
    let log = Rect::new(copy.x - 700.0, copy.y + copy.h, 700.0 + copy.w, 180.0);
    let last = "Error: FLAC is not available for this track";
    let first = "CloakBrowser: 2% of 526 MB";
    assert!(within(&harness, log, last), "the log sticks to its last line");
    assert!(!within(&harness, log, first));

    // A line that arrives meanwhile comes into view, and the start can be scrolled to.
    harness.app.jobs[4].log.push("Another line".into());
    harness.frame();
    harness.frame();
    assert!(within(&harness, log, "Another line"));
    harness.scroll_at((log.x + log.w / 2.0, log.y + log.h / 2.0), 0.0, -5000.0);
    harness.advance(Duration::from_millis(500));
    assert!(within(&harness, log, first) && !within(&harness, log, last));
}

#[test]
fn the_download_error_banner_retries_the_failed_job() {
    let mut harness = harness(fixtures::queue);
    assert!(shows(&harness, "Download Failed"));
    let reason = "FLAC is not available for this track";
    assert!(harness.find(Role::Label, reason).is_some(), "the banner says why");
    click_key(&mut harness, "retry-5");
    assert_eq!(harness.app.jobs.iter().find(|job| job.id == 5).unwrap().status, Status::Queued);
    assert!(!shows(&harness, "Download Failed") && harness.find(Role::Label, reason).is_none());
}

#[test]
fn a_failed_download_is_announced_to_screen_readers() {
    let harness = harness(fixtures::queue);
    let alerts = harness.all(Role::Alert);
    let says = |text: &str| alerts.iter().any(|alert| [alert.node.label(), alert.node.value()].iter().flatten().any(|words| words.contains(text)));
    assert!(says("Download Failed"), "the banner has the alert role, as in the Rune GUI");
}

#[test]
fn waiting_retries_can_be_cancelled_without_restarting_when_the_timer_expires() {
    let mut harness = harness(fixtures::queue_retrying);
    key_rect(&mut harness, "queue-filter-retrying");
    let left = harness.all(Role::Label).iter().find_map(|label| label.name()?.strip_prefix("Retry in ")?.strip_suffix('s')?.parse::<u64>().ok());
    assert!(left.is_some_and(|left| (1..=45).contains(&left)), "the row counts down: {left:?}");
    assert!(shows(&harness, "The service asked to retry later · Attempt 1 of 3"));
    click_key(&mut harness, "cancel-1");
    harness.app.promote_due_retries(crate::jobs::now() + 60);
    harness.frame();
    assert_eq!(harness.app.jobs[0].status, Status::Cancelled);
    assert!(!shows(&harness, "Retry in"));
    assert!(!has_key(&mut harness, "queue-filter-retrying") && has_key(&mut harness, "queue-filter-cancelled"));
}

#[test]
fn recovered_jobs_can_restart_and_completed_cleanup_keeps_unsuccessful_work() {
    let mut harness = harness(fixtures::queue_recovered);
    assert!(harness.find(Role::Label, "Interrupted").is_some());
    assert!(shows(&harness, "The previous run was interrupted."));
    click_key(&mut harness, "retry-1");
    assert_eq!(harness.app.jobs[0].status, Status::Queued);
    assert!(harness.app.queue_paused, "a retry does not start the queue");
    click_key(&mut harness, "clear-completed");
    assert!(harness.app.jobs.iter().any(|job| matches!(job.status, Status::Failed(_))));
    assert!(harness.app.jobs.iter().all(|job| job.status != Status::Done));
    assert!(has_button(&harness, "Resume Queue"));
    click_key(&mut harness, "toggle-pause");
    assert!(!harness.app.queue_paused);
    assert!(has_button(&harness, "Pause Queue"));
}

#[test]
fn completed_audio_recovery_changes_destination_without_requesting_a_transfer() {
    let mut harness = harness(fixtures::queue_save_recovery);
    let files = harness.app.jobs[0].control.recovery.as_ref().unwrap().files.clone();
    assert!(shows(&harness, "The destination folder is not writable"));
    assert!(has_button(&harness, "Retry Saving") && has_button(&harness, "Show Downloaded Files"));
    assert_ne!(harness.app.jobs[0].output, harness.app.settings.output);
    click_key(&mut harness, "save-current-1");
    let job = &harness.app.jobs[0];
    assert_eq!(job.output, harness.app.settings.output);
    assert_eq!(job.control.recovery.as_ref().unwrap().files, files, "the finished audio is kept");
    assert!(matches!(job.status, Status::Failed(_)), "tests have no process runner");
    assert!(!has_key(&mut harness, "save-current-1"), "it already goes to the current folder");

    // The file of the scene does not exist, so showing it says so instead of opening a window.
    let _home = connect(&mut harness);
    click_key(&mut harness, "show-recovery-1");
    assert_eq!(notice(&mut harness), format!("File not found: {}", files[0]));
    harness.app.link = None;

    click_key(&mut harness, "restart-transfer-1");
    assert!(harness.app.jobs[0].control.recovery.is_none());
    assert_eq!(harness.app.jobs[0].status, Status::Queued);
    assert!(!has_button(&harness, "Show Downloaded Files"));
}

// ------------------------------------------------------------------ queue controls

#[test]
fn pausing_the_queue_changes_its_button() {
    let mut harness = harness(fixtures::queue);
    assert!(has_button(&harness, "Pause Queue"));
    click_key(&mut harness, "toggle-pause");
    assert!(harness.app.queue_paused);
    assert!(has_button(&harness, "Resume Queue") && !has_button(&harness, "Pause Queue"));
    click_key(&mut harness, "toggle-pause");
    assert!(!harness.app.queue_paused);
    assert!(has_button(&harness, "Pause Queue") && !has_button(&harness, "Resume Queue"));
}

#[test]
fn failed_links_and_logs_can_be_copied() {
    let mut harness = harness(fixtures::queue);
    click_key(&mut harness, "queue-more");
    let item = key_rect(&mut harness, "copy-failed-links");
    assert!(within(&harness, item, "Copy Failed Links"));
    let output = press(&mut harness, "copy-failed-links");
    assert_eq!(output.clipboard.as_deref(), Some("https://www.deezer.com/track/1"));
    assert!(shows(&harness, "Copied 1 Failed Link"));
    assert!(!has_key(&mut harness, "copy-failed-links"), "the menu closes");

    let output = press(&mut harness, "copy-log-5");
    assert_eq!(output.clipboard.as_deref(), Some("Deezer track: Unknown\nError: FLAC is not available for this track"));
    assert!(shows(&harness, "Copied job log"));

    // Without a failed job the menu has no links to copy.
    click_key(&mut harness, "dismiss-5");
    click_key(&mut harness, "queue-more");
    assert!(has_key(&mut harness, "remove-unsuccessful") && !has_key(&mut harness, "copy-failed-links"));
}

#[test]
fn links_already_in_the_library_are_pointed_out() {
    let mut harness = harness(fixtures::queue);
    assert!(!shows(&harness, "In Library"));
    harness.app.history[0].url = TIDAL.into();
    harness.frame();
    assert!(shows(&harness, "In Library"));
    type_links(&mut harness, &format!("{TIDAL} https://www.deezer.com/track/3412534581"));
    assert!(shows(&harness, "2 Links"));
    assert!(shows(&harness, "1 in Library"));
    key_rect(&mut harness, "download");
}

#[test]
fn status_filters_narrow_the_queue() {
    let mut harness = harness(fixtures::queue);
    click_key(&mut harness, "queue-filter-failed");
    assert_eq!(harness.app.queue_filter, QueueFilter::Failed);
    assert!(has_key(&mut harness, "remove-5") && has_key(&mut harness, "copy-log-5"));
    assert!(!has_key(&mut harness, "cancel-1") && !has_key(&mut harness, "remove-4"));
    click_key(&mut harness, "queue-filter-all");
    assert!(has_key(&mut harness, "cancel-1") && has_key(&mut harness, "remove-4"));
}

#[test]
fn cancelling_all_jobs_asks_first_and_enter_keeps_them() {
    let mut harness = harness(fixtures::light);
    let queued = |harness: &Harness<App>| harness.app.jobs.iter().filter(|job| job.status == Status::Queued).count();
    click_key(&mut harness, "cancel-all");
    assert_eq!(harness.app.confirm_action, Some(ConfirmAction::CancelAll));
    harness.advance(Duration::from_millis(500));
    assert!(shows(&harness, "3 jobs will be cancelled (1 active, 2 queued)."));
    // The dialog defaults to keeping the queue running.
    assert_eq!(harness.focused().and_then(|focused| focused.name().map(str::to_owned)).as_deref(), Some("Keep Downloading"));
    harness.key(Key::Enter);
    harness.advance(Duration::from_millis(500));
    assert!(harness.app.confirm_action.is_none());
    assert!(!has_button(&harness, "Keep Downloading"));
    assert_eq!(queued(&harness), 2);

    click_key(&mut harness, "cancel-all");
    answer(&mut harness, "Cancel All");
    assert!(harness.app.confirm_action.is_none());
    assert!(harness.app.jobs.iter().all(|job| !matches!(job.status, Status::Queued | Status::Choosing)));
    assert!(harness.app.jobs[0].cancelling, "the running job stops too");
    click_key(&mut harness, "retry-failed");
    assert!(queued(&harness) > 0);
}

#[test]
fn the_log_box_stands_out_from_its_row_in_both_themes() {
    for scene in [fixtures::light as fn(&mut App), fixtures::queue] {
        let mut harness = harness_at(scene, (1180.0, 1000.0));
        // Log 5 is open, 4 is opened here.
        click_key(&mut harness, "log-4");
        harness.leave();
        harness.advance(Duration::from_millis(500));
        for id in [4, 5] {
            let copy = key_rect(&mut harness, &format!("copy-log-{id}"));
            let y = copy.y + copy.h / 2.0;
            let title = harness.all(Role::Label).into_iter().find(|label| label.name() == Some("Log (2 Lines)") && (label.center().1 - y).abs() < 12.0);
            let left = title.expect("the log's header").rect().x;
            let (inside, row) = (pixel(&harness, (left - 6.0, y)), pixel(&harness, (left - 30.0, y)));
            assert_ne!(inside, row, "log {id} blends into its row");
        }
    }
}

#[test]
fn schedule_controls_are_explicit_and_the_batch_summary_counts_skips() {
    let mut harness = harness(fixtures::queue_schedule);
    assert!(shows(&harness, "Scheduled for "));
    click_key(&mut harness, "start-now");
    assert!(harness.app.automation.start.is_none());
    assert!(!harness.app.queue_paused);
    assert!(!shows(&harness, "Scheduled for ") && !has_key(&mut harness, "start-now"));
    click_key(&mut harness, "queue-after/segment2");
    assert_eq!(harness.app.automation.after, crate::automation::After::Folder);
    click_key(&mut harness, "speed-limit/segment4");
    assert_eq!(harness.app.settings.speed_limit, 2048);

    // A time that cannot be read schedules nothing.
    let time = "2099-07-01 12:30";
    let replace_time = |harness: &mut Harness<App>, text: &str| {
        click_key(harness, "schedule-time");
        harness.shortcut(Shortcut::command('a'));
        harness.type_text(text);
    };
    replace_time(&mut harness, "tomorrow");
    press(&mut harness, "set-schedule");
    assert!(harness.app.automation.start.is_none());
    assert!(shows(&harness, "Use local time in YYYY-MM-DD HH:MM format."));
    replace_time(&mut harness, time);
    click_key(&mut harness, "set-schedule");
    assert!(harness.app.automation.start.is_some());
    assert!(shows(&harness, &format!("Scheduled for {time}")));

    harness.app.apply(Msg::Space(Some(128 * 1024 * 1024)));
    // The first two jobs came from one batch, two more of its links were skipped.
    harness.app.jobs[0].control.skipped = 2;
    harness.app.jobs[1].batch_id = 1;
    harness.frame();
    assert!(shows(&harness, "Low Disk Space · 128 MiB"));
    assert!(shows(&harness, "1 saved · 1 failed · 2 skipped"), "the whole queue");
    assert!(shows(&harness, "Batch 1") && shows(&harness, "0 saved · 0 failed · 2 skipped"), "its batch");

    click_key(&mut harness, "queue-options");
    assert!(!harness.app.automation.open);
    assert!(!has_key(&mut harness, "set-schedule"));
    assert!(shows(&harness, "Scheduled for "), "a set time stays in sight");
}

// ------------------------------------------------------------------ results and undo

#[test]
fn a_finished_lyrics_lookup_tells_embedding_apart_from_saving_the_file() {
    use crate::lyrics::Outcome;
    for (result, told) in [
        (Ok(Outcome::Embedded), "Lyrics added to \"Golden\""),
        (Ok(Outcome::Preserved), "Lyrics saved. Kept the ones already in \"Golden\""),
        (Err("The file is read-only".to_owned()), "Lyrics saved separately. Could not embed them: The file is read-only"),
    ] {
        let mut harness = harness(fixtures::library_lookups);
        harness.app.enqueue_lookup(0, "musixmatch");
        let job = &mut harness.app.jobs[0];
        (job.status, job.lyrics.embed, job.handle) = (Status::Running, true, Some(JobHandle::detached()));
        let id = job.id;
        assert!(has_key(&mut harness, "lookup-running-0"));
        harness.app.apply(Msg::LyricsSaved(id, vec!["C:/Music/Golden.lrc".into()], result));
        harness.frame();
        harness.frame();
        assert!(shows(&harness, told), "{told}");
        assert!(harness.app.jobs.is_empty() && !has_key(&mut harness, "lookup-running-0"), "a finished lookup leaves by itself");
    }

    // The track's details keep the difference.
    let mut harness = harness(fixtures::library_local_lyrics);
    harness.advance(Duration::from_secs(1));
    assert!(shows(&harness, "Separate LRC file") && !shows(&harness, "Embedded in FLAC"));
    let file = harness.app.history[0].files[0].clone();
    harness.app.track_specs.get_mut(&file).unwrap().as_mut().unwrap().embedded_lyrics = true;
    harness.frame();
    assert!(shows(&harness, "Embedded in FLAC") && !shows(&harness, "Separate LRC file"));
}

#[test]
fn undo_brings_back_a_cleared_library_and_finished_jobs() {
    let mut library = harness(fixtures::library);
    let entries = |harness: &Harness<App>| harness.app.history.iter().map(|entry| (entry.service.clone(), entry.date)).collect::<Vec<_>>();
    let before = entries(&library);
    click_key(&mut library, "clear-history");
    assert_eq!(entries(&library), before, "nothing is cleared before the question is answered");
    answer(&mut library, "Clear Library");
    assert!(library.app.history.is_empty());
    assert!(shows(&library, "Cleared 4 library items"));
    press(&mut library, "undo");
    assert_eq!(entries(&library), before, "every track is back in its place");
    assert!(has_key(&mut library, "play-entry-0") && !shows(&library, "Cleared 4 library items"));

    let mut queue = harness(fixtures::queue);
    let jobs = job_ids(&queue);
    press(&mut queue, "clear-completed");
    assert_eq!(job_ids(&queue), [1, 2, 3, 5]);
    assert!(shows(&queue, "Cleared 1 completed job"));
    press(&mut queue, "undo");
    assert_eq!(job_ids(&queue), jobs);
    assert!(has_key(&mut queue, "play-4") && !has_key(&mut queue, "undo") && !shows(&queue, "Cleared 1 completed job"));
}

#[test]
fn removing_an_extension_takes_a_second_click() {
    let mut harness = harness(fixtures::extensions_page);
    let _home = connect(&mut harness);
    let folder = harness.app.paths.extension("hermes");
    std::fs::create_dir_all(&folder).unwrap();
    let installed = |harness: &Harness<App>| harness.app.installed.iter().any(|item| item.manifest.id == "hermes");

    click_key(&mut harness, "remove-hermes");
    assert_eq!(harness.app.confirm_action, Some(ConfirmAction::RemoveExtension("hermes".into())));
    assert!(!harness.app.removing.contains("hermes") && folder.exists(), "the first click only asks");
    click_key(&mut harness, "cancel-remove-hermes");
    assert!(harness.app.confirm_action.is_none() && installed(&harness));

    click_key(&mut harness, "remove-hermes");
    click_key(&mut harness, "remove-hermes");
    let deadline = Instant::now() + Duration::from_secs(10);
    // The settings forget it as well, in the background.
    while installed(&harness) || harness.app.settings_save != crate::app::SaveState::Idle {
        assert!(Instant::now() < deadline, "the extension was never removed");
        std::thread::sleep(Duration::from_millis(5));
        harness.frame();
    }
    assert!(!folder.exists());
}

#[test]
fn a_low_disk_warning_stands_without_the_schedule_heading() {
    let mut harness = harness(fixtures::queue_low_space);
    assert!(shows(&harness, "Low Disk Space · 412 MiB Available"));
    assert!(!shows(&harness, "Schedule & Automation"));
    harness.app.toggle_queue_tools();
    harness.frame();
    assert!(shows(&harness, "Low Disk Space") && shows(&harness, "Schedule & Automation"));
}

#[test]
fn a_link_without_an_extension_keeps_its_warning_on_one_line() {
    let mut harness = harness_at(fixtures::missing, SMALLEST);
    let warning = text_rect(&harness, "No Extension for open.spotify.com");
    let button = key_rect(&mut harness, "open-extensions");
    assert!(button.x >= warning.x + warning.w && button.y < warning.y + warning.h && warning.y < button.y + button.h, "{warning:?} {button:?}");
}
