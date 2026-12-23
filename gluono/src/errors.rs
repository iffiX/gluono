//! Every error kind of the crate `gluono`.

use std::io;
use std::path::{Path, PathBuf};

use crate::constants::ENV_DEV_ROOT;

/// Declares `RefusalCode` with its word and its list of every code.
macro_rules! refusal_codes {
    ($($(#[$doc:meta])* $variant:ident => $code:literal,)*) => {
        /// The code of a refusal. The catalogs word each code.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum RefusalCode {
            $($(#[$doc])* $variant,)*
        }

        impl RefusalCode {
            /// Every code, in declaration order.
            pub const ALL: &[RefusalCode] = &[$(RefusalCode::$variant,)*];

            /// Returns the code's `snake_case` word.
            pub fn as_str(self) -> &'static str {
                match self {
                    $(RefusalCode::$variant => $code,)*
                }
            }
        }
    };
}

refusal_codes! {
    /// A configuration file was written by a newer Gluono. Parameter `file`.
    ConfigFileNewer => "config_file_newer",
    /// A configuration file does not parse into its known shape. Parameters
    /// `file` and `line`.
    ConfigFileInvalid => "config_file_invalid",
    /// `--dev` has no root: no `GLUONO_DEV_ROOT` and no `cargo run`.
    /// Parameter `variable`.
    DevRootUnknown => "dev_root_unknown",
    /// The environment variable that places the home directory is not set.
    /// Parameter `variable`.
    HomeUnknown => "home_unknown",
    /// No package manager Gluono drives is on this system, and a program is
    /// missing. Parameter `programs`.
    PackageManagerUnknown => "package_manager_unknown",
    /// A program is still missing after its package was installed. Parameter
    /// `program`.
    ProgramMissing => "program_missing",
    /// The path of the program `gluono` or of Gluono's git configuration is
    /// no Unicode text, which git's configuration cannot name. Parameter
    /// `path`.
    PathNotUnicode => "path_not_unicode",
}

/// A failure a person reads and can act on: a code and its named parameters.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("refused: {}", .code.as_str())]
pub struct Refusal {
    code: RefusalCode,
    parameters: Vec<(&'static str, String)>,
}

impl Refusal {
    /// Refuses a configuration file written by a newer Gluono.
    pub fn config_file_newer(file: &Path) -> Self {
        Self::with_file(RefusalCode::ConfigFileNewer, file)
    }

    /// Refuses a configuration file that does not parse into its known shape.
    ///
    /// # Arguments
    ///
    /// * `line` - The line of the first fault, counted from 1.
    pub fn config_file_invalid(file: &Path, line: usize) -> Self {
        let mut refusal = Self::with_file(RefusalCode::ConfigFileInvalid, file);
        refusal.parameters.push(("line", line.to_string()));
        refusal
    }

    /// Refuses `--dev` without a root.
    pub fn dev_root_unknown() -> Self {
        Self {
            code: RefusalCode::DevRootUnknown,
            parameters: vec![("variable", ENV_DEV_ROOT.to_owned())],
        }
    }

    /// Refuses to place the roots without a home directory.
    ///
    /// # Arguments
    ///
    /// * `variable` - The environment variable that places the home directory.
    pub fn home_unknown(variable: &str) -> Self {
        Self {
            code: RefusalCode::HomeUnknown,
            parameters: vec![("variable", variable.to_owned())],
        }
    }

    /// Refuses to install missing programs without a package manager.
    ///
    /// # Arguments
    ///
    /// * `programs` - The missing programs, as `git, git-lfs`.
    pub fn package_manager_unknown(programs: &str) -> Self {
        Self {
            code: RefusalCode::PackageManagerUnknown,
            parameters: vec![("programs", programs.to_owned())],
        }
    }

    /// Refuses to go on with a program still missing after its install.
    pub fn program_missing(program: &str) -> Self {
        Self {
            code: RefusalCode::ProgramMissing,
            parameters: vec![("program", program.to_owned())],
        }
    }

    /// Refuses a path that git's configuration cannot name.
    pub fn path_not_unicode(path: &Path) -> Self {
        Self {
            code: RefusalCode::PathNotUnicode,
            parameters: vec![("path", path.display().to_string())],
        }
    }

    /// Returns the refusal's code.
    pub fn code(&self) -> RefusalCode {
        self.code
    }

    /// Returns the refusal's parameters, by name.
    pub fn parameters(&self) -> &[(&'static str, String)] {
        &self.parameters
    }

    fn with_file(code: RefusalCode, file: &Path) -> Self {
        Self {
            code,
            parameters: vec![("file", file.display().to_string())],
        }
    }
}

/// A failure to read or write `config.json` or `secrets.json`.
#[derive(Debug, thiserror::Error)]
pub enum ConfigFileError {
    /// The file is of a shape this Gluono refuses.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// The file could not be read.
    #[error("cannot read {}", .path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// The file could not be written.
    #[error("cannot write {}", .path.display())]
    Write {
        /// The file.
        path: PathBuf,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// The system gave no random bytes for a new machine key.
    #[error("cannot generate the machine key")]
    MachineKey(#[from] getrandom::Error),
}

/// A failure of a program that `system/` started.
#[derive(Debug, thiserror::Error)]
pub enum ProgramRunError {
    /// No program of that name is on the `PATH`.
    #[error("{program} is not installed")]
    NotInstalled {
        /// The program's name.
        program: String,
    },
    /// The program could not be started.
    #[error("cannot start {program}")]
    Start {
        /// The program's name.
        program: String,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// The program's exit could not be waited for.
    #[error("cannot wait for {program}")]
    Wait {
        /// The program's name.
        program: String,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// The program ran past its timeout and was stopped.
    #[error("{program} ran past its timeout")]
    TimedOut {
        /// The program's name.
        program: String,
    },
    /// The program exited with a failure status.
    #[error("{program} exited with status {code:?}")]
    Failed {
        /// The program's name.
        program: String,
        /// The exit code, or none when a signal ended the program.
        code: Option<i32>,
    },
    /// The program's output is not of the shape asked for.
    #[error("{program} printed an output of an unknown shape")]
    UnexpectedOutput {
        /// The program's name.
        program: String,
    },
}

/// A failure to read or write the person's git configuration or Gluono's own.
#[derive(Debug, thiserror::Error)]
pub enum GitConfigFileError {
    /// The file could not be read.
    #[error("cannot read {}", .path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// The cause.
        #[source]
        source: io::Error,
    },
    /// The file could not be written or deleted.
    #[error("cannot write {}", .path.display())]
    Write {
        /// The file.
        path: PathBuf,
        /// The cause.
        #[source]
        source: io::Error,
    },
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

    #[test]
    fn every_code_is_a_snake_case_word_listed_once() {
        let mut seen = Vec::new();
        for code in RefusalCode::ALL {
            let word = code.as_str();
            assert!(
                word.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
                "{word}"
            );
            assert!(!seen.contains(&word), "{word} listed twice");
            seen.push(word);
        }
    }

    #[test]
    fn a_refusal_names_its_file() {
        let refusal = Refusal::config_file_newer(Path::new("/scratch/config.json"));
        assert_eq!(refusal.code(), RefusalCode::ConfigFileNewer);
        assert_eq!(
            refusal.parameters(),
            &[("file", "/scratch/config.json".to_owned())]
        );
        assert_eq!(refusal.to_string(), "refused: config_file_newer");
    }
}
