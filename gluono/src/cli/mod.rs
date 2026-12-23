//! The command line: all of the program's execution. `entry.rs` parses the
//! arguments and reads the environment, and each other file is one
//! subcommand.

mod credential;
mod entry;
mod export;
mod gui;
mod import;
mod install;
mod lfs;
mod lfs_clean;
mod lfs_restore;
mod lfs_set;
mod lfs_show;
mod lfs_versions;
mod repo;
mod repo_clone;
mod repo_folder;
mod repo_list;
mod serve;
mod settings;
mod site;
mod status;
mod storage;
mod storage_add;
mod storage_clean;
mod storage_forget;
mod storage_list;
mod storage_show;
mod uninstall;
mod update;
mod version;

pub use entry::{WindowInvocation, entry, read_window_invocation};
