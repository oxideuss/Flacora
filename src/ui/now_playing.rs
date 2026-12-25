//! The player: a card floating over the page, and a full-window view with the cover and the
//! lyrics.
use super::icons;
use super::kit::{self, As, pal};
use super::theme;
use crate::app::App;
use crate::lyrics::Lyrics;
use cpui::{Color, Font, Gradient, Response, Ui};
use std::cell::{Cell, RefCell};

/// How the lyrics area follows the playing line.
#[derive(Clone, Copy, Default)]
struct Follow {
    /// Where the area should be if only the player moved it; elsewhere means the user scrolled.
    expected: Option<f32>,
    /// The user scrolled away: the area stays until they go back to the playing line.
    held: bool,
    /// The height of the lyrics area last frame.
    viewport: f32,
    /// How far below the top of the lyrics area the cover starts, where the playing line sits.
    lead: f32,
}

thread_local! {
    static FOLLOW: Cell<Follow> = Cell::new(Follow::default());
    /// The track the lyrics area belongs to; another track starts it afresh.
    static TRACK: RefCell<String> = const { RefCell::new(String::new()) };
    /// The track a press on the seek bar began on.
    static SEEK_FROM: RefCell<Option<String>> = const { RefCell::new(None) };
    /// The top of the full player's queue column, so its heading lines up with the cover.
    static QUEUE_TOP: Cell<f32> = const { Cell::new(0.0) };
    /// The top of the big cover this frame, so the lyrics line up with it.
    static COVER_TOP: Cell<f32> = const { Cell::new(0.0) };
}

/// The space inside a synced lyric row above its text.
const LINE_PAD: f32 = 8.0;

/// A round button: the play button filled with the accent colour, the others plain.
fn round(ui: &mut Ui<'_>, key: &str, glyph: icons::Lucide, label: &str, size: f32, filled: bool) -> bool {
    let p = pal();
    let icon = (size * 0.42).round();
    // Drawn at the size it shows, so a large button's icon stays sharp.
    let bitmap = icons::sized(ui, glyph, if filled { Color::hex(0xFFFFFF) } else { p.text }, icon);
    let response = kit::keyed(ui, key, |ui| {
        let area = ui
            .row()
            .size(size, size)
            .rounded(size / 2.0)
            .center()
            .when(filled, |c| c.bg(p.accent_fill))
            .hover(|st| st.bg(if filled { p.accent_fill.mix(Color::hex(0xFFFFFF), 0.2) } else { p.press }));
        kit::press(area, As::Button, size / 2.0, label, |ui| {
            ui.image(&bitmap).size(icon, icon);
        })
    });
    if response.hovered() {
        crate::ui::kit::tip(ui, &response, label);
    }
    response.clicked()
}

/// Previous, play or pause, and next.
fn transport(s: &mut App, ui: &mut Ui<'_>, play: f32, side: f32) {
    let playing = s.player.as_ref().is_some_and(|p| p.playing);
    let previous = s.playback_neighbor(-1);
    let next = s.playback_neighbor(1);
    ui.row().gap(6).items_center().children(|ui| {
        if round(ui, "transport-previous", icons::SKIP_BACK, "Previous Track", side, false) && let Some(file) = &previous {
            s.play_file(file);
        }
        let (glyph, label) = if playing { (icons::PAUSE, "Pause") } else { (icons::PLAY, "Play") };
        if round(ui, "transport-play", glyph, label, play, true) {
            s.toggle_playback();
        }
        if round(ui, "transport-next", icons::SKIP_FORWARD, "Next Track", side, false) && let Some(file) = &next {
            s.play_file(file);
        }
    });
}

/// Draws sliders with a track that shows on the card and over a cover's colour.
fn tracked<R>(ui: &mut Ui<'_>, f: impl FnOnce(&mut Ui<'_>) -> R) -> R {
    let theme = cpui::Theme { muted: pal().text.alpha(0.16), ..ui.theme() };
    ui.with_theme(theme, f)
}

