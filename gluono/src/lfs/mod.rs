//! The LFS side: the `.lfsconfig` and `.gitattributes` files of a
//! repository, and the LFS state they give it.

mod git_attributes;
mod lfs_config;
mod lfs_state;

pub use git_attributes::parse_tracked_patterns;
pub use lfs_config::{LfsConfig, LfsStorageAddress};
pub use lfs_state::LfsState;
