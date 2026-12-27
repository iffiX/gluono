//! `gluono init`: installs git and git-lfs when one is missing, then sets
//! this account up: Gluono's git configuration file, its include in the
//! person's global git configuration, and the service's registration with
//! its start at login. It prints the plan, each place with the lines it
//! removes and adds, asks once, applies it and starts the service. A command
//! a person runs on an account that is not set up requires the same init
//! first.

use std::ffi::OsStr;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::cli::entry::{
    Invocation, ask_yes_on, confirm, is_color_shown, is_init_answerable, is_question_answerable,
    print_error, print_lines, print_refusal,
};
use crate::cli::settings::{
    describe_config_error, describe_git_config_error, describe_registration_error,
    describe_setup_error,
};
use crate::config::{ConfigDocument, ConfigReader, ConfigWriter, MachineConfig, Site};
use crate::constants::{
    SERVICE_SUBCOMMAND, WORDS_COLOR_ADDED, WORDS_COLOR_REMOVED, WORDS_COLOR_RESET,
};
use crate::errors::{AccountSetupError, ProgramRunError, Refusal, ServiceRegistrationError};
use crate::git_setup::{
    AccountSetup, GitConfigRewriter, InitPlan, PlanChange, PlanLineKind, helper_command,
    site_helper_settings,
};
use crate::service::is_service_running;
use crate::system::{
    GitLfsOperator, GitOperator, GitProgram, PackageManagerOperator, command_text,
    no_package_manager_refusal,
};
use crate::words::Words;

/// Prints the plan of an init, asks, then installs what is missing, applies
/// the plan and starts the service. Under `--dry-run` it prints and stops.
/// A plan with nothing to change asks nothing. With no terminal to answer
/// on and no `--yes`, it changes nothing: it starts the service of an
/// account that is set up, and prints that an account that is not set up
/// is not, and exits 1.
///
/// # Arguments
///
/// * `is_yes` - Whether the init goes ahead without a question.
/// * `is_dry_run` - Whether nothing is changed.
pub(super) fn run(invocation: &Invocation, is_yes: bool, is_dry_run: bool) -> ExitCode {
    let config_root = &invocation.roots.config_root;
    let reader = ConfigReader::new(config_root);
    let document = match reader.read_document() {
        Ok(document) => document.unwrap_or_default(),
        Err(error) => {
            print_error(&describe_config_error(&Words::new(), &error));
            return ExitCode::FAILURE;
        }
    };
    let words = Words::new();
    let git = GitOperator::new(invocation.git_global_config.clone());
    let git_lfs = GitLfsOperator::new(invocation.git_global_config.clone());
    let missing = missing_programs(&git, &git_lfs);
    let setup = match account_setup(invocation, &words) {
        Ok(setup) => setup,
        Err(code) => return code,
    };
    let plan = match read_plan(invocation, &setup, &document) {
        Ok(plan) => plan,
        Err(error) => {
            print_error(&describe_setup_error(&words, &error));
            return ExitCode::FAILURE;
        }
    };
    let is_installed = !missing.is_empty() && invocation.dev_root.is_none();
    let is_asked = plan.has_changes() || is_installed;
    if is_asked && !is_yes && !is_dry_run && !is_question_answerable() {
        return run_unanswered(invocation, &words, &setup, &plan, &missing);
    }
    let mut lines: Vec<String> = opening_line(&words, &plan).into_iter().collect();
    lines.extend(plan_lines(&plan.changes, is_color_shown()));
    print_lines(&lines);
    let mut manager = None;
    if !missing.is_empty() {
        if invocation.dev_root.is_some() {
            for program in &missing {
                print_lines(&[
                    words.word("init.dev_program_missing", &[("program", program.name())])
                ]);
            }
        } else {
            match plan_programs(invocation, &words, &missing) {
                Ok(found) => manager = Some(found),
                Err(code) => return code,
            }
        }
    }
    if invocation.dev_root.is_some() {
        print_lines(&[words.word("init.dev_service", &[])]);
    }
    if is_dry_run {
        return ExitCode::SUCCESS;
    }
    if is_asked && let Err(code) = confirm(&words, &words.word("init.question", &[]), is_yes) {
        return code;
    }
    if let Some(manager) = &manager
        && let Err(code) = install_programs(&words, manager, &missing)
    {
        return code;
    }
    apply_and_start(invocation, &words, &setup, &plan)
}