/// The seek bar between the elapsed and the total time.
fn seek_bar(s: &mut App, ui: &mut Ui<'_>) {
    let p = pal();
    let Some(player) = &s.player else { return };
    let (position, duration) = (player.position, player.duration);
    let total = kit::clock(duration);
    // As wide as the total time, so the bar holds still as the elapsed time grows.
    let width = ui.font_system().measure(Font::ui(11.0).tabular_nums(), &total).ceil();
    ui.row().w_fill().gap(10).items_center().children(|ui| {
        ui.row().min_w(width).justify_end().children(|ui| {
            ui.text(kit::clock(position)).text_size(11).tabular_nums(true).text_color(p.text_muted);
        });
        let mut seek = position;
        let slider = ui.column().w_fill().children(|ui| {
            tracked(ui, |ui| ui.key("player-seek", |ui| ui.slider(&mut seek, 0.0..=duration.max(0.1)).aria_label("Seek").response()))
        });
        // A press that ran a track to its end must not seek the next one as it is let go.
        let file = &s.player.as_ref().map(|p| p.file.clone()).unwrap_or_default();
        if slider.pressed() {
            SEEK_FROM.with_borrow_mut(|from| {
                from.get_or_insert_with(|| file.clone());
            });
        }
        let same = SEEK_FROM.with_borrow(|from| from.as_ref().is_none_or(|from| from == file));
        if slider.changed() && same {
            s.seek_audio(seek);
        }
        if !slider.pressed() {
            SEEK_FROM.set(None);
        }
        ui.text(total).text_size(11).tabular_nums(true).text_color(p.text_muted);
    });
}

/// The volume icon, slider and percent, then the queue, full-player and stop buttons.
fn extras(s: &mut App, ui: &mut Ui<'_>, full: bool) {
    let p = pal();
    let compact = !full && compact(ui);
    let mut volume = s.settings.volume;
    kit::icon(ui, if volume <= 0.0 { icons::VOLUME_X } else { icons::VOLUME_2 }, 16.0, p.text_muted);
    ui.column().w(if compact { 58.0 } else { 90.0 }).children(|ui| {
        if tracked(ui, |ui| kit::keyed(ui, "player-volume", |ui| ui.slider(&mut volume, 0.0..=1.0).aria_label("Volume").response())).changed() {
            // Only a drag is drawn to the tens; arrow keys move one step at a time past them.
            let dragged = ui.input().down;
            s.change_volume(if dragged { snap_volume(volume) } else { volume });
        }
    });
    // Wide enough for "100%", so the buttons beside it stay put.
    kit::keyed(ui, "player-volume-percent", |ui| {
        ui.row()
            .w(32)
            .children_with_response(|ui| {
                ui.text(format_args!("{}%", (s.settings.volume * 100.0).round() as u32)).text_size(11).tabular_nums(true).text_color(p.text_muted);
            })
            .1
    });
    // The full player always shows the queue; the mini player opens it beside the page.
    if !full && kit::toggle_icon_button_response(ui, "player-queue", icons::LIST_MUSIC, "Queue", s.player_queue).clicked() {
        s.player_queue = !s.player_queue;
    }
    let (glyph, label) = if full { (icons::MINIMIZE_2, "Exit Full Player") } else { (icons::MAXIMIZE_2, "Full Player") };
    if kit::icon_button(ui, "player-full", glyph, label).clicked() {
        s.player_full = !full;
    }
    if kit::icon_button(ui, "close-player", icons::X, "Stop Playback").clicked() {
        s.player = None;
        s.player_full = false;
    }
}

/// Whether the window is too narrow for the mini player's roomy layout.
fn compact(ui: &Ui<'_>) -> bool {
    ui.window_size().0 < 1200.0
}

