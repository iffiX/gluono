//! The system's package manager: the one command that installs git or
//! git-lfs, run on this process's terminal.

use std::ffi::OsStr;

use crate::constants::{
    SYSTEM_APT_PROGRAM, SYSTEM_BREW_PROGRAM, SYSTEM_DNF_PROGRAM, SYSTEM_GIT_LFS_PACKAGE,
    SYSTEM_GIT_LFS_PROGRAM, SYSTEM_GIT_PACKAGE, SYSTEM_GIT_PROGRAM, SYSTEM_PACKAGE_INSTALL_TIMEOUT,
    SYSTEM_PACMAN_PROGRAM, SYSTEM_PROGRAM_TIMEOUT, SYSTEM_SHELL_PROGRAM, SYSTEM_SUDO_PROGRAM,
    SYSTEM_WINGET_GIT_LFS_PACKAGE, SYSTEM_WINGET_GIT_PACKAGE, SYSTEM_WINGET_PROGRAM,
    SYSTEM_ZYPPER_PROGRAM,
};
use crate::errors::ProgramRunError;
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
