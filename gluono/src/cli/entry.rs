//! Parses the command line, reads the environment and runs a subcommand.

use std::env;
use std::error::Error;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand};

use crate::cli::export::{self, ExportArguments};
use crate::cli::import::{self, ImportArguments};
use crate::cli::lfs::{self, LfsCommand};
use crate::cli::repo::{self, RepoCommand};
use crate::cli::settings::{self, SettingsCommand};
use crate::cli::status::describe_config_error;
use crate::cli::storage::{self, StorageCommand};
use crate::cli::{credential, gui, install, serve, site, status, uninstall, update, version};
use crate::config::{ConfigReader, ConfigWriter, MachineConfig};
use crate::constants::ENV_DEV_SERVICE_PORT;
use crate::constants::{
    DEV_GIT_CONFIG_FILE_NAME, DEV_ROOT_DIR_NAME, ENV_APPDATA, ENV_CARGO_MANIFEST_DIR, ENV_DEV_ROOT,
    ENV_GIT_CONFIG_GLOBAL, ENV_HOME, ENV_LOCALAPPDATA, ENV_LOCALE_VARIABLES, ENV_USERDOMAIN,
    ENV_USERNAME, ENV_USERPROFILE, ENV_XDG_CACHE_HOME, ENV_XDG_CONFIG_HOME, ENV_XDG_STATE_HOME,
    GIT_SETUP_FILE_NAME, GLUONO_COMMAND, GLUONO_VERSION, SERVICE_DEV_PORT, SERVICE_PORT,
};
use crate::constants::{
    ENV_DEV_GITHUB_API_ADDRESS, ENV_DEV_GITHUB_WEB_ADDRESS, GITHUB_API_ADDRESS, GITHUB_WEB_ADDRESS,
};
use crate::errors::Refusal;
use crate::git_setup::{GitConfigApplier, choose_global_config, global_config_files};
use crate::platforms::{self, Platform, PlatformEnvironment, Roots};
use crate::sites::SiteAddresses;
use crate::system::GitOperator;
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
        Command::Credential { operation } => match Invocation::read(arguments.is_dev) {
            Ok(invocation) => credential::run(&invocation, &operation),
            Err(refusal) => {
                let words = Words::new(Language::from_locale_tags(&read_locale_tags()));
                print_error(&words.refusal(&refusal));
                ExitCode::FAILURE
            }
        },
        Command::Status => run_with_invocation(arguments.is_dev, status::run),
        Command::Install { is_yes, is_dry_run } => {
            run_with_invocation(arguments.is_dev, |invocation| {
                install::run(invocation, is_yes, is_dry_run)
            })
        }
        Command::Uninstall { is_yes, is_dry_run } => {
            run_with_invocation(arguments.is_dev, |invocation| {
                uninstall::run(invocation, is_yes, is_dry_run)
            })
        }
        Command::Site(site_arguments) => run_with_invocation(arguments.is_dev, |invocation| {
            site::run(invocation, &site_arguments)
        }),
        Command::Repo { command } => run_with_invocation(arguments.is_dev, |invocation| {
            repo::run(invocation, &command)
        }),
        Command::Storage { command } => run_with_invocation(arguments.is_dev, |invocation| {
            storage::run(invocation, &command)
        }),
        Command::Lfs { command } => run_with_invocation(arguments.is_dev, |invocation| {
            lfs::run(invocation, &command)
        }),
        Command::Settings { command } => run_with_invocation(arguments.is_dev, |invocation| {
            settings::run(invocation, &command)
        }),
        Command::Export(export_arguments) => run_with_invocation(arguments.is_dev, |invocation| {
            export::run(invocation, &export_arguments)
        }),
        Command::Import(import_arguments) => run_with_invocation(arguments.is_dev, |invocation| {
            import::run(invocation, &import_arguments)
        }),
        Command::Update => run_with_invocation(arguments.is_dev, update::run),
        Command::Serve => run_with_invocation(arguments.is_dev, serve::run),
        Command::Gui => run_with_invocation(arguments.is_dev, gui::run),
    }
}