/// The mini player: a card floating over the foot of the page. The title and the volume take
/// equal sides, so the transport and the seek bar stay in the middle.
pub fn bar(s: &mut App, ui: &mut Ui<'_>) {
    let p = pal();
    let side = if compact(ui) { 232.0 } else { 300.0 };
    let Some(player) = &s.player else { return };
    let (title, artist, cover) = (player.title.clone(), player.artist.clone(), player.cover.clone());
    let image = s.image(cover.as_deref()).cloned();
    ui.row().w_fill().px(10).pt(2).pb(10).center().children(|ui| {
        ui.key("mini-player", |ui| {
            // Reaches a little past the page's content on both sides, as in a small window.
            ui.row()
                .w_fill()
                .max_w(theme::PAGE_MAX + 20.0)
                .h(76)
                .px(12)
                .gap(12)
                .items_center()
                .bg(p.popup)
                .border(1, p.border)
                .rounded(theme::RADIUS_ISLAND)
                .shadow(18, 4, Color::hex(0).alpha(if p.dark { 0.4 } else { 0.12 }))
                .children(|ui| {
                    // The cover and title open the full player.
                    let open = kit::keyed(ui, "player-open", |ui| {
                        kit::press(ui.row().w(side).gap(12).items_center(), As::Button, theme::RADIUS_ROW, "Open Full Player", |ui| {
                            kit::cover(ui, image.as_ref(), 52.0);
                            ui.column().w_fill().gap(2).children(|ui| {
                                ui.text(&title).font_medium().truncate().text_color(p.text);
                                ui.text(&artist).text_sm().truncate().text_color(p.text_muted);
                            });
                        })
                    });
                    if open.hovered() {
                        crate::ui::kit::tip(ui, &open, "Open Full Player");
                    }
                    if open.clicked() {
                        s.player_full = true;
                    }
                    ui.row().w_fill().justify_center().children(|ui| {
                        ui.column().w_fill().max_w(640).gap(4).items_center().children(|ui| {
                            transport(s, ui, 34.0, 30.0);
                            seek_bar(s, ui);
                        });
                    });
                    ui.row().w(side).gap(6).items_center().justify_end().children(|ui| extras(s, ui, false));
                });
        });
    });
}

/// The colour a cover leans to, favouring its vivid pixels; kept per cover.
fn tint(cover: Option<&str>, image: Option<&crate::compat::Image>) -> Option<Color> {
    thread_local! {
        static TINT: RefCell<Option<(String, Color)>> = const { RefCell::new(None) };
    }
    let cover = cover?;
    if let Some(color) = TINT.with_borrow(|kept| kept.as_ref().filter(|(key, _)| key == cover).map(|(_, color)| *color)) {
        return Some(color);
    }
    let bitmap = image?.bitmap()?;
    let rgba = bitmap.rgba();
    let pixels = rgba.len() / 4;
    let step = (pixels / 4096).max(1);
    let (mut sum, mut weight) = ([0.0f32; 3], 0.0f32);
    for px in rgba.as_chunks::<4>().0.iter().step_by(step) {
        let [r, g, b, a] = [px[0], px[1], px[2], px[3]].map(f32::from);
        let (high, low) = (r.max(g).max(b), r.min(g).min(b));
        let vivid = if high > 0.0 { (high - low) / high } else { 0.0 };
        // Near-black and near-white pixels say little about the cover's colour.
        let w = (a / 255.0) * (0.05 + vivid * vivid) * if (24.0..=240.0).contains(&high) { 1.0 } else { 0.2 };
        sum = [sum[0] + r * w, sum[1] + g * w, sum[2] + b * w];
        weight += w;
    }
    if weight <= 0.0 {
        return None;
    }
    let [r, g, b] = sum.map(|c| (c / weight).round().clamp(0.0, 255.0) as u32);
    let color = Color::hex((r << 16) | (g << 8) | b);
    TINT.set(Some((cover.to_owned(), color)));
    Some(color)
}

