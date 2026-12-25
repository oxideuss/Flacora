//! Queue tools: a scheduled start, what happens after the queue, the speed limit, batch
//! summaries and the low-space warning.

use super::*;
use crate::automation::{After, local_time};
use std::collections::BTreeSet;

pub(super) fn panel(s: &mut App, ui: &mut Ui<'_>) {
    let p = pal();
    let open = s.automation.open;
    let start = s.automation.start;
    let low_space = s.automation.low_space;
    let mut schedule = false;
    let mut start_now = false;
    ui.key("queue-tools", |ui| {
        ui.column().w_fill().gap(8).children(|ui| {
            if open || start.is_some() {
                kit::section_label(ui, "Schedule & Automation");
            }
            group(ui, |ui| {
                let mut first = true;
                let mut gap = |ui: &mut Ui<'_>| {
                    if !std::mem::take(&mut first) {
                        kit::separator(ui);
                    }
                };
                if open {
                    gap(ui);
                    kit::group_row(ui, |ui| {
                        kit::row_text(ui, "Start Queue at Local Time", Some("YYYY-MM-DD HH:MM. Keep Flacora open until then."));
                        ui.column().w(170).children(|ui| {
                            let field = kit::text_field(ui, "schedule-time", &mut s.automation.date, "YYYY-MM-DD HH:MM", Some(icons::CLOCK));
                            if field.submitted() {
                                schedule = true;
                            }
                        });
                        if kit::button(ui, "set-schedule", "Schedule", Some(icons::CLOCK), Variant::Outline).clicked() {
                            schedule = true;
                        }
                    });
                    gap(ui);
                    kit::group_row(ui, |ui| {
                        kit::row_text(ui, "After This Queue", None);
                        let mut after = s.automation.after;
                        let items = [(After::Nothing, "Nothing"), (After::Notify, "Notify"), (After::Folder, "Open Folder"), (After::Close, "Close App")];
                        if kit::tabs(ui, "queue-after", "After This Queue", &mut after, &items) {
                            s.automation.after = after;
                            s.checkpoint_queue();
                        }
                    });
                    gap(ui);
                    kit::group_row(ui, |ui| {
                        kit::row_text(
                            ui,
                            "Speed per Transfer (KiB/s)",
                            Some("For new transfers in supported extensions."),
                        );
                        let mut rate = s.settings.speed_limit;
                        let items = [(0, "Off"), (256, "256"), (512, "512"), (1024, "1024"), (2048, "2048"), (5120, "5120")];
                        if kit::tabs(ui, "speed-limit", "Speed per Transfer", &mut rate, &items) {
                            s.settings.speed_limit = rate;
                            s.save_settings();
                        }
                    });
                    let batches: BTreeSet<u64> = s.downloads().map(|j| j.batch_id).collect();
                    if !batches.is_empty() {
                        gap(ui);
                        kit::group_row(ui, |ui| {
                            kit::row_text(ui, "Queue Summary", None);
                            ui.text(s.batch_summary(None).describe()).text_sm().tabular_nums(true).text_color(p.text);
                        });
                        for batch in batches.iter().rev().filter(|id| s.jobs.iter().filter(|j| j.batch_id == **id).count() > 1).take(3) {
                            gap(ui);
                            kit::group_row(ui, |ui| {
                                kit::row_text(ui, &format!("Batch {batch}"), None);
                                ui.text(s.batch_summary(Some(*batch)).describe()).text_sm().tabular_nums(true).text_color(p.text_muted);
                            });
                        }
                    }
                }
                if let Some(time) = start {
                    gap(ui);
                    ui.key("scheduled", |ui| {
                        kit::group_row(ui, |ui| {
                            kit::icon(ui, icons::CLOCK, 16.0, p.accent);
                            kit::row_text(ui, &format!("Scheduled for {}", local_time(time)), None);
                            if kit::button(ui, "start-now", "Start Now", Some(icons::PLAY), Variant::Outline).clicked() {
                                start_now = true;
                            }
                        });
                    });
                }
                if let Some(bytes) = low_space {
                    gap(ui);
                    ui.key("low-space", |ui| {
                        kit::group_row(ui, |ui| {
                            kit::icon(ui, icons::HARD_DRIVE, 16.0, p.warning);
                            ui.text(format!("Low Disk Space · {:.0} MiB Available in the Download Folder", bytes as f64 / 1048576.))
                                .w_fill()
                                .font_medium()
                                .text_color(p.warning);
                        });
                    });
                }
            });
        });
    });
    if schedule {
        s.schedule();
    }
    if start_now {
        s.start_now();
    }
}