/// An init with a question and no terminal to answer it on: it changes
/// nothing. An account that is set up gets its service started; an account
/// that is not prints its opening line, and the missing programs, or the
/// refusal of a system with none of its package managers, and the failure
/// exit code is returned.
fn run_unanswered(
    invocation: &Invocation,
    words: &Words,
    setup: &AccountSetup,
    plan: &InitPlan,
    missing: &[GitProgram],
) -> ExitCode {
    if plan.is_set_up {
        return match &setup.program {
            Some(program) => start_service(invocation, words, program, plan.no_manager.as_ref()),
            None => {
                print_lines(&[words.word("init.dev_service", &[])]);
                ExitCode::SUCCESS
            }
        };
    }
    let mut lines = vec![words.word("init.not_set_up", &[])];
    if missing.is_empty() || invocation.dev_root.is_some() {
        print_lines(&lines);
        return ExitCode::FAILURE;
    }
    let platform = &invocation.platform;
    if PackageManagerOperator::find(platform.package_managers(), platform.is_sudo_needed())
        .is_none()
    {
        print_lines(&lines);
        return print_refusal(&no_package_manager_refusal(
            platform.package_managers(),
            missing,
        ));
    }
    let names: Vec<&str> = missing.iter().map(|program| program.name()).collect();
    lines.push(words.word("init.programs_missing", &[("programs", &names.join(", "))]));
    print_lines(&lines);
    ExitCode::FAILURE
}

/// Requires an init before a command, of an account that is not set up. On
/// a terminal with no `--yes`, it prints the plan's opening line, the plan
/// and the question to the standard error: a yes applies the plan and
/// starts the service, and the command then runs. A no, `--yes`, no
/// terminal, or a missing git or git-lfs refuses with
/// `account_not_set_up`, and the command does not run. A plan that cannot
/// be read lets the command run, which reports what it cannot read.
///
/// # Arguments
///
/// * `is_yes` - Whether the command was given `--yes`.
///
/// # Errors
///
/// Returns the exit code of the refusal, or of an init that failed.
pub(super) fn require_init(invocation: &Invocation, is_yes: bool) -> Result<(), ExitCode> {
    require_init_on(
        invocation,
        !is_yes && is_init_answerable(),
        &mut io::stdin().lock(),
        &mut io::stderr().lock(),
        true,
    )
}

/// [`require_init`] with the input the answer is read from and the output
/// the question is printed to.
///
/// # Arguments
///
/// * `is_answerable` - Whether a person can answer the question.
/// * `is_colored` - Whether the plan's lines are coloured for a terminal.
///
/// # Errors
///
/// Returns the exit code of the refusal, or of an init that failed.
fn require_init_on(
    invocation: &Invocation,
    is_answerable: bool,
    input: &mut dyn BufRead,
    output: &mut dyn Write,
    is_colored: bool,
) -> Result<(), ExitCode> {
    let Some((setup, plan)) = read_plan_quietly(invocation) else {
        return Ok(());
    };
    if plan.is_set_up {
        return Ok(());
    }
    let git = GitOperator::new(invocation.git_global_config.clone());
    let git_lfs = GitLfsOperator::new(invocation.git_global_config.clone());
    let refused = || print_refusal(&Refusal::account_not_set_up());
    if !is_answerable || !missing_programs(&git, &git_lfs).is_empty() {
        return Err(refused());
    }
    let words = Words::new();
    let mut lines = vec![words.word("init.not_set_up", &[])];
    lines.extend(plan_lines(&plan.changes, is_colored));
    for line in &lines {
        if writeln!(output, "{line}").is_err() {
            return Err(refused());
        }
    }
    let question = words.word(
        "answer.question",
        &[("question", &words.word("init.question", &[]))],
    );
    if !ask_yes_on(&question, input, output) {
        return Err(refused());
    }
    match apply_and_start(invocation, &words, &setup, &plan) {
        code if code == ExitCode::SUCCESS => Ok(()),
        code => Err(code),
    }
}