/// The full-window player: the cover and title beside the lyrics over the cover's colour, the
/// controls below.
pub fn view(s: &mut App, ui: &mut Ui<'_>) {
    let p = pal();
    let Some(player) = &s.player else { return };
    let (file, title, artist, cover, position) = (player.file.clone(), player.title.clone(), player.artist.clone(), player.cover.clone(), player.position);
    let lyrics = player.lyrics.clone();
    let quality = s.history.iter().find(|e| e.flac_file() == Some(player.file.as_str())).map(|e| e.quality.clone()).unwrap_or_default();
    let image = s.image(cover.as_deref()).cloned();
    let glow = tint(cover.as_deref(), image.as_ref()).map_or(p.card, |tint| p.card.mix(tint, if p.dark { 0.42 } else { 0.28 }));
    let (width, height) = ui.window_size();
    // The cover grows with the window and leaves room for the title, the controls and the frame;
    // on a large screen the lyrics and title grow with it.
    // The queue takes its column first; the cover and the lyrics share what is left.
    let queue_width = (width * 0.24).clamp(250.0, 380.0);
    let gap = 40.0;
    let room = width - 2.0 * theme::ISLAND_GAP - 96.0 - queue_width - 2.0 * gap;
    let side = (height - 360.0).clamp(200.0, 640.0).min((room * 0.5).max(200.0));
    let zoom = (side / 420.0).clamp(1.0, 1.45);
    let mut seek = None;
    let mut chosen = None;
    ui.key("full-player", |ui| {
        ui.column().fill().bg_gradient(Gradient::linear(165.0, glow, p.card)).children(|ui| {
            ui.row().fill().px(48).pt(32).pb(8).gap(gap).items_center().children(|ui| {
                // Beside the lyrics the title lines up with the cover; alone it is centred.
                let head = |ui: &mut Ui<'_>, centred: bool| {
                    let align = if centred { cpui::Align::Center } else { cpui::Align::Start };
                    big_cover(ui, image.as_ref(), side);
                    ui.column().w(side).gap(4).children(|ui| {
                        ui.text(&title).w_fill().text_size(22.0 * zoom).font_semibold().truncate().text_align(align).text_color(p.text);
                        ui.text(&artist).w_fill().text_size(14.0 * zoom).truncate().text_align(align).text_color(p.text_muted);
                    });
                    if !quality.is_empty() {
                        kit::pill(ui, &quality, kit::Tone::Neutral);
                    }
                };
                ui.column().w(side).gap(14).children(|ui| head(ui, false));
                match &lyrics {
                    Some(lyrics) => seek = lines(ui, &file, lyrics, f64::from(position), zoom),
                    None => {
                        ui.column().w_fill().h_fill().center().children(|ui| {
                            ui.text("No Lyrics for This Track").text_sm().text_color(p.text_dim);
                        });
                    }
                }
                // What plays next stays in view beside the lyrics.
                // Its first heading's text starts level with the cover, as the lyrics do.
                let lead = (COVER_TOP.get() - QUEUE_TOP.get() - 14.0).max(0.0);
                let (_, column) = ui.column().w(queue_width).h_fill().children_with_response(|ui| {
                    ui.row().w_fill().h(lead).children(|_| {});
                    chosen = queue_panel(s, ui, zoom);
                });
                if (column.rect().y - QUEUE_TOP.get()).abs() > 0.5 {
                    QUEUE_TOP.set(column.rect().y);
                    ui.request_repaint();
                }
            });
            ui.key("mini-player", |ui| {
                ui.column().w_fill().px(48).pt(8).pb(18).gap(8).children(|ui| {
                    seek_bar(s, ui);
                    ui.row().w_fill().items_center().children(|ui| {
                        // Equal sides keep the transport in the middle.
                        ui.row().w(300).children(|_| {});
                        ui.row().w_fill().justify_center().children(|ui| transport(s, ui, 52.0, 40.0));
                        ui.row().w(300).gap(4).items_center().justify_end().children(|ui| extras(s, ui, true));
                    });
                });
            });
        });
    });
    if let Some(at) = seek {
        s.seek_audio(at as f32);
    }
    if let Some(file) = chosen {
        s.play_file(&file);
    }
}

