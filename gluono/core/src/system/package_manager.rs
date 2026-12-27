//! The system's package manager: the one command that installs git or
//! git-lfs, run on this process's terminal.

use std::ffi::OsStr;

use crate::constants::{
    SYSTEM_APT_NAME, SYSTEM_APT_PROGRAM, SYSTEM_BREW_ADDRESS, SYSTEM_BREW_NAME,
    SYSTEM_BREW_PROGRAM, SYSTEM_DNF_PROGRAM, SYSTEM_GIT_LFS_PACKAGE, SYSTEM_GIT_LFS_PROGRAM,
    SYSTEM_GIT_PACKAGE, SYSTEM_GIT_PROGRAM, SYSTEM_PACKAGE_INSTALL_TIMEOUT, SYSTEM_PACMAN_PROGRAM,
    SYSTEM_PROGRAM_TIMEOUT, SYSTEM_SHELL_PROGRAM, SYSTEM_SUDO_PROGRAM, SYSTEM_WINGET_ADDRESS,
    SYSTEM_WINGET_GIT_LFS_PACKAGE, SYSTEM_WINGET_GIT_PACKAGE, SYSTEM_WINGET_PROGRAM,
    SYSTEM_ZYPPER_PROGRAM,
};
use crate::errors::{ProgramRunError, Refusal};
use crate::system::program::{run_attached, run_program};

/// Returns a command line as a person types it in a POSIX shell. An argument
/// with a character the shell reads is put in single quotes.
pub fn command_text(command: &[String]) -> String {
    command
        .iter()
        .map(|argument| {
            let is_plain = !argument.is_empty()
                && argument
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_./:=+,@%".contains(c));
            if is_plain {
                argument.clone()
            } else {
                format!("'{}'", argument.replace('\'', r"'\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A program Gluono needs on the `PATH`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitProgram {
    /// git.
    Git,
    /// git-lfs.
    GitLfs,
}

impl GitProgram {
    /// Returns the program's name, as `git-lfs`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Git => SYSTEM_GIT_PROGRAM,
            Self::GitLfs => SYSTEM_GIT_LFS_PROGRAM,
        }
    }
}

/// A package manager Gluono installs git and git-lfs with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageManagerKind {
    /// apt, on Debian and Ubuntu.
    Apt,
    /// dnf, on Fedora.
    Dnf,
    /// pacman, on Arch Linux.
    Pacman,
    /// zypper, on openSUSE.
    Zypper,
    /// Homebrew, on macOS.
    Homebrew,
    /// winget, on Windows.
    Winget,
}

impl PackageManagerKind {
    fn program(self) -> &'static str {
        match self {
            Self::Apt => SYSTEM_APT_PROGRAM,
            Self::Dnf => SYSTEM_DNF_PROGRAM,
            Self::Pacman => SYSTEM_PACMAN_PROGRAM,
            Self::Zypper => SYSTEM_ZYPPER_PROGRAM,
            Self::Homebrew => SYSTEM_BREW_PROGRAM,
            Self::Winget => SYSTEM_WINGET_PROGRAM,
        }
    }

    /// Returns the package manager's name, as `Homebrew`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Apt => SYSTEM_APT_NAME,
            Self::Homebrew => SYSTEM_BREW_NAME,
            _ => self.program(),
        }
    }

    /// Returns the page that installs the package manager, or `None` for a
    /// package manager that comes with its system.
    pub fn install_address(self) -> Option<&'static str> {
        match self {
            Self::Homebrew => Some(SYSTEM_BREW_ADDRESS),
            Self::Winget => Some(SYSTEM_WINGET_ADDRESS),
            Self::Apt | Self::Dnf | Self::Pacman | Self::Zypper => None,
        }
    }

    /// Returns the packages that install the programs. winget's git package
    /// includes git-lfs.
    fn packages(self, programs: &[GitProgram]) -> Vec<&'static str> {
        match self {
            Self::Winget if programs.contains(&GitProgram::Git) => vec![SYSTEM_WINGET_GIT_PACKAGE],
            Self::Winget => vec![SYSTEM_WINGET_GIT_LFS_PACKAGE],
            _ => programs
                .iter()
                .map(|program| match program {
                    GitProgram::Git => SYSTEM_GIT_PACKAGE,
                    GitProgram::GitLfs => SYSTEM_GIT_LFS_PACKAGE,
                })
                .collect(),
        }
    }
}