/// Returns what an init sets up and its plan, or `None` when a place cannot
/// be read. Nothing is printed.
fn read_plan_quietly(invocation: &Invocation) -> Option<(AccountSetup, InitPlan)> {
    let document = ConfigReader::new(&invocation.roots.config_root)
        .read_document()
        .ok()?
        .unwrap_or_default();
    let program = this_program(invocation).ok()?;
    let setup = setup_with(invocation, program).ok()?;
    let plan = read_plan(invocation, &setup, &document).ok()?;
    Some((setup, plan))
}

/// Reads the plan of an init for this account.
///
/// # Errors
///
/// Returns the [`AccountSetupError`] of [`AccountSetup::read_init_plan`].
fn read_plan(
    invocation: &Invocation,
    setup: &AccountSetup,
    document: &ConfigDocument,
) -> Result<InitPlan, AccountSetupError> {
    setup.read_init_plan(
        invocation.platform.as_ref(),
        &document.sites,
        document.service_ports(invocation.named_port),
        document.is_start_at_login,
    )
}

/// Returns the line a plan opens with: that this account's git does not use
/// Gluono, or that nothing changes. An account that is set up and has
/// changes, the lines an older Gluono wrote among them, gets none.
fn opening_line(words: &Words, plan: &InitPlan) -> Option<String> {
    if !plan.is_set_up {
        return Some(words.word("init.not_set_up", &[]));
    }
    (!plan.has_changes()).then(|| words.word("init.nothing", &[]))
}

/// Creates the configuration files a new machine lacks, applies an init's
/// plan, and starts the service. A failure is printed and returned as the
/// exit code.
fn apply_and_start(
    invocation: &Invocation,
    words: &Words,
    setup: &AccountSetup,
    plan: &InitPlan,
) -> ExitCode {
    let config_root = &invocation.roots.config_root;
    let platform = invocation.platform.as_ref();
    let reader = ConfigReader::new(config_root);
    let writer = ConfigWriter::new(config_root, platform);
    if let Err(error) = MachineConfig::open(&reader, &writer) {
        print_error(&describe_config_error(words, &error));
        return ExitCode::FAILURE;
    }
    if let Err(error) = setup.apply_init(platform, plan) {
        print_error(&describe_setup_error(words, &error));
        return ExitCode::FAILURE;
    }
    print_lines(&[words.word("init.done", &[])]);
    match &setup.program {
        Some(program) => start_service(invocation, words, program, plan.no_manager.as_ref()),
        None => ExitCode::SUCCESS,
    }
}

/// Returns the lines of a plan as the command line prints them: each place,
/// then each of its lines after `-` or `+`, in red or green on a terminal.
///
/// # Arguments
///
/// * `is_colored` - Whether the lines are coloured for a terminal.
pub(super) fn plan_lines(changes: &[PlanChange], is_colored: bool) -> Vec<String> {
    let mut lines = Vec::new();
    for change in changes {
        lines.push(change.place.clone());
        for line in &change.lines {
            let (sign, color) = match line.kind {
                PlanLineKind::Removed => ('-', WORDS_COLOR_REMOVED),
                PlanLineKind::Added => ('+', WORDS_COLOR_ADDED),
            };
            let text = if line.text.is_empty() {
                sign.to_string()
            } else {
                format!("{sign} {}", line.text)
            };
            lines.push(if is_colored {
                format!("{color}{text}{WORDS_COLOR_RESET}")
            } else {
                text
            });
        }
    }
    lines
}

/// Starts the service unless this account's service holds its lock: through
/// the service manager when it is registered, else as a process that
/// outlives the init. An account with no session of its service manager
/// gets the process, and its line names the refusal.
///
/// # Arguments
///
/// * `program` - The absolute path of the program `gluono`.
/// * `no_manager` - The refusal of an account with no session of its
///   service manager, or `None`.
fn start_service(
    invocation: &Invocation,
    words: &Words,
    program: &Path,
    no_manager: Option<&Refusal>,
) -> ExitCode {
    let platform = &invocation.platform;
    let done_line = |key: &str| match no_manager {
        Some(refusal) => words.word(
            "init.service_runs_no_login",
            &[("reason", &words.refusal(refusal))],
        ),
        None => words.word(key, &[]),
    };
    if is_service_running(&invocation.roots.state_root) {
        print_lines(&[done_line("init.service_running")]);
        return ExitCode::SUCCESS;
    }
    let is_started_by_manager = match no_manager {
        Some(_) => Ok(false),
        None => platform.start_service(),
    };
    let started = match is_started_by_manager {
        Ok(true) => Ok(()),
        Ok(false) => platform
            .start_detached(
                &platform.service_program(program),
                &[OsStr::new(SERVICE_SUBCOMMAND)],
                &[],
            )
            .map(drop)
            .map_err(ServiceRegistrationError::from),
        Err(error) => Err(error),
    };
    match started {
        Ok(()) => {
            print_lines(&[done_line("init.service_started")]);
            ExitCode::SUCCESS
        }
        Err(error) => {
            print_error(&describe_registration_error(words, &error));
            ExitCode::FAILURE
        }
    }
}