/// The queue beside the page while the mini player plays, with a button that closes it.
pub fn side_queue(s: &mut App, ui: &mut Ui<'_>) {
    let p = pal();
    let mut chosen = None;
    // Narrower in a small window, so the Library's filters still fit beside it.
    let width = if compact(ui) { 296.0 } else { 320.0 };
    ui.row().w(width).h_fill().children(|ui| {
        ui.row().w(1).h_fill().bg(p.border).children(|_| {});
        ui.column().w_fill().h_fill().pt(14).px(8).children(|ui| {
            ui.row().w_fill().px(12).items_center().children(|ui| {
                ui.text("Queue").w_fill().text_size(16).font_semibold().text_color(p.text);
                if kit::icon_button(ui, "queue-close", icons::X, "Close Queue").clicked() {
                    s.player_queue = false;
                }
            });
            chosen = queue_panel(s, ui, 1.0);
        });
    });
    if let Some(file) = chosen {
        s.play_file(&file);
    }
}

/// What plays now and after it, in the Library's order; a click on a later track plays it.
fn queue_panel(s: &App, ui: &mut Ui<'_>, zoom: f32) -> Option<String> {
    let p = pal();
    let player = s.player.as_ref()?;
    let queue = s.playback_queue();
    let at = queue.iter().position(|e| e.flac_file() == Some(player.file.as_str()));
    let next: Vec<(usize, &crate::library::Entry)> = at.map_or_else(Vec::new, |at| queue.iter().copied().enumerate().skip(at + 1).collect());
    let cover = (44.0 * zoom).round();
    let mut chosen = None;
    let heading = |ui: &mut Ui<'_>, text: &str| {
        ui.row().w_fill().px(12).pt(14).pb(4).children(|ui| {
            ui.text(text).text_sm().font_semibold().text_color(p.text_muted);
        });
    };
    ui.key("player-queue-list", |ui| {
        ui.scroll().w_fill().h_fill().children(|ui| {
            heading(ui, "Now Playing");
            ui.row().w_fill().px(12).py(8).gap(14).items_center().rounded(theme::RADIUS_ROW).bg(p.text.alpha(0.06)).children(|ui| {
                kit::cover(ui, s.image(player.cover.as_deref()), cover);
                ui.column().w_fill().gap(2).children(|ui| {
                    ui.text(&player.title).w_fill().truncate().text_size(16.0 * zoom).font_semibold().text_color(p.accent);
                    ui.text(&player.artist).w_fill().truncate().text_size(13.0 * zoom).text_color(p.text_muted);
                });
                kit::icon(ui, if player.playing { icons::VOLUME_2 } else { icons::PAUSE }, 16.0, p.accent);
            });
            heading(ui, if next.is_empty() { "Nothing Plays After This Track" } else { "Up Next" });
            for (i, entry) in next {
                let response = kit::keyed(ui, format_args!("queue-{i}"), |ui| {
                    let area = ui.row().w_fill().px(12).py(6).gap(14).items_center().rounded(theme::RADIUS_ROW).hover(|st| st.bg(p.press));
                    kit::press(area, As::Button, theme::RADIUS_ROW, format_args!("Play {}, {}", entry.title, entry.artist), |ui| {
                        kit::cover(ui, s.image(entry.cover.as_deref()), cover);
                        ui.column().w_fill().gap(2).children(|ui| {
                            ui.text(&entry.title).w_fill().truncate().text_size(16.0 * zoom).font_medium().text_color(p.text);
                            ui.text(&entry.artist).w_fill().truncate().text_size(13.0 * zoom).text_color(p.text_muted);
                        });
                        if entry.audio.duration_ms > 0 {
                            ui.text(kit::clock(entry.audio.duration_ms as f32 / 1000.0)).text_sm().tabular_nums(true).text_color(p.text_muted);
                        }
                    })
                });
                if response.clicked() {
                    chosen = entry.flac_file().map(str::to_owned);
                }
            }
        });
    });
    chosen
}