/// Prints a refusal in the system's language to the standard error, and
/// returns the failure exit code.
pub(super) fn print_refusal(refusal: &Refusal) -> ExitCode {
    let words = Words::new(Language::from_locale_tags(&read_language_tags()));
    print_error(&words.refusal(refusal));
    ExitCode::FAILURE
}

/// Asks the one `[y/N]` question of a subcommand that changes this machine,
/// a repository or a storage. A yes, or `--yes`, goes on. Any other answer,
/// and the end of the standard input, prints that nothing changed and
/// returns the failure exit code.
///
/// # Arguments
///
/// * `question` - The question's words, without `[y/N]`.
/// * `is_yes` - Whether `--yes` was given, which asks nothing.
pub(super) fn confirm(words: &Words, question: &str, is_yes: bool) -> Result<(), ExitCode> {
    if is_yes || ask_yes(&words.word("answer.question", &[("question", question)])) {
        return Ok(());
    }
    print_lines(&[words.word("answer.cancelled", &[])]);
    Err(ExitCode::FAILURE)
}

/// Prints a question and returns whether the line the person types is `y`
/// or `yes`. The end of the standard input is a no.
fn ask_yes(question: &str) -> bool {
    let mut stdout = io::stdout().lock();
    if write!(stdout, "{question}")
        .and_then(|()| stdout.flush())
        .is_err()
    {
        return false;
    }
    let mut answer = String::new();
    if io::stdin().lock().read_line(&mut answer).is_err() {
        return false;
    }
    let answer = answer.trim();
    answer.eq_ignore_ascii_case("y") || answer.eq_ignore_ascii_case("yes")
}

/// Returns whether the progress of a push or a clone is printed: only when
/// the standard error is a terminal.
pub(super) fn is_progress_shown() -> bool {
    io::stderr().is_terminal()
}

/// Returns this machine's configuration, its reader and writer, and the
/// words of its language, after creating the files a new machine lacks. A
/// failure is printed and returned as the exit code.
pub(super) fn open_machine(
    invocation: &Invocation,
) -> Result<(MachineConfig, ConfigReader, ConfigWriter<'_>, Words), ExitCode> {
    let config_root = &invocation.roots.config_root;
    let reader = ConfigReader::new(config_root);
    let writer = ConfigWriter::new(config_root, invocation.platform.as_ref());
    match MachineConfig::open(&reader, &writer) {
        Ok(machine) => {
            let words = Words::new(Language::from_setting(
                machine.document.appearance.language,
                &invocation.locale_tags,
            ));
            Ok((machine, reader, writer, words))
        }
        Err(error) => {
            let words = Words::new(Language::from_locale_tags(&invocation.locale_tags));
            print_error(&describe_config_error(&words, &error));
            Err(ExitCode::FAILURE)
        }
    }
}

