//! The progress of a running configure: the step it is in and the transfer
//! of a step that moves objects, written into what the service holds, sent
//! to the streams at most once per `CONTROL_PROGRESS_INTERVAL` while a
//! transfer runs, and a log line at each step's start and end.

use std::time::Instant;

use crate::constants::CONTROL_PROGRESS_INTERVAL;
use crate::lfs::{LfsConfigureEvent, LfsConfigureStep};
use crate::service::state_model::{JobKind, JobStep, repository_key};
use crate::service::state_store::ControlStore;
use crate::system::GitLfsProgress;

/// Returns the log line of a step's end: the step and its counts.
fn end_line(
    repository: &str,
    step: LfsConfigureStep,
    count: usize,
    transfer: Option<&GitLfsProgress>,
) -> String {
    let name = step.as_str();
    match step {
        LfsConfigureStep::Commit => format!("configure {repository} {name} end"),
        LfsConfigureStep::RemoveSettings => {
            format!("configure {repository} {name} end settings {count}")
        }
        LfsConfigureStep::Convert => format!("configure {repository} {name} end files {count}"),
        LfsConfigureStep::Upload | LfsConfigureStep::Push => {
            let (objects, bytes) = transfer.map_or((0, 0), |done| (done.objects, done.bytes));
            format!("configure {repository} {name} end objects {objects} bytes {bytes}")
        }
    }
}

/// The progress of one configure of a repository, on the configure's
/// blocking thread.
pub(super) struct ConfigureProgress<'a> {
    store: &'a ControlStore,
    host: String,
    /// The repository, as `owner/name`.
    repository: String,
    step: Option<LfsConfigureStep>,
    /// The step's last transfer progress.
    transfer: Option<GitLfsProgress>,
    /// The settings removed or the files converted.
    count: usize,
    /// The moment of the last document this progress sent.
    published_at: Option<Instant>,
}

impl<'a> ConfigureProgress<'a> {
    pub(super) fn new(store: &'a ControlStore, host: &str, repository: &str) -> Self {
        Self {
            store,
            host: host.to_owned(),
            repository: repository.to_owned(),
            step: None,
            transfer: None,
            count: 0,
            published_at: None,
        }
    }

    /// Writes an event of the run into the repository's job. A step's start
    /// and end are logged and sent at once, a transfer's progress at most
    /// once per `CONTROL_PROGRESS_INTERVAL`.
    pub(super) fn record(&mut self, event: LfsConfigureEvent<'_>) {
        match event {
            LfsConfigureEvent::Started(step) => {
                (self.step, self.transfer, self.count) = (Some(step), None, 0);
                self.store.log.write(&format!(
                    "configure {} {} start",
                    self.repository,
                    step.as_str()
                ));
                self.hold(None);
                self.publish();
            }
            LfsConfigureEvent::Transfer(progress) => {
                self.transfer = Some(progress);
                self.hold(Some(progress));
                let is_due = self
                    .published_at
                    .is_none_or(|published| published.elapsed() >= CONTROL_PROGRESS_INTERVAL);
                if is_due {
                    self.publish();
                }
            }
            LfsConfigureEvent::Committed => {}
            LfsConfigureEvent::SettingsRemoved(settings) => self.count = settings.len(),
            LfsConfigureEvent::Converted(files) => self.count = files.len(),
            LfsConfigureEvent::Ended(step) => {
                self.store.log.write(&end_line(
                    &self.repository,
                    step,
                    self.count,
                    self.transfer.as_ref(),
                ));
                self.publish();
            }
        }
    }

    /// Writes the step and a transfer's progress into the repository's job.
    fn hold(&self, transfer: Option<GitLfsProgress>) {
        let Some(step) = self.step else {
            return;
        };
        let key = repository_key(&self.host, &self.repository);
        self.store.change(|model| {
            if let Some(held) = model.repositories.get_mut(&key) {
                held.job = Some((
                    JobKind::Configure,
                    transfer.map(|progress| progress.percent()),
                ));
                held.job_step = Some((JobStep::Configure(step), transfer));
            }
        });
    }

    fn publish(&mut self) {
        self.store.publish_blocking();
        self.published_at = Some(Instant::now());
    }
}

#[cfg(test)]
// A test fails by panicking.
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;

    #[test]
    fn a_step_s_end_line_has_its_counts_and_no_address() {
        let pushed = GitLfsProgress {
            objects: 8984,
            objects_total: 8984,
            bytes: 3_100_000_000,
            rate: Some(1_600_000),
        };
        assert_eq!(
            end_line("acme/atlas", LfsConfigureStep::Push, 0, Some(&pushed)),
            "configure acme/atlas push end objects 8984 bytes 3100000000"
        );
        assert_eq!(
            end_line("acme/atlas", LfsConfigureStep::Upload, 0, None),
            "configure acme/atlas upload end objects 0 bytes 0"
        );
        assert_eq!(
            end_line("acme/atlas", LfsConfigureStep::Convert, 12, None),
            "configure acme/atlas convert end files 12"
        );
        assert_eq!(
            end_line("acme/atlas", LfsConfigureStep::RemoveSettings, 2, None),
            "configure acme/atlas remove_settings end settings 2"
        );
        assert_eq!(
            end_line("acme/atlas", LfsConfigureStep::Commit, 0, None),
            "configure acme/atlas commit end"
        );
    }
}
