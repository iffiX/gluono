//! The command line: all of the program's execution. `entry.rs` parses the
//! arguments and reads the environment, and each other file is one
//! subcommand.

mod credential;
mod deinit;
mod entry;
mod gui;
mod init;
mod repo;
mod repo_clone;
mod repo_folder;
mod repo_lfs;
mod repo_lfs_clean;
mod repo_lfs_restore;
mod repo_lfs_set;
mod repo_lfs_show;
mod repo_lfs_versions;
mod repo_list;
mod repo_site;
mod serve;
mod settings;
mod settings_export;
mod settings_import;
mod settings_set;
mod settings_show;
mod settings_update;
mod storage;
mod storage_add;
mod storage_clean;
mod storage_forget;
mod storage_list;
mod storage_purge;
mod storage_show;
mod storage_sign_in;
mod storage_trust;

pub use entry::{WindowInvocation, entry, read_window_invocation, spare_ports_text};
