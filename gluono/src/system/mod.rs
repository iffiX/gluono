//! Wrappers around the programs Gluono starts. No other module starts a
//! program.

mod git;
mod git_lfs;
mod icacls;
pub(crate) mod program;

pub use git::GitOperator;
pub use git_lfs::GitLfsOperator;
pub use icacls::restrict_to_account;