/// Returns an error and each of its causes, joined by `: `.
pub(super) fn error_chain(error: &dyn Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

/// Reads the environment and runs a subcommand with it, or prints the
/// refusal of an environment that places no root. The subcommand prints
/// words, so the system's language is read for it.
fn run_with_invocation(is_dev: bool, run: impl FnOnce(&Invocation) -> ExitCode) -> ExitCode {
    match Invocation::read(is_dev) {
        Ok(mut invocation) => {
            invocation.locale_tags = read_language_tags();
            run(&invocation)
        }
        Err(refusal) => print_refusal(&refusal),
    }
}

/// Returns the base addresses of a test's fake GitHub under `--dev`, or
/// `None` when neither variable is set.
fn read_dev_site_addresses() -> Option<SiteAddresses> {
    let api = read_string(ENV_DEV_GITHUB_API_ADDRESS);
    let web = read_string(ENV_DEV_GITHUB_WEB_ADDRESS);
    if api.is_none() && web.is_none() {
        return None;
    }
    Some(SiteAddresses {
        api: api.unwrap_or_else(|| GITHUB_API_ADDRESS.to_owned()),
        web: web.unwrap_or_else(|| GITHUB_WEB_ADDRESS.to_owned()),
    })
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

/// Returns the locale variables that are set, or the system's own locale
/// when none is, as on Windows and macOS. `gluono_gui` reads it the same
/// way. git's credential helper never reads the system's locale.
fn read_language_tags() -> Vec<String> {
    let tags = read_locale_tags();
    if tags.is_empty() {
        sys_locale::get_locale().into_iter().collect()
    } else {
        tags
    }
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

/// Returns the files git considers for its global configuration, read from
/// the environment by git's own rule.
fn read_git_global_files() -> Vec<PathBuf> {
    let home = read_path(ENV_HOME).or_else(|| read_path(ENV_USERPROFILE));
    global_config_files(
        read_path(ENV_GIT_CONFIG_GLOBAL).as_deref(),
        home.as_deref(),
        read_path(ENV_XDG_CONFIG_HOME).as_deref(),
    )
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

/// Returns what the window program runs with, read from this process's
/// environment.
///
/// # Arguments
///
/// * `is_dev` - Whether the window program runs against the `--dev` root.
///
/// # Errors
///
/// Returns a [`Refusal`] with the code `dev_root_unknown` or `home_unknown`
/// when the environment places no root.
pub fn read_window_invocation(is_dev: bool) -> Result<WindowInvocation, Refusal> {
    let invocation = Invocation::read(is_dev)?;
    Ok(WindowInvocation {
        platform_environment: read_platform_environment(),
        roots: invocation.roots,
        service_port: invocation.service_port,
        locale_tags: invocation.locale_tags,
        dev_root: invocation.dev_root,
    })
}

/// The values the window program runs with.
#[derive(Debug, Clone)]
pub struct WindowInvocation {
    /// The values the platform places the roots with.
    pub platform_environment: PlatformEnvironment,
    /// The roots, the checkout's under `--dev`.
    pub roots: Roots,
    /// The service's port, 23246 under `--dev` or the port
    /// `GLUONO_DEV_SERVICE_PORT` names.
    pub service_port: u16,
    /// The locale variables that are set, in the order that decides the
    /// language.
    pub locale_tags: Vec<String>,
    /// The `--dev` root, or `None` for an installed Gluono.
    pub dev_root: Option<PathBuf>,
}

/// The values a subcommand runs with, read from the environment once.
pub(super) struct Invocation {
    /// The system's platform.
    pub(super) platform: Arc<dyn Platform>,
    /// The roots, the checkout's under `--dev`.
    pub(super) roots: Roots,
    /// The service's port, 23246 under `--dev` or the port
    /// `GLUONO_DEV_SERVICE_PORT` names.
    pub(super) service_port: u16,
    /// The file git reads as its global configuration under `--dev`.
    pub(super) git_global_config: Option<PathBuf>,
    /// The locale variables that are set, in the order that decides the
    /// language, or the system's locale for a subcommand that prints words.
    pub(super) locale_tags: Vec<String>,
    /// The `--dev` root, or `None` for an installed Gluono.
    pub(super) dev_root: Option<PathBuf>,
    /// The files git considers for its global configuration, from the
    /// environment, for a git without `git var GIT_CONFIG_GLOBAL`.
    pub(super) git_global_files: Vec<PathBuf>,
    /// The base addresses of a test's fake site, read under `--dev` alone.
    pub(super) site_addresses: Option<SiteAddresses>,
}

impl Invocation {
    /// Reads the environment, and places the roots of an installed Gluono or
    /// of `--dev`.
    fn read(is_dev: bool) -> Result<Self, Refusal> {
        let platform: Arc<dyn Platform> = platforms::current(read_platform_environment()).into();
        let locale_tags = read_locale_tags();
        if is_dev {
            let dev_root = read_dev_root()?;
            Ok(Self {
                roots: Roots::dev(&dev_root),
                service_port: read_string(ENV_DEV_SERVICE_PORT)
                    .and_then(|port| port.parse().ok())
                    .unwrap_or(SERVICE_DEV_PORT),
                git_global_config: Some(dev_root.join(DEV_GIT_CONFIG_FILE_NAME)),
                platform,
                locale_tags,
                dev_root: Some(dev_root),
                git_global_files: Vec::new(),
                site_addresses: read_dev_site_addresses(),
            })
        } else {
            Ok(Self {
                roots: platform.roots()?,
                service_port: SERVICE_PORT,
                git_global_config: None,
                platform,
                locale_tags,
                dev_root: None,
                git_global_files: read_git_global_files(),
                site_addresses: None,
            })
        }
    }

    /// Returns the applier of Gluono's git configuration. The person's file
    /// is the `--dev` file, or the global file git names.
    ///
    /// # Errors
    ///
    /// * A [`Refusal`] with the code `home_unknown` when neither git nor the
    ///   environment names a global file.
    /// * A [`Refusal`] with the code `path_not_unicode` when the path of
    ///   Gluono's file is no Unicode text.
    pub(super) fn git_config_applier(
        &self,
        git: &GitOperator,
    ) -> Result<GitConfigApplier, Refusal> {
        let person_config = match &self.git_global_config {
            Some(file) => file.clone(),
            None => {
                let files = git
                    .global_config_files()
                    .unwrap_or_else(|_| self.git_global_files.clone());
                choose_global_config(&files).ok_or_else(|| Refusal::home_unknown(ENV_HOME))?
            }
        };
        let gluono_config = self.roots.config_root.join(GIT_SETUP_FILE_NAME);
        let gluono_config_text = self
            .platform
            .git_path_text(&gluono_config)
            .ok_or_else(|| Refusal::path_not_unicode(&gluono_config))?;
        Ok(GitConfigApplier::new(
            person_config,
            gluono_config,
            &gluono_config_text,
        ))
    }
}

/// The command line of `gluono`.
#[derive(Parser)]
#[command(
    name = GLUONO_COMMAND,
    version = GLUONO_VERSION,
    about = "Large files of git repositories in your own storage, through Git LFS."
)]
struct Arguments {
    /// Run against gluono_dev_root/ of the checkout and port 23246.
    #[arg(long = "dev")]
    is_dev: bool,

    #[command(subcommand)]
    command: Command,
}

/// The subcommands, one file of `cli/` each.
#[derive(Subcommand)]
enum Command {
    /// List, clone and choose the local folders of each site's repositories.
    Repo {
        #[command(subcommand)]
        command: RepoCommand,
    },
    /// Sign in to sites, list them and remove them.
    Site(site::SiteArguments),
    /// Add, list, show, clean and forget the storages of this machine.
    Storage {
        #[command(subcommand)]
        command: StorageCommand,
    },
    /// Configure the LFS of the repository you are in, and clean, list and restore its large files.
    Lfs {
        #[command(subcommand)]
        command: LfsCommand,
    },
    /// Print or change the language and the service's start at login.
    Settings {
        #[command(subcommand)]
        command: SettingsCommand,
    },
    /// Encrypt this machine's sites and storages, with their tokens and keys, into a text with a passphrase.
    Export(ExportArguments),
    /// Add the sites and storages of an export to this machine. The passphrase is read from standard input when the export is in a file, or asked for with no echo.
    Import(ImportArguments),
    /// Print Gluono's version, the service, the configuration directory and git's setup.
    Status,
    /// Print this machine's version and the latest release of Gluono on GitHub.
    Update,
    /// Print Gluono's version.
    Version,
    /// Install git and git-lfs when missing, set git up to use Gluono, and register the service.
    Install {
        /// Change without asking.
        #[arg(long = "yes")]
        is_yes: bool,
        /// Print what would change, and change nothing.
        #[arg(long = "dry-run")]
        is_dry_run: bool,
    },
    /// Remove Gluono's lines from git's configuration, and stop and remove the service.
    Uninstall {
        /// Remove without asking.
        #[arg(long = "yes")]
        is_yes: bool,
        /// Print what would be removed, and remove nothing.
        #[arg(long = "dry-run")]
        is_dry_run: bool,
    },
    /// git's credential helper: git runs `gluono credential get`.
    Credential {
        /// The operation git asks for: get, store or erase.
        operation: String,
    },
    /// Run the service on 127.0.0.1 in the foreground, until Ctrl+C.
    Serve,
    /// Open Gluono's window.
    Gui,
}

#[cfg(test)]
// A test fails by panicking.
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]
mod tests {
    use std::collections::BTreeSet;

    use clap::CommandFactory;

    use super::*;
    use crate::constants::{WORDS_CHINESE_CATALOG, WORDS_ENGLISH_CATALOG};

    /// Returns each subcommand of a command, at any depth, with its path.
    fn subcommands(command: &clap::Command, path: &str) -> Vec<(String, clap::Command)> {
        let mut found = Vec::new();
        for subcommand in command.get_subcommands() {
            let name = format!("{path} {}", subcommand.get_name());
            found.extend(subcommands(subcommand, &name));
            found.push((name, subcommand.clone()));
        }
        found
    }

    #[test]
    fn every_subcommand_and_option_has_a_row_in_the_help() {
        let root = Arguments::command();
        let found = subcommands(&root, GLUONO_COMMAND);
        assert!(found.len() > 25, "{}", found.len());
        for (path, command) in std::iter::once((GLUONO_COMMAND.to_owned(), root)).chain(found) {
            let has_about = command
                .get_about()
                .is_some_and(|about| !about.to_string().trim().is_empty());
            assert!(
                has_about || path == GLUONO_COMMAND,
                "{path} has no help row"
            );
            for argument in command.get_arguments() {
                let id = argument.get_id().as_str();
                if id == "help" || id == "version" {
                    continue;
                }
                let has_help = argument
                    .get_help()
                    .is_some_and(|help| !help.to_string().trim().is_empty());
                assert!(has_help, "{path} {id} has no help row");
            }
        }
    }

    /// Returns the keys of a catalog.
    fn keys_of(text: &str) -> BTreeSet<String> {
        let catalog: std::collections::BTreeMap<String, String> =
            serde_json::from_str(text).unwrap();
        catalog.into_keys().collect()
    }

    /// Returns each string literal of a text that reads as a key of a
    /// group of the catalog: `group.name`, lowercase letters and `_`.
    fn named_keys(text: &str, groups: &BTreeSet<String>) -> Vec<String> {
        text.split('"')
            .skip(1)
            .step_by(2)
            .filter(|literal| {
                literal.split_once('.').is_some_and(|(group, name)| {
                    groups.contains(group)
                        && !name.is_empty()
                        && literal
                            .chars()
                            .all(|c| c.is_ascii_lowercase() || c == '_' || c == '.')
                })
            })
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn every_key_the_command_line_names_is_in_the_catalogs() {
        let english = keys_of(WORDS_ENGLISH_CATALOG);
        let chinese = keys_of(WORDS_CHINESE_CATALOG);
        let groups: BTreeSet<String> = english
            .iter()
            .filter_map(|key| key.split_once('.').map(|(group, _)| group.to_owned()))
            .collect();
        let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src")
            .join("cli");
        let mut named = BTreeSet::new();
        for entry in std::fs::read_dir(folder).unwrap() {
            let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
            named.extend(named_keys(&text, &groups));
        }
        assert!(named.len() > 100, "{}", named.len());
        for key in named {
            assert!(english.contains(&key), "{key} is not in en.json");
            assert!(chinese.contains(&key), "{key} is not in zh-CN.json");
        }
    }
}
