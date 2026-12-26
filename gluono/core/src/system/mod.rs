//! Wrappers around the programs Gluono starts. No other module starts a
//! program.

mod git;
mod git_lfs;
mod icacls;
mod kill;
mod launchctl;
mod lsof;
mod netstat;
mod package_manager;
pub(crate) mod program;
mod reg;
mod ssh;
mod systemctl;
mod taskkill;
mod tasklist;

pub use git::{GitChangedFile, GitCommitChanges};
pub use git::{GitConfigEntry, GitIdentity, GitIndexEntry, GitOperator, GitRemote, GitUpstream};
pub use git::{GitListedObject, GitObjectHeader, GitPathCommit, GitScopedEntry};
pub use git_lfs::{GitLfsOperator, GitLfsProgress};
pub use icacls::restrict_to_account;
pub use kill::KillOperator;
pub use launchctl::LaunchctlOperator;
pub use lsof::LsofOperator;
pub use netstat::NetstatOperator;
pub use package_manager::{GitProgram, PackageManagerKind, PackageManagerOperator, command_text};
pub use program::run_launcher;
pub use reg::RegOperator;
pub use ssh::{SftpChannel, SftpCommand};
pub use systemctl::SystemctlOperator;
pub use taskkill::TaskkillOperator;
pub use tasklist::TasklistOperator;
