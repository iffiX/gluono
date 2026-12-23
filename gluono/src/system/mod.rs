//! Wrappers around the programs Gluono starts. No other module starts a
//! program.

mod git;
mod git_lfs;
mod icacls;
mod package_manager;
pub(crate) mod program;

pub use git::{GitConfigEntry, GitOperator};
pub use git::{GitListedObject, GitObjectHeader};
pub use git_lfs::GitLfsOperator;
pub use icacls::restrict_to_account;
pub use package_manager::{GitProgram, PackageManagerKind, PackageManagerOperator, command_text};
