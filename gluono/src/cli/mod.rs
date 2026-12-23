//! The command line: all of the program's execution. `entry.rs` parses the
//! arguments and reads the environment, and each other file is one
//! subcommand.

mod credential;
mod entry;
mod install;
mod repo;
mod site;
mod status;
mod storage;
mod storage_add;
mod storage_forget;
mod storage_list;
mod uninstall;
mod version;

pub use entry::entry;
