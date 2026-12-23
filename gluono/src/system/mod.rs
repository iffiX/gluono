//! Wrappers around the programs Gluono starts. No other module starts a
//! program.

mod git;
mod git_lfs;
mod icacls;
mod launchctl;
mod package_manager;
mod powershell;
pub(crate) mod program;
mod schtasks;
mod systemctl;

pub use git::{GitConfigEntry, GitOperator};
pub use git::{GitListedObject, GitObjectHeader};
pub use git_lfs::GitLfsOperator;
pub use icacls::restrict_to_account;
pub use launchctl::LaunchctlOperator;
pub use package_manager::{GitProgram, PackageManagerKind, PackageManagerOperator, command_text};
pub use powershell::PowershellOperator;
pub use schtasks::{SchtasksOperator, is_task_disabled};
pub use systemctl::SystemctlOperator;
