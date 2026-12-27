//! Parses the command line, reads the environment and runs a subcommand.

use std::env;
use std::error::Error;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use clap::{ArgMatches, CommandFactory, FromArgMatches, Parser, Subcommand};

use crate::cli::repo::{self, RepoCommand};
use crate::cli::settings::describe_config_error;
use crate::cli::settings::{self, SettingsCommand};
use crate::cli::storage::{self, StorageCommand};
use crate::cli::{credential, deinit, gui, init, serve};
use crate::config::{ConfigReader, ConfigWriter, MachineConfig, ServicePorts};
use crate::constants::{
    DEV_GIT_CONFIG_FILE_NAME, DEV_ROOT_DIR_NAME, ENV_APPDATA, ENV_CARGO_MANIFEST_DIR, ENV_DEV_ROOT,
    ENV_GIT_CONFIG_GLOBAL, ENV_HOME, ENV_LOCALAPPDATA, ENV_USERDOMAIN, ENV_USERNAME,
    ENV_USERPROFILE, ENV_XDG_CACHE_HOME, ENV_XDG_CONFIG_HOME, ENV_XDG_STATE_HOME,
    GIT_SETUP_FILE_NAME, GLUONO_COMMAND, GLUONO_VERSION, SERVICE_DEV_PORT, SERVICE_PORT,
    SFTP_KNOWN_HOSTS_PATH,
};
use crate::constants::{ENV_DEV_SERVICE_PORT, ENV_DEV_SERVICE_SPARE_PORTS, SERVICE_SPARE_PORTS};
use crate::errors::Refusal;
use crate::git_setup::{GitConfigApplier, choose_global_config, global_config_files};
use crate::platforms::{self, Platform, PlatformEnvironment, Roots};
use crate::sites::{
    SiteAddressBook, SiteAddresses, site_kind_addresses, site_kind_dev_variables, site_kinds,
};
use crate::system::GitOperator;
use crate::words::Words;

/// Runs `gluono` with this process's arguments and environment.
pub fn entry() -> ExitCode {
    let parsed = Arguments::command()
        .try_get_matches()
        .and_then(|matches| Arguments::from_arg_matches(&matches).map(|parsed| (parsed, matches)));
    let (arguments, matches) = match parsed {
        Ok(parsed) => parsed,
        Err(error) => {
            // A closed standard output or error leaves nothing to report to.
            let _ = error.print();
            return ExitCode::from(u8::try_from(error.exit_code()).unwrap_or(1));
        }
    };
    let is_yes = is_flag_given(&matches, FLAG_YES);
    let is_set_up_required = arguments.command.is_set_up_required();
    let is_dev = arguments.is_dev;
    let run_set_up = |run: &dyn Fn(&Invocation) -> ExitCode| {
        run_with_invocation(is_dev, |invocation| {
            if !is_set_up_required {
                return run(invocation);
            }
            match init::require_init(invocation, is_yes) {
                Ok(()) => run(invocation),
                Err(code) => code,
            }
        })
    };
    match arguments.command {
        Command::Credential { operation } => match Invocation::read(is_dev) {
            Ok(invocation) => credential::run(&invocation, &operation),
            Err(refusal) => print_refusal(&refusal),
        },
        Command::Init { is_yes, is_dry_run } => run_with_invocation(is_dev, |invocation| {
            init::run(invocation, is_yes, is_dry_run)
        }),
        Command::Deinit { is_yes, is_dry_run } => run_with_invocation(is_dev, |invocation| {
            deinit::run(invocation, is_yes, is_dry_run)
        }),
        Command::Repo { command } => run_set_up(&|invocation| repo::run(invocation, &command)),
        Command::Storage { command } => {
            run_set_up(&|invocation| storage::run(invocation, &command))
        }
        Command::Settings { command } => {
            run_set_up(&|invocation| settings::run(invocation, &command))
        }
        Command::Serve => run_with_invocation(is_dev, serve::run),
        Command::Gui => run_with_invocation(is_dev, gui::run),
    }
}

/// The id of every subcommand's `--yes`, its field's name.
const FLAG_YES: &str = "is_yes";

/// Returns whether a flag is given to the command or to any of its
/// subcommands.
///
/// # Arguments
///
/// * `id` - The flag's id, its field's name.
fn is_flag_given(matches: &ArgMatches, id: &str) -> bool {
    matches
        .try_get_one::<bool>(id)
        .ok()
        .flatten()
        .is_some_and(|is_given| *is_given)
        || matches
            .subcommand()
            .is_some_and(|(_, sub_matches)| is_flag_given(sub_matches, id))
}

/// Returns whether a person can answer the question of an init before a
/// command: the standard input and the standard error, where the question
/// is printed, are both a terminal.
pub(super) fn is_init_answerable() -> bool {
    io::stdin().is_terminal() && io::stderr().is_terminal()
}