/// Returns git and git-lfs when they are missing from the `PATH`, or exit
/// with a failure when asked their version. macOS with no developer tools
/// has a `git` that does.
fn missing_programs(git: &GitOperator, git_lfs: &GitLfsOperator) -> Vec<GitProgram> {
    let is_missing = |version: Result<String, ProgramRunError>| {
        matches!(
            version,
            Err(ProgramRunError::NotInstalled { .. } | ProgramRunError::Failed { .. })
        )
    };
    let mut missing = Vec::new();
    if is_missing(git.version()) {
        missing.push(GitProgram::Git);
    }
    if is_missing(git_lfs.version()) {
        missing.push(GitProgram::GitLfs);
    }
    missing
}

/// Prints the missing programs and the command that installs them, and
/// returns the package manager that runs it.
///
/// # Errors
///
/// Returns the exit code when no package manager Gluono uses is installed.
fn plan_programs(
    invocation: &Invocation,
    words: &Words,
    missing: &[GitProgram],
) -> Result<PackageManagerOperator, ExitCode> {
    let names: Vec<&str> = missing.iter().map(|program| program.name()).collect();
    let platform = &invocation.platform;
    let Some(manager) =
        PackageManagerOperator::find(platform.package_managers(), platform.is_sudo_needed())
    else {
        return Err(print_refusal(&no_package_manager_refusal(
            platform.package_managers(),
            missing,
        )));
    };
    let command = command_text(&manager.install_command(missing));
    print_lines(&[
        words.word("init.programs_missing", &[("programs", &names.join(", "))]),
        words.word("init.package_command", &[("command", &command)]),
    ]);
    Ok(manager)
}

/// Runs the command that installs the missing programs, and checks that
/// they are there after it.
///
/// # Errors
///
/// Returns the exit code when the command failed or a program is still
/// missing.
fn install_programs(
    words: &Words,
    manager: &PackageManagerOperator,
    missing: &[GitProgram],
) -> Result<(), ExitCode> {
    if let Err(error) = manager.install(missing) {
        let command = command_text(&manager.install_command(missing));
        print_error(&words.word(
            "failure.program",
            &[("command", &command), ("error", &error.to_string())],
        ));
        return Err(ExitCode::FAILURE);
    }
    let git = GitOperator::new(None);
    let git_lfs = GitLfsOperator::new(None);
    match missing_programs(&git, &git_lfs).first() {
        Some(program) => Err(print_refusal(&Refusal::program_unavailable(program.name()))),
        None => Ok(()),
    }
}

/// Returns the command git runs as Gluono's credential helper: the
/// program's path, and the `--dev` root under `--dev`.
///
/// # Arguments
///
/// * `program` - The absolute path of this program.
///
/// # Errors
///
/// Returns a [`Refusal`] with the code `path_not_unicode` when a path is no
/// Unicode text.
fn helper_command_of(invocation: &Invocation, program: &Path) -> Result<String, Refusal> {
    let platform = &invocation.platform;
    let program_text = platform
        .git_path_text(program)
        .ok_or_else(|| Refusal::path_not_unicode(program))?;
    let dev_root_text = match &invocation.dev_root {
        Some(dev_root) => Some(
            platform
                .git_path_text(dev_root)
                .ok_or_else(|| Refusal::path_not_unicode(dev_root))?,
        ),
        None => None,
    };
    Ok(helper_command(&program_text, dev_root_text.as_deref()))
}

