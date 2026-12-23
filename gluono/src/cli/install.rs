//! `gluono install`: installs git and git-lfs when one is missing, writes
//! Gluono's git configuration file, includes it from the person's global
//! git configuration, and registers the service with the system's service
//! manager. It prints what it changes and asks once before it changes it.

use std::ffi::OsStr;
use std::path::Path;
use std::process::ExitCode;

use crate::cli::entry::{Invocation, confirm, print_error, print_lines, print_refusal};
use crate::cli::settings::{
    describe_config_error, describe_git_config_error, describe_registration_error, place_text,
};
use crate::cli::storage::block_on;
use crate::config::{ConfigReader, ConfigWriter, MachineConfig, Site};
use crate::constants::{SERVICE_PROBE_TIMEOUT, SERVICE_SUBCOMMAND};
use crate::control::{ServiceProbe, probe_service};
use crate::errors::{ProgramRunError, Refusal, RefusalCode, ServiceRegistrationError};
use crate::git_setup::{GitConfigRenderer, GitConfigRewriter, IncludeState, helper_command};
use crate::platforms::ServiceUnitPlace;
use crate::system::{
    GitLfsOperator, GitOperator, GitProgram, PackageManagerOperator, command_text,
};
use crate::words::Words;

/// Prints what an install changes, asks, then installs what is missing and
/// sets git up. Under `--dry-run` it prints and stops.
///
/// # Arguments
///
/// * `is_yes` - Whether the install goes ahead without a question.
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
                print_lines(&[words.word(
                    "install.dev_program_missing",
                    &[("program", program.name())],
                )]);
            }
        } else {
            match plan_programs(invocation, &words, &missing) {
                Ok(found) => manager = Some(found),
                Err(code) => return code,
            }
        }
    }
    let program = match std::env::current_exe() {
        Ok(program) => program,
        Err(error) => {
            print_error(&words.word("failure.program_path", &[("error", &error.to_string())]));
            return ExitCode::FAILURE;
        }
    };
    let (applier, helper) = match invocation
        .git_config_applier(&git)
        .and_then(|applier| Ok((applier, helper_command_of(invocation, &program)?)))
    {
        Ok(found) => found,
        Err(refusal) => {
            print_error(&words.refusal(&refusal));
            return ExitCode::FAILURE;
        }
    };
    let rendered =
        GitConfigRenderer::new(&document.sites, helper, invocation.service_port).render();
    let state = match applier.include_state() {
        Ok(state) => state,
        Err(error) => {
            print_error(&describe_git_config_error(&words, &error));
            return ExitCode::FAILURE;
        }
    };
    let mut lines = vec![words.word(
        "install.write_file",
        &[("path", &applier.gluono_config().display().to_string())],
    )];
    lines.extend(rendered.lines().map(|line| format!("    {line}")));
    let person_path = applier.person_config().display().to_string();
    let include_key = match state {
        IncludeState::Missing => "install.add_include",
        IncludeState::NotLast => "install.move_include",
        IncludeState::Last => "install.include_in_place",
    };
    lines.push(words.word(include_key, &[("path", &person_path)]));
    if state != IncludeState::Last {
        lines.extend(
            applier
                .include_section()
                .lines()
                .map(|line| format!("    {line}")),
        );
    }
    let service = if invocation.dev_root.is_some() {
        lines.push(words.word("install.dev_service", &[]));
        None
    } else {
        match service_plan(invocation, &program) {
            Ok(service) => {
                lines.extend(describe_service_plan(
                    &words,
                    &service,
                    document.is_start_at_login,
                ));
                Some(service)
            }
            Err(refusal) => {
                print_error(&words.refusal(&refusal));
                return ExitCode::FAILURE;
            }
        }
    };
    print_lines(&lines);
    if is_dry_run {
        return ExitCode::SUCCESS;
    }
    if let Err(code) = confirm(&words, &words.word("install.question", &[]), is_yes) {
        return code;
    }
    if let Some(manager) = &manager
        && let Err(code) = install_programs(&words, manager, &missing)
    {
        return code;
    }
    let writer = ConfigWriter::new(config_root, invocation.platform.as_ref());
    if let Err(error) = MachineConfig::open(&reader, &writer) {
        print_error(&describe_config_error(&words, &error));
        return ExitCode::FAILURE;
    }
    if let Err(error) = applier.install(&rendered) {
        print_error(&describe_git_config_error(&words, &error));
        return ExitCode::FAILURE;
    }
    print_lines(&[words.word("install.done", &[])]);
    match service {
        Some(service) => register_service(
            invocation,
            &words,
            &service,
            &program,
            document.is_start_at_login,
        ),
        None => ExitCode::SUCCESS,
    }
}