/// Returns the refusal of missing programs on a system where none of its
/// package managers is on the `PATH`. A system of one package manager
/// that has a page to install it from is refused with
/// `package_manager_missing`, which names that page. A system of several,
/// Linux, is refused with `package_manager_unknown`, which names them.
///
/// # Arguments
///
/// * `kinds` - The system's package managers.
/// * `programs` - The missing programs.
pub fn no_package_manager_refusal(
    kinds: &[PackageManagerKind],
    programs: &[GitProgram],
) -> Refusal {
    let names: Vec<&str> = programs.iter().map(|program| program.name()).collect();
    let programs = names.join(", ");
    if let [kind] = kinds
        && let Some(address) = kind.install_address()
    {
        return Refusal::package_manager_missing(&programs, kind.name(), address);
    }
    let managers: Vec<&str> = kinds.iter().map(|kind| kind.name()).collect();
    Refusal::package_manager_unknown(&programs, &managers.join(", "))
}

/// The driver of the system's package manager.
#[derive(Debug, Clone)]
pub struct PackageManagerOperator {
    kind: PackageManagerKind,
    is_sudo: bool,
}

impl PackageManagerOperator {
    /// Returns the driver of a package manager.
    ///
    /// # Arguments
    ///
    /// * `is_sudo` - Whether the command runs under sudo.
    pub fn new(kind: PackageManagerKind, is_sudo: bool) -> Self {
        Self { kind, is_sudo }
    }

    /// Returns the driver of the first package manager of a list that is on
    /// the `PATH`, or `None` when none is.
    ///
    /// # Arguments
    ///
    /// * `kinds` - The system's package managers, in the order they are
    ///   looked for.
    /// * `is_sudo` - Whether the command runs under sudo.
    pub fn find(kinds: &[PackageManagerKind], is_sudo: bool) -> Option<Self> {
        kinds
            .iter()
            .find(|kind| {
                let found = run_program(
                    kind.program(),
                    &[OsStr::new("--version")],
                    &[],
                    SYSTEM_PROGRAM_TIMEOUT,
                );
                !matches!(found, Err(ProgramRunError::NotInstalled { .. }))
            })
            .map(|kind| Self::new(*kind, is_sudo))
    }

    /// Returns the one command that installs the programs, program first. An
    /// apt command updates the package lists first, in the same sudo.
    pub fn install_command(&self, programs: &[GitProgram]) -> Vec<String> {
        let packages = self.kind.packages(programs);
        let mut command: Vec<String> = Vec::new();
        if self.is_sudo {
            command.push(SYSTEM_SUDO_PROGRAM.to_owned());
        }
        let program = self.kind.program().to_owned();
        let arguments: Vec<&str> = match self.kind {
            PackageManagerKind::Apt => {
                let script = format!(
                    "{program} update && {program} install -y {}",
                    packages.join(" ")
                );
                command.extend([SYSTEM_SHELL_PROGRAM.to_owned(), "-c".to_owned(), script]);
                return command;
            }
            PackageManagerKind::Dnf => vec!["install", "-y"],
            PackageManagerKind::Pacman => vec!["-S", "--needed", "--noconfirm"],
            PackageManagerKind::Zypper => vec!["--non-interactive", "install"],
            PackageManagerKind::Homebrew => vec!["install"],
            PackageManagerKind::Winget => vec!["install", "--exact", "--id"],
        };
        command.push(program);
        command.extend(arguments.iter().map(|argument| (*argument).to_owned()));
        command.extend(packages.iter().map(|package| (*package).to_owned()));
        if self.kind == PackageManagerKind::Winget {
            command.extend([
                "--accept-source-agreements".to_owned(),
                "--accept-package-agreements".to_owned(),
            ]);
        }
        command
    }