/// Returns what an init sets up for this account: the applier, the
/// helper's command and, unless under `--dev`, the program the service's
/// registration starts. A failure is printed and returned as the exit
/// code.
pub(super) fn account_setup(
    invocation: &Invocation,
    words: &Words,
) -> Result<AccountSetup, ExitCode> {
    let program = this_program(invocation).map_err(|error| {
        print_error(&words.word("failure.program_path", &[("error", &error.to_string())]));
        ExitCode::FAILURE
    })?;
    setup_with(invocation, program).map_err(|refusal| {
        print_error(&words.refusal(&refusal));
        ExitCode::FAILURE
    })
}

/// Returns the driver of git for a run of Gluono's own that reaches a site:
/// it gives git Gluono's credential helper for every site's HTTPS address,
/// whether git uses the site's sign-in or not. A helper that cannot be named
/// leaves the driver as git is configured.
pub(super) fn site_git(invocation: &Invocation, sites: &[Site]) -> GitOperator {
    let git = GitOperator::new(invocation.git_global_config.clone());
    if let Ok(program) = this_program(invocation)
        && let Ok(helper) = helper_command_of(invocation, &program)
    {
        git.set_settings(&site_helper_settings(sites, &helper));
    }
    git
}

/// Returns this program's console form, the one git runs as its helper.
///
/// # Errors
///
/// Returns the error of a program whose path the system does not tell.
fn this_program(invocation: &Invocation) -> io::Result<PathBuf> {
    std::env::current_exe().map(|program| invocation.platform.console_program(&program))
}

/// Returns what an init sets up for this account with the program git runs
/// as its helper.
///
/// # Errors
///
/// * A [`Refusal`] with the code `home_unknown` when no global git
///   configuration file is named.
/// * A [`Refusal`] with the code `path_not_unicode` when a path is no
///   Unicode text.
fn setup_with(invocation: &Invocation, program: PathBuf) -> Result<AccountSetup, Refusal> {
    let git = GitOperator::new(invocation.git_global_config.clone());
    let applier = invocation.git_config_applier(&git)?;
    let helper_command = helper_command_of(invocation, &program)?;
    Ok(AccountSetup {
        rewriter: GitConfigRewriter {
            applier,
            helper_command,
        },
        program: invocation.dev_root.is_none().then_some(program),
    })
}