/// Returns whether `gluono init` can ask its question: the standard input
/// is a terminal.
pub(super) fn is_question_answerable() -> bool {
    io::stdin().is_terminal()
}

/// Prints a refusal to the standard error, and returns the failure exit
/// code.
pub(super) fn print_refusal(refusal: &Refusal) -> ExitCode {
    print_error(&Words::new().refusal(refusal));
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

/// Prints a question to the standard output and returns whether the line
/// the person types is `y` or `yes`. The end of the standard input is a no.
fn ask_yes(question: &str) -> bool {
    ask_yes_on(question, &mut io::stdin().lock(), &mut io::stdout().lock())
}

/// Prints a question and returns whether the line read after it is `y` or
/// `yes`. The end of the input, and an output or input that fails, is a no.
///
/// # Arguments
///
/// * `input` - Where the answer is read.
/// * `output` - Where the question is printed.
pub(super) fn ask_yes_on(question: &str, input: &mut dyn BufRead, output: &mut dyn Write) -> bool {
    if write!(output, "{question}")
        .and_then(|()| output.flush())
        .is_err()
    {
        return false;
    }
    let mut answer = String::new();
    if input.read_line(&mut answer).is_err() {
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

/// Returns whether the lines of a plan are coloured: only when the
/// standard output is a terminal.
pub(super) fn is_color_shown() -> bool {
    io::stdout().is_terminal()
}

/// Returns this machine's configuration, its reader and writer, and the
/// command line's words, after creating the files a new machine lacks. A
/// failure is printed and returned as the exit code.
pub(super) fn open_machine(
    invocation: &Invocation,
) -> Result<(MachineConfig, ConfigReader, ConfigWriter<'_>, Words), ExitCode> {
    let config_root = &invocation.roots.config_root;
    let reader = ConfigReader::new(config_root);
    let writer = ConfigWriter::new(config_root, invocation.platform.as_ref());
    let words = Words::new();
    match MachineConfig::open(&reader, &writer) {
        Ok(machine) => Ok((machine, reader, writer, words)),
        Err(error) => {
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
/// refusal of an environment that places no root.
fn run_with_invocation(is_dev: bool, run: impl FnOnce(&Invocation) -> ExitCode) -> ExitCode {
    match Invocation::read(is_dev) {
        Ok(invocation) => run(&invocation),
        Err(refusal) => print_refusal(&refusal),
    }
}

/// Returns the base addresses of a test's fake of each site kind under
/// `--dev`, or `None` when no kind's variable is set.
fn read_dev_site_addresses() -> Option<SiteAddressBook> {
    let mut book = SiteAddressBook::new();
    for kind in site_kinds() {
        let (api_variable, web_variable) = site_kind_dev_variables(kind);
        let api = read_string(api_variable);
        let web = read_string(web_variable);
        if api.is_none() && web.is_none() {
            continue;
        }
        let own = site_kind_addresses(kind);
        book = book.with(
            kind,
            SiteAddresses {
                api: api.unwrap_or(own.api),
                web: web.unwrap_or(own.web),
            },
        );
    }
    (!book.is_empty()).then_some(book)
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
            .and_then(checkout_dev_root)
            .ok_or_else(Refusal::dev_root_unknown)?,
    };
    Ok(std::path::absolute(&root).unwrap_or(root))
}

/// Returns `gluono_dev_root/` at the top of the checkout whose crate
/// `gluono` is in `manifest_dir`, `gluono/core/` of the checkout.
fn checkout_dev_root(manifest_dir: &Path) -> Option<PathBuf> {
    manifest_dir
        .parent()
        .and_then(Path::parent)
        .map(|checkout| checkout.join(DEV_ROOT_DIR_NAME))
}

/// Returns the spare ports under `--dev`: the ports
/// `GLUONO_DEV_SERVICE_SPARE_PORTS` lists, else `SERVICE_SPARE_PORTS`.
fn read_dev_spare_ports() -> Vec<u16> {
    match read_string(ENV_DEV_SERVICE_SPARE_PORTS) {
        Some(list) => list
            .split(',')
            .filter_map(|port| port.trim().parse().ok())
            .collect(),
        None => SERVICE_SPARE_PORTS.to_vec(),
    }
}

/// Returns spare ports as `GLUONO_DEV_SERVICE_SPARE_PORTS` lists them,
/// separated by commas.
pub fn spare_ports_text(ports: &[u16]) -> String {
    ports
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(",")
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

/// Returns the person's `known_hosts` under the home folder: `HOME`, or
/// `USERPROFILE` on Windows.
fn read_known_hosts() -> Option<PathBuf> {
    let home = read_path(ENV_HOME).or_else(|| read_path(ENV_USERPROFILE))?;
    Some(
        SFTP_KNOWN_HOSTS_PATH
            .iter()
            .fold(home, |path, part| path.join(part)),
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
        named_port: invocation.named_port,
        spare_ports: invocation.spare_ports,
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
    /// The port repositories name, 23246 under `--dev` or the port
    /// `GLUONO_DEV_SERVICE_PORT` names.
    pub named_port: u16,
    /// The ports the service takes when its own port is held.
    pub spare_ports: Vec<u16>,
    /// The `--dev` root, or `None` for an installed Gluono.
    pub dev_root: Option<PathBuf>,
}

/// The values a subcommand runs with, read from the environment once.
pub(super) struct Invocation {
    /// The system's platform.
    pub(super) platform: Arc<dyn Platform>,
    /// The roots, the checkout's under `--dev`.
    pub(super) roots: Roots,
    /// The port repositories name, 23246 under `--dev` or the port
    /// `GLUONO_DEV_SERVICE_PORT` names.
    pub(super) named_port: u16,
    /// The ports the service takes when its own port is held.
    pub(super) spare_ports: Vec<u16>,
    /// The file git reads as its global configuration under `--dev`.
    pub(super) git_global_config: Option<PathBuf>,
    /// The `--dev` root, or `None` for an installed Gluono.
    pub(super) dev_root: Option<PathBuf>,
    /// The files git considers for its global configuration, from the
    /// environment, for a git without `git var GIT_CONFIG_GLOBAL`.
    pub(super) git_global_files: Vec<PathBuf>,
    /// The base addresses of a test's fake site, read under `--dev` alone.
    pub(super) site_addresses: Option<SiteAddressBook>,
    /// The person's `known_hosts`, read when an SFTP storage is added.
    pub(super) known_hosts: Option<PathBuf>,
}

impl Invocation {
    /// Reads the environment, and places the roots of an installed Gluono or
    /// of `--dev`.
    fn read(is_dev: bool) -> Result<Self, Refusal> {
        let platform: Arc<dyn Platform> = platforms::current(read_platform_environment()).into();
        if is_dev {
            let dev_root = read_dev_root()?;
            Ok(Self {
                roots: Roots::dev(&dev_root),
                named_port: read_string(ENV_DEV_SERVICE_PORT)
                    .and_then(|port| port.parse().ok())
                    .unwrap_or(SERVICE_DEV_PORT),
                spare_ports: read_dev_spare_ports(),
                git_global_config: Some(dev_root.join(DEV_GIT_CONFIG_FILE_NAME)),
                platform,
                dev_root: Some(dev_root),
                git_global_files: Vec::new(),
                site_addresses: read_dev_site_addresses(),
                known_hosts: read_known_hosts(),
            })
        } else {
            Ok(Self {
                roots: platform.roots()?,
                named_port: SERVICE_PORT,
                spare_ports: SERVICE_SPARE_PORTS.to_vec(),
                git_global_config: None,
                platform,
                dev_root: None,
                git_global_files: read_git_global_files(),
                site_addresses: None,
                known_hosts: read_known_hosts(),
            })
        }
    }

    /// Returns the port repositories name and the port this account's
    /// service listens on, read from `config.json`. A file that cannot be
    /// read gives the named port.
    pub(super) fn read_service_ports(&self) -> ServicePorts {
        ConfigReader::new(&self.roots.config_root)
            .read_service_ports(self.named_port)
            .unwrap_or(ServicePorts::unmoved(self.named_port))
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
    /// List and clone each site's repositories, sign in to sites, and configure and clean each repository's LFS.
    Repo {
        #[command(subcommand)]
        command: RepoCommand,
    },
    /// List, show, add, clean, purge and forget the storages of this machine.
    Storage {
        #[command(subcommand)]
        command: StorageCommand,
    },
    /// Print and change what the window's Settings page shows, check for an update, export and import.
    Settings {
        #[command(subcommand)]
        command: SettingsCommand,
    },
    /// Set this account's git up to use Gluono and start its service, installing git and git-lfs when missing.
    Init {
        /// Change without asking.
        #[arg(long = "yes")]
        is_yes: bool,
        /// Print what would change, and change nothing.
        #[arg(long = "dry-run")]
        is_dry_run: bool,
    },
    /// Remove Gluono from this account's git and remove its service. The program stays installed.
    Deinit {
        /// Remove without asking.
        #[arg(long = "yes")]
        is_yes: bool,
        /// Print what would be removed, and remove nothing.
        #[arg(long = "dry-run")]
        is_dry_run: bool,
    },
    /// Run the service on 127.0.0.1 in the foreground, until Ctrl+C.
    Serve,
    /// Open Gluono's window.
    Gui,
    /// git's credential helper: git runs `gluono credential get`.
    Credential {
        /// The operation git asks for: get, store or erase.
        operation: String,
    },
}

impl Command {
    /// Returns whether the command requires an account that is set up:
    /// each command a person uses Gluono through. `init` and `deinit` ask
    /// their own question, and git, the service manager and the window
    /// start `credential`, `serve` and `gui`.
    fn is_set_up_required(&self) -> bool {
        match self {
            Self::Repo { .. } | Self::Storage { .. } | Self::Settings { .. } => true,
            Self::Init { .. }
            | Self::Deinit { .. }
            | Self::Serve
            | Self::Gui
            | Self::Credential { .. } => false,
        }
    }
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
    use crate::constants::WORDS_ENGLISH_CATALOG;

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
    fn each_command_a_person_uses_requires_a_set_up_account_and_no_other() {
        let is_asked = |line: &[&str]| {
            Arguments::try_parse_from(line)
                .unwrap()
                .command
                .is_set_up_required()
        };
        for line in [
            &["gluono", "repo", "list"][..],
            &["gluono", "--dev", "storage", "list"],
            &["gluono", "settings", "show"],
        ] {
            assert!(is_asked(line), "{line:?}");
        }
        for line in [
            &["gluono", "init"][..],
            &["gluono", "deinit"],
            &["gluono", "serve"],
            &["gluono", "gui"],
            &["gluono", "credential", "get"],
        ] {
            assert!(!is_asked(line), "{line:?}");
        }
    }

    #[test]
    fn a_yes_at_any_depth_is_found_and_each_has_its_id() {
        let matches = |line: &[&str]| Arguments::command().try_get_matches_from(line).unwrap();
        let yes = matches(&["gluono", "storage", "clean", "nas", "--yes"]);
        assert!(is_flag_given(&yes, FLAG_YES));
        let dry_run = matches(&["gluono", "--dev", "storage", "clean", "nas", "--dry-run"]);
        assert!(!is_flag_given(&dry_run, FLAG_YES));
        assert!(!is_flag_given(
            &matches(&["gluono", "repo", "list"]),
            FLAG_YES
        ));
        let mut count = 0;
        for (path, command) in subcommands(&Arguments::command(), "gluono") {
            for argument in command.get_arguments() {
                let id = argument.get_id().as_str();
                if argument.get_long() == Some("yes") {
                    assert_eq!(id, FLAG_YES, "{path}");
                    count += 1;
                }
            }
        }
        assert!(count > 10, "{count}");
    }

    #[test]
    fn the_dev_root_is_at_the_top_of_the_checkout() {
        let root = checkout_dev_root(Path::new(env!("CARGO_MANIFEST_DIR"))).unwrap();
        assert_eq!(root.file_name().unwrap(), DEV_ROOT_DIR_NAME);
        let checkout = root.parent().unwrap();
        for file in ["Cargo.lock", "rust-toolchain.toml"] {
            assert!(checkout.join(file).is_file(), "{}", checkout.display());
        }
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

    #[test]
    fn no_old_top_level_name_parses() {
        for name in [
            "site", "lfs", "status", "update", "version", "export", "import",
        ] {
            let error = Arguments::try_parse_from([GLUONO_COMMAND, name, "--help"])
                .err()
                .unwrap_or_else(|| panic!("{name} parses"));
            assert_eq!(
                error.kind(),
                clap::error::ErrorKind::InvalidSubcommand,
                "{name}"
            );
        }
        for path in [
            &["repo", "site", "list"][..],
            &["repo", "lfs", "show"],
            &["settings", "show"],
        ] {
            let parsed = Arguments::try_parse_from(
                std::iter::once(GLUONO_COMMAND).chain(path.iter().copied()),
            );
            assert!(parsed.is_ok(), "{path:?}");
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
    fn the_catalog_holds_the_keys_the_command_line_names_and_no_other() {
        let english = keys_of(WORDS_ENGLISH_CATALOG);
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
        for key in &named {
            assert!(english.contains(key), "{key} is not in en.json");
        }
        let codes: BTreeSet<String> = crate::errors::RefusalCode::ALL
            .iter()
            .map(|code| format!("code.{}", code.as_str()))
            .collect();
        for key in &english {
            let base = key
                .strip_suffix(crate::constants::WORDS_ONE_SUFFIX)
                .or_else(|| key.strip_suffix("_missing"))
                .or_else(|| key.strip_suffix("_failed"))
                .unwrap_or(key);
            assert!(
                named.contains(key)
                    || named.contains(base)
                    || codes.contains(key)
                    || codes.contains(base),
                "{key} of en.json is named by no code"
            );
        }
    }
}