    /// Runs the command that installs the programs on this process's
    /// terminal.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when the package manager or sudo
    ///   is not on the `PATH`.
    /// * [`ProgramRunError::Failed`] when the command exits with a failure.
    /// * Any other [`ProgramRunError`] when it failed to run or ran past its
    ///   timeout.
    pub fn install(&self, programs: &[GitProgram]) -> Result<(), ProgramRunError> {
        let command = self.install_command(programs);
        let Some((program, arguments)) = command.split_first() else {
            return Ok(());
        };
        let arguments: Vec<&OsStr> = arguments.iter().map(OsStr::new).collect();
        run_attached(program, &arguments, SYSTEM_PACKAGE_INSTALL_TIMEOUT)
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
    use super::*;

    fn text_of(kind: PackageManagerKind, is_sudo: bool, programs: &[GitProgram]) -> String {
        command_text(&PackageManagerOperator::new(kind, is_sudo).install_command(programs))
    }

    #[test]
    fn each_package_manager_installs_with_one_command() {
        let both = [GitProgram::Git, GitProgram::GitLfs];
        assert_eq!(
            text_of(PackageManagerKind::Apt, true, &[GitProgram::GitLfs]),
            "sudo sh -c 'apt-get update && apt-get install -y git-lfs'"
        );
        assert_eq!(
            text_of(PackageManagerKind::Apt, false, &both),
            "sh -c 'apt-get update && apt-get install -y git git-lfs'"
        );
        assert_eq!(
            text_of(PackageManagerKind::Dnf, true, &both),
            "sudo dnf install -y git git-lfs"
        );
        assert_eq!(
            text_of(PackageManagerKind::Pacman, true, &both),
            "sudo pacman -S --needed --noconfirm git git-lfs"
        );
        assert_eq!(
            text_of(PackageManagerKind::Zypper, true, &[GitProgram::Git]),
            "sudo zypper --non-interactive install git"
        );
        assert_eq!(
            text_of(PackageManagerKind::Homebrew, false, &both),
            "brew install git git-lfs"
        );
    }

    fn refusal_text(kinds: &[PackageManagerKind], programs: &[GitProgram]) -> String {
        crate::words::Words::new().refusal(&no_package_manager_refusal(kinds, programs))
    }

    #[test]
    fn a_system_with_no_package_manager_is_told_what_installs_the_programs() {
        let both = [GitProgram::Git, GitProgram::GitLfs];
        assert_eq!(
            refusal_text(&[PackageManagerKind::Homebrew], &both),
            "git, git-lfs missing, and Homebrew is not installed. Install Homebrew from \
             https://brew.sh, then run gluono init again."
        );
        assert_eq!(
            refusal_text(&[PackageManagerKind::Winget], &both),
            "git, git-lfs missing, and winget is not installed. Install winget from \
             https://aka.ms/getwinget, then run gluono init again."
        );
        let linux = [
            PackageManagerKind::Apt,
            PackageManagerKind::Dnf,
            PackageManagerKind::Pacman,
            PackageManagerKind::Zypper,
        ];
        assert_eq!(
            refusal_text(&linux, &[GitProgram::GitLfs]),
            "git-lfs missing, and none of apt, dnf, pacman, zypper is installed. Install \
             git-lfs with this system's package manager, then run gluono init again."
        );
        let refusal = no_package_manager_refusal(&[PackageManagerKind::Homebrew], &both);
        assert_eq!(refusal.code().as_str(), "package_manager_missing");
        assert_eq!(
            no_package_manager_refusal(&linux, &both).code().as_str(),
            "package_manager_unknown"
        );
    }

    #[test]
    fn winget_installs_git_for_windows_or_git_lfs_alone() {
        assert_eq!(
            text_of(
                PackageManagerKind::Winget,
                false,
                &[GitProgram::Git, GitProgram::GitLfs]
            ),
            "winget install --exact --id Git.Git --accept-source-agreements --accept-package-agreements"
        );
        assert_eq!(
            text_of(PackageManagerKind::Winget, false, &[GitProgram::GitLfs]),
            "winget install --exact --id GitHub.GitLFS --accept-source-agreements --accept-package-agreements"
        );
    }

    #[test]
    fn an_argument_the_shell_reads_is_quoted() {
        let command = ["a b".to_owned(), "it's".to_owned(), String::new()];
        assert_eq!(command_text(&command), r"'a b' 'it'\''s' ''");
    }

    #[test]
    fn a_package_manager_missing_from_the_path_is_not_found() {
        assert!(PackageManagerOperator::find(&[], true).is_none());
    }
}