/// Writes Gluono's git configuration file again from the sites, when
/// `gluono init` wrote it, and returns whether it did. A failure is
/// printed and returned as the exit code.
pub(super) fn rewrite_git_setup(
    invocation: &Invocation,
    words: &Words,
    sites: &[Site],
) -> Result<bool, ExitCode> {
    let setup = account_setup(invocation, words)?;
    setup
        .rewriter
        .rewrite(sites, invocation.read_service_ports())
        .map_err(|error| {
            print_error(&describe_git_config_error(words, &error));
            ExitCode::FAILURE
        })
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
    use std::collections::BTreeMap;
    use std::fs;
    use std::sync::Arc;

    use super::*;
    use crate::constants::DEV_GIT_CONFIG_FILE_NAME;
    use crate::platforms::{self, PlatformEnvironment, Roots};

    /// A `--dev` invocation on a scratch root, with the account's name that
    /// Windows restricts `secrets.json` to.
    fn dev_invocation(dev_root: &Path) -> Invocation {
        Invocation {
            roots: Roots::dev(dev_root),
            named_port: 23246,
            spare_ports: Vec::new(),
            git_global_config: Some(dev_root.join(DEV_GIT_CONFIG_FILE_NAME)),
            platform: Arc::from(platforms::current(PlatformEnvironment {
                user_name: std::env::var("USERNAME").ok(),
                user_domain: std::env::var("USERDOMAIN").ok(),
                ..PlatformEnvironment::default()
            })),
            dev_root: Some(dev_root.to_path_buf()),
            git_global_files: Vec::new(),
            site_addresses: None,
            known_hosts: None,
        }
    }

    /// Returns every file under a folder with its bytes.
    fn files_of(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut files = BTreeMap::new();
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files.extend(files_of(&path));
            } else {
                files.insert(path.clone(), fs::read(&path).unwrap());
            }
        }
        files
    }

    /// Requires an init before a command, with an answer when a person can
    /// give one, and returns whether the command runs and what was printed.
    fn require(invocation: &Invocation, is_answerable: bool, answer: &str) -> (bool, String) {
        let mut output = Vec::new();
        let is_run = require_init_on(
            invocation,
            is_answerable,
            &mut answer.as_bytes(),
            &mut output,
            false,
        )
        .is_ok();
        (is_run, String::from_utf8(output).unwrap())
    }

    /// Returns whether git and git-lfs run on this machine.
    fn has_git_lfs() -> bool {
        missing_programs(&GitOperator::new(None), &GitLfsOperator::new(None)).is_empty()
    }

    #[test]
    fn the_opening_line_names_an_account_not_set_up_and_one_with_nothing_to_change() {
        let scratch = tempfile::tempdir().unwrap();
        let invocation = dev_invocation(scratch.path());
        let setup = setup_with(&invocation, PathBuf::from("/usr/bin/gluono")).unwrap();
        let words = Words::new();
        let document = ConfigDocument::default();
        let plan = read_plan(&invocation, &setup, &document).unwrap();
        assert_eq!(
            opening_line(&words, &plan).as_deref(),
            Some("Git of this account does not use Gluono.")
        );
        setup
            .apply_init(invocation.platform.as_ref(), &plan)
            .unwrap();
        let plan = read_plan(&invocation, &setup, &document).unwrap();
        assert_eq!(
            opening_line(&words, &plan).as_deref(),
            Some("This account is set up, and nothing changes.")
        );
        let gluono = scratch.path().join("gluono.gitconfig");
        let text = fs::read_to_string(&gluono).unwrap();
        let older = format!("`gluono {}`", "uninstall");
        fs::write(&gluono, text.replace("`gluono deinit`", &older)).unwrap();
        let plan = read_plan(&invocation, &setup, &document).unwrap();
        assert!(plan.is_set_up && plan.has_changes());
        assert_eq!(opening_line(&words, &plan), None);
    }

    #[test]
    fn a_command_on_an_account_not_set_up_runs_after_a_yes_and_never_after_a_no() {
        if !has_git_lfs() {
            return;
        }
        let scratch = tempfile::tempdir().unwrap();
        let invocation = dev_invocation(scratch.path());
        let person = scratch.path().join(DEV_GIT_CONFIG_FILE_NAME);
        fs::write(&person, "[user]\n\tname = Sample\n").unwrap();
        let before = files_of(scratch.path());

        for answer in ["n\n", "no\n", "\n", ""] {
            let (is_run, printed) = require(&invocation, true, answer);
            assert!(!is_run, "{answer:?}");
            let lines: Vec<&str> = printed.lines().collect();
            assert_eq!(lines[0], "Git of this account does not use Gluono.");
            assert_eq!(lines[1], person.display().to_string());
            assert!(lines.contains(&"+ [include]"), "{printed}");
            assert!(printed.ends_with("Make these changes? [y/N] "), "{printed}");
            assert_eq!(files_of(scratch.path()), before, "{answer:?}");
        }

        let (is_run, printed) = require(&invocation, false, "y\n");
        assert!(!is_run);
        assert_eq!(printed, "");
        assert_eq!(files_of(scratch.path()), before);

        let (is_run, _) = require(&invocation, true, "y\n");
        assert!(is_run);
        assert!(fs::read_to_string(&person).unwrap().contains("[include]"));
        for is_answerable in [true, false] {
            let (is_run, printed) = require(&invocation, is_answerable, "");
            assert!(is_run);
            assert_eq!(printed, "");
        }
    }

    #[test]
    fn an_account_set_up_by_an_older_gluono_runs_its_command_with_no_question() {
        if !has_git_lfs() {
            return;
        }
        let scratch = tempfile::tempdir().unwrap();
        let invocation = dev_invocation(scratch.path());
        assert!(require(&invocation, true, "y\n").0);
        let gluono = scratch.path().join("gluono.gitconfig");
        let text = fs::read_to_string(&gluono).unwrap();
        let older = format!("`gluono {}`", "uninstall");
        fs::write(&gluono, text.replace("`gluono deinit`", &older)).unwrap();
        let before = files_of(scratch.path());
        let (is_run, printed) = require(&invocation, true, "n\n");
        assert!(is_run);
        assert_eq!(printed, "");
        assert_eq!(files_of(scratch.path()), before);
    }
}
