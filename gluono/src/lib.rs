//! Gluono sets up the git already installed on a machine, so that a
//! repository's large files live in a storage the person chose, through Git
//! LFS and a service on `127.0.0.1`. This crate is that service, the command
//! line and git's credential helper.

#![forbid(unsafe_code)]

pub mod backends;
pub mod cli;
pub mod config;
pub mod constants;
pub mod control;
pub mod errors;
pub mod git_setup;
pub mod lfs;
pub mod platforms;
pub mod sites;
pub mod system;
pub mod words;
