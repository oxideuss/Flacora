//! One-shot scheduling and completion actions for the current queue.
use crate::{
    app::{App, Msg},
    jobs::{Status, now},
};
use chrono::{DateTime, Local, NaiveDateTime, TimeZone};
use crate::compat::{TextEdit, Tx};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum After {
    #[default]
    Nothing,
    Notify,
    Folder,
    Close,
}

#[derive(Default)]
pub struct Tools {
    pub open: bool,
    pub date: TextEdit,
    pub start: Option<u64>,
    pub after: After,
    pub active: BTreeSet<u64>,
    pub low_space: Option<u64>,
}

pub fn local_time(epoch: u64) -> String {
    DateTime::from_timestamp(epoch as i64, 0)
        .map(|d| d.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

pub fn parse_time(input: &str, time: u64) -> Result<u64, String> {
    let dt = NaiveDateTime::parse_from_str(input.trim(), "%Y-%m-%d %H:%M")
        .map_err(|_| "Use local time in YYYY-MM-DD HH:MM format.")?;
    let stamp = Local
        .from_local_datetime(&dt)
        .single()
        .ok_or("Choose an unambiguous local time.")?
        .timestamp();
    if stamp <= time as i64 {
        return Err("Choose a time in the future.".into());
    }
    Ok(stamp as u64)
}

#[derive(Default)]
pub struct Summary {
    pub done: usize,
    pub failed: usize,
    pub skipped: usize,
    pub bytes: u64,
}
impl Summary {
    pub fn describe(&self) -> String {
        format!(
            "{} saved · {} failed · {} skipped · {:.1} MiB",
            self.done,
            self.failed,
            self.skipped,
            self.bytes as f64 / 1048576.
        )
    }
}

impl App {
    pub fn toggle_queue_tools(&mut self) {
        self.automation.open = !self.automation.open;
        if self.automation.open {
            self.automation.date = TextEdit::new(local_time(
                self.automation.start.unwrap_or_else(|| now() + 3600),
            ));
        }
    }

    pub fn schedule(&mut self) {
        match parse_time(&self.automation.date.text, now()) {
            Ok(t) => {
                self.automation.start = Some(t);
                self.queue_paused = false;
                self.checkpoint_queue();
                self.success(format!("Queue scheduled for {}", local_time(t)));
            }
            Err(e) => self.warn(e),
        }
    }
    pub fn start_now(&mut self) {
        self.automation.start = None;
        self.queue_paused = false;
        self.pump();
    }
    pub fn batch_summary(&self, batch: Option<u64>) -> Summary {
        let mut stats = Summary::default();
        for job in self
            .jobs
            .iter()
            .filter(|j| j.lookup_file.is_none() && batch.is_none_or(|id| id == j.batch_id))
        {
            stats.skipped += job.control.skipped;
            match job.status {
                Status::Done => {
                    stats.done += 1;
                    stats.bytes = stats.bytes.saturating_add(job.control.saved_bytes);
                }
                Status::Failed(_) | Status::Interrupted => stats.failed += 1,
                Status::Cancelled => stats.skipped += 1,
                _ => {}
            }
        }
        stats
    }
    pub fn poll_automation(&mut self, clock: f64, tx: &mut Tx) -> bool {
        let mut changed = false;
        if let Some(t) = self.automation.start {
            let left = t.saturating_sub(now());
            if left == 0 {
                self.automation.start = None;
                self.pump();
                changed = true;
            } else {
                tx.wake_at(clock + left.min(60) as f64);
            }
        }
        if self.link.is_none() {
            return changed;
        }
        let Some((action, succeeded, all_done)) = self.take_completion() else {
            return changed;
        };
        self.checkpoint_queue();
        self.finish_queue(tx, action, succeeded, all_done);
        true
    }

    fn take_completion(&mut self) -> Option<(After, bool, bool)> {
        if self.active_jobs() > 0 {
            self.automation.active.extend(
                self.jobs
                    .iter()
                    .filter(|job| !job.is_finished())
                    .map(|j| j.id),
            );
            return None;
        }
        if self.automation.active.is_empty()
            || !self.pending_writes.is_empty()
            || self.is_finishing()
            || self.queue_saving
            || self.queue_error.is_some()
        {
            return None;
        }
        let active = std::mem::take(&mut self.automation.active);
        // Tags or lyrics fetched from the Library are not a queue that has finished.
        if !self.downloads().any(|job| active.contains(&job.id)) {
            return None;
        }
        let succeeded = self
            .jobs
            .iter()
            .any(|j| active.contains(&j.id) && j.status == Status::Done);
        let all_done = succeeded
            && self
                .jobs
                .iter()
                .filter(|j| active.contains(&j.id))
                .all(|j| j.status == Status::Done);
        let action = std::mem::take(&mut self.automation.after);
        (action != After::Nothing).then_some((action, succeeded, all_done))
    }

    fn finish_queue(&mut self, tx: &mut Tx, action: After, succeeded: bool, all_done: bool) {
        match action {
            After::Notify => {
                let summary = self.batch_summary(None).describe();
                self.success(format!("Queue finished. {summary}"));
                self.background_opt(move || {
                    notify_rust::Notification::new()
                        .summary("Flacora · Queue finished")
                        .body(&summary)
                        .show()
                        .err()
                        .map(|e| Msg::Error(format!("Notification unavailable: {e}")))
                });
            }
            After::Folder if succeeded => self.open_output(),
            After::Close
                if all_done
                    && self.editor.files.is_empty()
                    && !self.scanning
                    && !self.catalog.busy()
                    && !self.flac_checker.running()
                    && self.importing == 0
                    && self.url.text.trim().is_empty() =>
            {
                match self.save_queue_before_exit() {
                    Ok(()) => tx.close_window(),
                    Err(e) => self.error(e),
                }
            }
            After::Close => self.warn("Flacora stayed open because there is work to review."),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actions_wait_for_every_job_and_fire_only_once() {
        for action in [After::Folder, After::Close, After::Notify] {
            let mut app = crate::fixtures::app();
            app.automation.after = action;
            assert_eq!(app.take_completion(), None);
            crate::fixtures::job(
                &mut app,
                "nereus",
                "https://tidal.com/track/1",
                Status::Running,
            );
            crate::fixtures::job(
                &mut app,
                "nereus",
                "https://tidal.com/track/2",
                Status::Queued,
            );
            assert_eq!(app.take_completion(), None);
            app.jobs[0].status = Status::Done;
            assert_eq!(app.take_completion(), None);
            app.jobs[1].status = Status::Done;
            app.queue_saving = true;
            assert_eq!(app.take_completion(), None);
            app.queue_saving = false;
            assert_eq!(app.take_completion(), Some((action, true, true)));
            assert_eq!(app.take_completion(), None);
            assert_eq!(app.automation.after, After::Nothing);
        }
    }
    #[test]
    fn failed_or_cancelled_work_never_signals_a_clean_exit() {
        let mut app = crate::fixtures::app();
        app.automation.after = After::Close;
        crate::fixtures::job(
            &mut app,
            "nereus",
            "https://tidal.com/track/1",
            Status::Queued,
        );
        assert_eq!(app.take_completion(), None);
        app.jobs[0].status = Status::Cancelled;
        assert_eq!(app.take_completion(), Some((After::Close, false, false)));
    }
    #[test]
    fn a_library_lookup_alone_does_not_run_the_after_queue_action() {
        let mut app = crate::fixtures::app();
        app.automation.after = After::Close;
        crate::fixtures::job(&mut app, "lrclib", "https://tidal.com/track/1", Status::Running);
        app.jobs[0].lookup_file = Some("C:/Music/Golden.flac".into());
        assert_eq!(app.take_completion(), None);
        app.jobs[0].status = Status::Done;
        assert_eq!(app.take_completion(), None);
        assert_eq!(app.automation.after, After::Close);
    }
    #[test]
    fn schedules_are_local_and_cannot_run_in_the_past() {
        let t = now() + 7200;
        assert_eq!(parse_time(&local_time(t), now()).unwrap(), t - t % 60);
        assert!(parse_time(&local_time(t), t + 10).is_err());
        assert!(parse_time("bad time", now()).is_err());
    }
}