/// The cover at full size, with rounder corners and a shadow.
fn big_cover(ui: &mut Ui<'_>, image: Option<&crate::compat::Image>, side: f32) {
    let p = pal();
    // The shadow sits outside the clip, so it is drawn on an outer box.
    let (_, outer) = ui.row()
        .size(side, side)
        .rounded(theme::RADIUS_ISLAND)
        .shadow(32, 10, Color::hex(0).alpha(if p.dark { 0.45 } else { 0.18 }))
        .children_with_response(|ui| {
            ui.row()
                .size(side, side)
                .rounded(theme::RADIUS_ISLAND)
                .overflow_hidden()
                .bg(p.popup)
                .center()
                .children(|ui| match image.and_then(crate::compat::Image::bitmap) {
                    Some(bitmap) => {
                        ui.image(&bitmap).size(side, side);
                    }
                    None => kit::icon(ui, icons::MUSIC, (side * 0.2).clamp(24.0, 72.0), p.text_dim),
                });
        });
    COVER_TOP.set(outer.rect().y);
}

/// The lyrics, the playing line bright and kept level with the top of the cover. The user may scroll them;
/// a button then brings the playing line back. A click on a synced line seeks to it; the
/// returned time is where.
fn lines(ui: &mut Ui<'_>, file: &str, lyrics: &Lyrics, position: f64, zoom: f32) -> Option<f64> {
    let p = pal();
    if TRACK.with_borrow(|track| track != file) {
        TRACK.set(file.to_owned());
        FOLLOW.set(Follow::default());
    }
    let current = lyrics.current(position);
    let mut seek = None;
    let mut chosen = None;
    let mut anchor: Option<Response> = None;
    let state = FOLLOW.get();
    // Room above the first line and below the last, so either can reach the cover's top.
    let pad = if matches!(lyrics, Lyrics::Synced(_)) { LINE_PAD } else { 6.0 };
    let above = (state.lead - pad).max(0.0);
    let below = (state.viewport - state.lead).max(120.0);
    let mut back = false;
    let mut area = None;
    ui.stack().w_fill().h_fill().children(|ui| {
        let (_, scroll) = ui.key("player-lyrics", |ui| {
            ui.scroll().w_fill().h_fill().children_with_response(|ui| {
                ui.row().w_fill().h(above).children(|_| {});
                match lyrics {
                    Lyrics::Synced(lines) => {
                        // One Tab stop at the playing line; the arrow keys go on from it.
                        kit::choices(ui, "Lyrics", |ui| {
                            let all = ui.column().w_fill().children_with_response(|ui| {
                                for (i, line) in lines.iter().enumerate() {
                                    let now = current == Some(i);
                                    // The playing line fades up to full brightness with an accent bar beside
                                    // it; sung lines sink back, the next few wait a little brighter.
                                    let glow = ui.animate(("lyric", i), if now { 1.0 } else { 0.0 });
                                    let rest = line_rest(current, i);
                                    let color = p.text.alpha(rest + (1.0 - rest) * glow);
                                    let text = if line.text.is_empty() { "♪" } else { line.text.as_str() };
                                    // Every line keeps one size, so the playing line never moves the rest.
                                    let response = kit::keyed(ui, format_args!("lyric-{i}"), |ui| {
                                        let area = ui.row().w_fill().pl(6).pr(12).py(8).gap(12).items_center().rounded(theme::RADIUS_ROW).hover(|st| st.bg(p.press));
                                        let name = format_args!("Play from {}: {text}", kit::clock(line.at as f32));
                                        kit::press(area, As::Choice(now), theme::RADIUS_ROW, name, |ui| {
                                            ui.row().w(4).h(24.0 * zoom).rounded(2).bg(p.accent.alpha(glow)).children(|_| {});
                                            let text = ui.text(text).w_fill().text_size(22.0 * zoom).text_color(color);
                                            if now { text.font_bold() } else { text.font_semibold() };
                                        })
                                    });
                                    if response.clicked() {
                                        seek = Some(line.at);
                                        chosen = Some(*response);
                                    }
                                    if now || (current.is_none() && i == 0) {
                                        anchor = Some(*response);
                                    }
                                }
                            });
                            all.1
                        });
                    }
                    Lyrics::Plain(lines) => {
                        for line in lines {
                            ui.row().w_fill().px(12).py(6).children(|ui| {
                                ui.text(line).w_fill().text_size(18.0 * zoom).font_medium().text_color(p.text_muted);
                            });
                        }
                    }
                }
                ui.row().w_fill().h(below).children(|_| {});
            })
        });
        if state.held && matches!(lyrics, Lyrics::Synced(_)) {
            ui.row().absolute().bottom(16).right(16).children(|ui| {
                back = back_button(ui);
            });
        }
        area = Some(scroll);
    });
    if let Some(area) = area {
        // A click on a line plays from it, so the lyrics follow again from there.
        follow(ui, &area, chosen.or(anchor).as_ref(), back || seek.is_some());
    }
    seek
}

