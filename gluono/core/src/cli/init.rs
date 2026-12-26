//! `gluono init`: installs git and git-lfs when one is missing, then sets
//! this account up: Gluono's git configuration file, its include in the
//! person's global git configuration, and the service's registration with
//! its start at login. It prints the plan, each place with the lines it
//! removes and adds, asks once, applies it and starts the service.

use std::ffi::OsStr;
use std::path::Path;
use std::process::ExitCode;

use crate::cli::entry::{
    Invocation, confirm, is_color_shown, print_error, print_lines, print_refusal,
};
use crate::cli::settings::{
    describe_config_error, describe_git_config_error, describe_registration_error,
    describe_setup_error,
};
use crate::config::{ConfigReader, ConfigWriter, MachineConfig, Site};
use crate::constants::{
    SERVICE_SUBCOMMAND, WORDS_COLOR_ADDED, WORDS_COLOR_REMOVED, WORDS_COLOR_RESET,
};
use crate::errors::{ProgramRunError, Refusal, ServiceRegistrationError};
use crate::git_setup::{AccountSetup, GitConfigRewriter, PlanChange, PlanLineKind, helper_command};
use crate::service::is_service_running;
use crate::system::{
    GitLfsOperator, GitOperator, GitProgram, PackageManagerOperator, command_text,
};
use crate::words::Words;

/// Prints the plan of an init, asks, then installs what is missing, applies
/// the plan and starts the service. Under `--dry-run` it prints and stops.
/// A plan with nothing to change asks nothing.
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
    let setup = match account_setup(invocation, &words) {
        Ok(setup) => setup,
        Err(code) => return code,
    };
    let platform = invocation.platform.as_ref();
    let plan = match setup.read_init_plan(
        platform,
        &document.sites,
        document.service_ports(invocation.named_port),
        document.is_start_at_login,
    ) {
        Ok(plan) => plan,
        Err(error) => {
            print_error(&describe_setup_error(&words, &error));
            return ExitCode::FAILURE;
        }
    };
    let mut lines = plan_lines(&plan.changes, is_color_shown());
    if plan.changes.is_empty() {
        lines.push(words.word("init.nothing", &[]));
    }
    if invocation.dev_root.is_some() {
        lines.push(words.word("init.dev_service", &[]));
    }
    print_lines(&lines);
    if is_dry_run {
        return ExitCode::SUCCESS;
    }
    if (!plan.changes.is_empty() || manager.is_some())
        && let Err(code) = confirm(&words, &words.word("init.question", &[]), is_yes)
    {
        return code;
    }
    if let Some(manager) = &manager
        && let Err(code) = install_programs(&words, manager, &missing)
    {
        return code;
    }
    let writer = ConfigWriter::new(config_root, platform);
    if let Err(error) = MachineConfig::open(&reader, &writer) {
        print_error(&describe_config_error(&words, &error));
        return ExitCode::FAILURE;
    }
    if let Err(error) = setup.apply_init(platform, &plan) {
        print_error(&describe_setup_error(&words, &error));
        return ExitCode::FAILURE;
    }
    print_lines(&[words.word("init.done", &[])]);
    match &setup.program {
        Some(program) => start_service(invocation, &words, program, plan.no_manager.as_ref()),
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

/// Returns git and git-lfs when they are missing from the `PATH`.
fn missing_programs(git: &GitOperator, git_lfs: &GitLfsOperator) -> Vec<GitProgram> {
    let mut missing = Vec::new();
    if matches!(git.version(), Err(ProgramRunError::NotInstalled { .. })) {
        missing.push(GitProgram::Git);
    }
    if matches!(git_lfs.version(), Err(ProgramRunError::NotInstalled { .. })) {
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
        return Err(print_refusal(&Refusal::package_manager_unknown(
            &names.join(", "),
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
/// registration starts. The program is this program's console form, the
/// one git runs as its helper. A failure is printed and returned as the
/// exit code.
pub(super) fn account_setup(
    invocation: &Invocation,
    words: &Words,
) -> Result<AccountSetup, ExitCode> {
    let program = std::env::current_exe()
        .map(|program| invocation.platform.console_program(&program))
        .map_err(|error| {
            print_error(&words.word("failure.program_path", &[("error", &error.to_string())]));
            ExitCode::FAILURE
        })?;
    let refused = |refusal: Refusal| {
        print_error(&words.refusal(&refusal));
        ExitCode::FAILURE
    };
    let git = GitOperator::new(invocation.git_global_config.clone());
    let applier = invocation.git_config_applier(&git).map_err(refused)?;
    let helper_command = helper_command_of(invocation, &program).map_err(refused)?;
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
