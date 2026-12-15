use super::*;
use crate::astryx::Divider;
use crate::automation::{After, local_time};
use std::collections::BTreeSet;

pub(super) fn panel(s: &App, k: &Kit) -> El {
    let plan = &s.automation;
    let mut items = col().w_full().gap(FLACORA.spacing.row);
    let line = |title: &str| {
        row()
            .w_full()
            .center_y()
            .gap(FLACORA.spacing.inline)
            .flex_wrap()
            .child(
                text(title.to_owned())
                    .font(k.ty.small_medium)
                    .color(k.c.text_strong)
                    .grow(1.),
            )
    };
    if plan.open {
        let field = TextInput::new(&plan.date)
            .label("Local start time")
            .placeholder("YYYY-MM-DD HH:MM")
            .width(Some(FLACORA.settings.layout_picker_width))
            .on_edit(|s: &mut App| &mut s.automation.date)
            .on_submit(|s: &mut App, _| s.schedule())
            .build(k)
            .key("schedule-time");
        items = items.child(
            line("Start queue at local time")
                .child(field)
                .child(widgets::button(
                    k,
                    "set-schedule",
                    "Schedule",
                    Some(&icons::CLOCK),
                    ButtonVariant::Outline,
                    App::schedule,
                )),
        );
        let after = widgets::segmented(
            k,
            "queue-after",
            SegmentedControl::new(
                &["Nothing", "Notify", "Open Folder", "Close App"],
                Some(plan.after as usize),
            )
            .label("After this queue")
            .on_pick(|s: &mut App, i, _| {
                s.automation.after =
                    [After::Nothing, After::Notify, After::Folder, After::Close][i];
                s.checkpoint_queue();
            }),
        );
        items = items.child(line("After this queue").child(after));
        let rates = [0, 256, 512, 1024, 2048, 5120];
        let speed = widgets::segmented(
            k,
            "speed-limit",
            SegmentedControl::new(
                &["Off", "256", "512", "1024", "2048", "5120"],
                rates.iter().position(|v| *v == s.settings.speed_limit),
            )
            .label("Speed per transfer in KiB per second")
            .on_pick(move |s: &mut App, i, _| {
                s.settings.speed_limit = rates[i];
                s.save_settings();
            }),
        );
        items=items.child(line("Speed per transfer (KiB/s)").child(speed))
            .child(text("Limits apply to new transfers in supported extensions. Keep Flacora open for scheduled starts.").font(k.ty.small).color(k.c.text_muted).wrap());
        let batches: BTreeSet<_> = s
            .jobs
            .iter()
            .filter(|j| j.lookup_file.is_none())
            .map(|j| j.batch_id)
            .collect();
        if !batches.is_empty() {
            items = items.child(Divider::horizontal().build(k)).child(
                line("Queue summary").child(
                    text(s.batch_summary(None).describe())
                        .font(k.ty.small)
                        .color(k.c.text_base),
                ),
            );
            for batch in batches
                .iter()
                .rev()
                .filter(|id| s.jobs.iter().filter(|j| j.batch_id == **id).count() > 1)
                .take(3)
            {
                items = items.child(
                    line(&format!("Batch {batch}")).child(
                        text(s.batch_summary(Some(*batch)).describe())
                            .font(k.ty.small)
                            .color(k.c.text_muted),
                    ),
                );
            }
        }
    }
    if let Some(time) = plan.start {
        items = items.child(
            line(&format!("Scheduled for {}", local_time(time)))
                .key("scheduled")
                .child(widgets::button(
                    k,
                    "start-now",
                    "Start Now",
                    Some(&icons::PLAY),
                    ButtonVariant::Outline,
                    App::start_now,
                )),
        );
    }
    if let Some(bytes) = plan.low_space {
        items = items.child(
            text(format!(
                "Low disk space · {:.0} MiB available in the download folder",
                bytes as f64 / 1048576.
            ))
            .key("low-space")
            .font(k.ty.small_medium)
            .color(k.c.warning.fg)
            .wrap(),
        );
    }
    card(k, "queue-tools", items)
}