/// How bright a lyric line is while it is not playing: the next lines brighter the nearer they
/// are, sung lines dim.
fn line_rest(current: Option<usize>, i: usize) -> f32 {
    match current {
        Some(c) if i < c => 0.3,
        Some(c) => (0.62 - 0.08 * i.saturating_sub(c + 1) as f32).max(0.38),
        None => (0.62 - 0.08 * i as f32).max(0.38),
    }
}

/// The volume a slider value becomes: whole percents, drawn to a multiple of ten within two.
pub fn snap_volume(value: f32) -> f32 {
    let percent = (value.clamp(0.0, 1.0) * 100.0).round();
    let ten = (percent / 10.0).round() * 10.0;
    (if (percent - ten).abs() <= 2.0 { ten } else { percent }) / 100.0
}

/// The button that brings the playing line back after the user scrolled away.
fn back_button(ui: &mut Ui<'_>) -> bool {
    let p = pal();
    let response = kit::keyed(ui, "lyrics-back", |ui| {
        let area = ui
            .row()
            .size(40, 40)
            .center()
            .rounded(20)
            .bg(p.popup)
            .border(1, p.border)
            .shadow(14, 3, Color::hex(0).alpha(if p.dark { 0.4 } else { 0.12 }))
            .hover(|st| st.bg(p.press_over(p.popup)));
        kit::press(area, As::Button, 20.0, "Back to Current Line", |ui| kit::icon(ui, icons::LOCATE_FIXED, 18.0, p.accent))
    });
    if response.hovered() {
        crate::ui::kit::tip(ui, &response, "Back to Current Line");
    }
    response.clicked()
}

/// Glides the lyrics so the anchor line's text starts level with the cover, until the user scrolls; then
/// they stay where the user put them until `back`.
fn follow(ui: &mut Ui<'_>, area: &Response, anchor: Option<&Response>, back: bool) {
    let mut state = FOLLOW.get();
    let viewport = area.rect().h;
    let lead = (COVER_TOP.get() - area.rect().y).max(0.0);
    if (viewport - state.viewport).abs() > 0.5 || (lead - state.lead).abs() > 0.5 {
        (state.viewport, state.lead) = (viewport, lead);
        ui.request_repaint();
    }
    let offset = ui.scroll_offset(area);
    // A wheel over the lyrics glides them a little at a time, so it counts at once; the
    // scrollbar and keys show as the area being somewhere the player did not put it.
    let input = ui.input();
    let wheel = input.scroll != 0.0 && input.pointer.is_some_and(|(x, y)| area.rect().contains(x, y));
    if wheel || state.expected.is_some_and(|expected| (expected - offset).abs() > 1.0) {
        state.held = true;
    }
    if back {
        state.held = false;
    }
    state.expected = None;
    if let (false, Some(anchor)) = (state.held, anchor) {
        let box_ = area.rect();
        let row = anchor.rect();
        let most = ui.scroll_metrics(area).map_or(f32::MAX, |metrics| metrics.max_offset());
        let target = (offset + (row.y + LINE_PAD) - (box_.y + state.lead)).clamp(0.0, most);
        let step = target - offset;
        let next = if step.abs() < 1.0 { target } else { offset + step * 0.2 };
        if (next - offset).abs() > 0.01 {
            ui.set_scroll_offset(area, next);
            ui.request_repaint();
        }
        // The chosen line gets the focus, which may scroll as well: that is not the user leaving.
        state.expected = (!back).then_some(next);
    }
    FOLLOW.set(state);
}