/// The service's registration an install writes: where it goes and its
/// text.
struct ServicePlan {
    place: ServiceUnitPlace,
    unit: String,
}

/// Returns where the service's registration goes and its text.
///
/// # Arguments
///
/// * `program` - The absolute path of this program, which the service runs.
///
/// # Errors
///
/// Returns the [`Refusal`] of a place or a text the platform cannot make.
fn service_plan(invocation: &Invocation, program: &Path) -> Result<ServicePlan, Refusal> {
    let platform = &invocation.platform;
    Ok(ServicePlan {
        place: platform.service_unit_place()?,
        unit: platform.render_service_unit(program)?,
    })
}

/// Describes what an install changes in the service's registration.
fn describe_service_plan(
    words: &Words,
    service: &ServicePlan,
    is_start_at_login: bool,
) -> Vec<String> {
    let place = place_text(&service.place);
    let key = match service.place {
        ServiceUnitPlace::File(_) => "install.service_file",
        ServiceUnitPlace::Task(_) => "install.service_task",
    };
    let mut lines = vec![words.word(key, &[("place", &place)])];
    lines.extend(service.unit.lines().map(|line| format!("    {line}")));
    let start_key = if is_start_at_login {
        "install.service_start_at_login_on"
    } else {
        "install.service_start_at_login_off"
    };
    lines.push(words.word(start_key, &[]));
    lines
}

/// Registers the service, sets its start at log in as `config.json` says,
/// and starts it unless Gluono's service answers on its port already. On a
/// system with no session of its service manager nothing is registered, and
/// the service is started as a process that outlives the install.
fn register_service(
    invocation: &Invocation,
    words: &Words,
    service: &ServicePlan,
    program: &Path,
    is_start_at_login: bool,
) -> ExitCode {
    let platform = &invocation.platform;
    let registered = platform
        .register_service(&service.unit)
        .and_then(|()| platform.set_service_start_at_login(is_start_at_login));
    let no_manager = match registered {
        Ok(()) => None,
        Err(ServiceRegistrationError::Refused(refusal))
            if refusal.code() == RefusalCode::ServiceManagerMissing =>
        {
            Some(refusal)
        }
        Err(ServiceRegistrationError::Refused(refusal)) => {
            print_lines(&[words.refusal(&refusal)]);
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            print_error(&describe_registration_error(words, &error));
            return ExitCode::FAILURE;
        }
    };
    let done_line = |key: &str| match &no_manager {
        Some(refusal) => words.word(
            "install.service_runs_no_login",
            &[("reason", &words.refusal(refusal))],
        ),
        None => words.word(key, &[]),
    };
    let probe = block_on(probe_service(
        invocation.service_port,
        SERVICE_PROBE_TIMEOUT,
    ))
    .unwrap_or(ServiceProbe::Nothing);
    if matches!(probe, ServiceProbe::Gluono { .. }) {
        print_lines(&[done_line("install.service_running")]);
        return ExitCode::SUCCESS;
    }
    let is_started_by_manager = match no_manager {
        Some(_) => Ok(false),
        None => platform.start_service(),
    };
    let started = match is_started_by_manager {
        Ok(true) => Ok(()),
        Ok(false) => platform
            .start_detached(program, &[OsStr::new(SERVICE_SUBCOMMAND)], &[])
            .map(drop)
            .map_err(ServiceRegistrationError::from),
        Err(error) => Err(error),
    };
    match started {
        Ok(()) => {
            print_lines(&[done_line("install.service_started")]);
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
        words.word(
            "install.programs_missing",
            &[("programs", &names.join(", "))],
        ),
        words.word("install.package_command", &[("command", &command)]),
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

/// Returns what writes Gluono's git configuration file again: the applier
/// and the helper's command an install writes. A failure is printed and
/// returned as the exit code.
pub(super) fn git_config_rewriter(
    invocation: &Invocation,
    words: &Words,
) -> Result<GitConfigRewriter, ExitCode> {
    let program = std::env::current_exe().map_err(|error| {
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
    Ok(GitConfigRewriter {
        applier,
        helper_command,
    })
}

/// Writes Gluono's git configuration file again from the sites, when
/// `gluono install` wrote it, and returns whether it did. A failure is
/// printed and returned as the exit code.
pub(super) fn rewrite_git_setup(
    invocation: &Invocation,
    words: &Words,
    sites: &[Site],
) -> Result<bool, ExitCode> {
    let rewriter = git_config_rewriter(invocation, words)?;
    rewriter
        .rewrite(sites, invocation.service_port)
        .map_err(|error| {
            print_error(&describe_git_config_error(words, &error));
            ExitCode::FAILURE
        })
}
