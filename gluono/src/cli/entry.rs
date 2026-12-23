//! Parses the command line, reads the environment and runs a subcommand.

use std::env;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};

use crate::cli::{status, version};
use crate::constants::{
    DEV_GIT_CONFIG_FILE_NAME, DEV_ROOT_DIR_NAME, ENV_APPDATA, ENV_CARGO_MANIFEST_DIR, ENV_DEV_ROOT,
    ENV_HOME, ENV_LOCALAPPDATA, ENV_LOCALE_VARIABLES, ENV_USERDOMAIN, ENV_USERNAME,
    ENV_USERPROFILE, ENV_XDG_CACHE_HOME, ENV_XDG_CONFIG_HOME, ENV_XDG_STATE_HOME, GLUONO_COMMAND,
    SERVICE_DEV_PORT, SERVICE_PORT,
};
use crate::errors::Refusal;
use crate::platforms::{self, Platform, PlatformEnvironment, Roots};
use crate::words::{Language, Words};

/// Runs `gluono` with this process's arguments and environment.
pub fn entry() -> ExitCode {
    let arguments = match Arguments::try_parse() {
        Ok(arguments) => arguments,
        Err(error) => {
            // A closed standard output or error leaves nothing to report to.
            let _ = error.print();
            return ExitCode::from(u8::try_from(error.exit_code()).unwrap_or(1));
        }
    };
    match arguments.command {
        Command::Version => version::run(),
        Command::Status => match Invocation::read(arguments.is_dev) {
            Ok(invocation) => status::run(&invocation),
            Err(refusal) => {
                let words = Words::new(Language::from_locale_tags(&read_locale_tags()));
                print_error(&words.refusal(&refusal));
                ExitCode::FAILURE
            }
        },
    }
}

/// Prints lines to the standard output. A closed output drops them.
pub(super) fn print_lines(lines: &[String]) {
    let mut stdout = io::stdout().lock();
    for line in lines {
        if writeln!(stdout, "{line}").is_err() {
            return;
        }
    }
}

/// Prints a line to the standard error. A closed output drops it.
pub(super) fn print_error(line: &str) {
    let _ = writeln!(io::stderr().lock(), "{line}");
}

/// Returns the locale variables that are set, in the order that decides
/// the language.
fn read_locale_tags() -> Vec<String> {
    ENV_LOCALE_VARIABLES
        .iter()
        .filter_map(|name| read_string(name))
        .collect()
}

/// Returns the values the platforms place the roots with.
fn read_platform_environment() -> PlatformEnvironment {
    PlatformEnvironment {
        home: read_path(ENV_HOME),
        xdg_config_home: read_path(ENV_XDG_CONFIG_HOME),
        xdg_state_home: read_path(ENV_XDG_STATE_HOME),
        xdg_cache_home: read_path(ENV_XDG_CACHE_HOME),
        user_profile: read_path(ENV_USERPROFILE),
        app_data: read_path(ENV_APPDATA),
        local_app_data: read_path(ENV_LOCALAPPDATA),
        user_name: read_string(ENV_USERNAME),
        user_domain: read_string(ENV_USERDOMAIN),
    }
}

/// Returns the `--dev` root: `GLUONO_DEV_ROOT`, or `gluono_dev_root/` of the
/// checkout `cargo run` runs from.
fn read_dev_root() -> Result<PathBuf, Refusal> {
    let root = match read_path(ENV_DEV_ROOT) {
        Some(root) => root,
        None => read_path(ENV_CARGO_MANIFEST_DIR)
            .as_deref()
            .and_then(Path::parent)
            .map(|checkout| checkout.join(DEV_ROOT_DIR_NAME))
            .ok_or_else(Refusal::dev_root_unknown)?,
    };
    Ok(std::path::absolute(&root).unwrap_or(root))
}

/// Returns an environment variable as a path, or `None` when it is unset or
/// empty.
fn read_path(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// Returns an environment variable as text, or `None` when it is unset,
/// empty or not Unicode.
fn read_string(name: &str) -> Option<String> {
    env::var_os(name)
        .and_then(|value| value.into_string().ok())
        .filter(|value| !value.is_empty())
}

/// The values a subcommand runs with, read from the environment once.
pub(super) struct Invocation {
    /// The system's platform.
    pub(super) platform: Box<dyn Platform>,
    /// The roots, the checkout's under `--dev`.
    pub(super) roots: Roots,
    /// The service's port, 47322 under `--dev`.
    pub(super) service_port: u16,
    /// The file git reads as its global configuration under `--dev`.
    pub(super) git_global_config: Option<PathBuf>,
    /// The locale variables that are set, in the order that decides the
    /// language.
    pub(super) locale_tags: Vec<String>,
}

impl Invocation {
    /// Reads the environment, and places the roots of an installed Gluono or
    /// of `--dev`.
    fn read(is_dev: bool) -> Result<Self, Refusal> {
        let platform = platforms::current(read_platform_environment());
        let locale_tags = read_locale_tags();
        if is_dev {
            let dev_root = read_dev_root()?;
            Ok(Self {
                roots: Roots::dev(&dev_root),
                service_port: SERVICE_DEV_PORT,
                git_global_config: Some(dev_root.join(DEV_GIT_CONFIG_FILE_NAME)),
                platform,
                locale_tags,
            })
        } else {
            Ok(Self {
                roots: platform.roots()?,
                service_port: SERVICE_PORT,
                git_global_config: None,
                platform,
                locale_tags,
            })
        }
    }
}

/// The command line of `gluono`.
#[derive(Parser)]
#[command(name = GLUONO_COMMAND, about = "Large files of git repositories in your own storage, through Git LFS.")]
struct Arguments {
    /// Run against gluono_dev_root/ of the checkout and port 47322.
    #[arg(long = "dev")]
    is_dev: bool,

    #[command(subcommand)]
    command: Command,
}

/// The subcommands, one file of `cli/` each.
#[derive(Subcommand)]
enum Command {
    /// Print Gluono's version, the service, the configuration directory and git's setup.
    Status,
    /// Print Gluono's version.
    Version,
}
