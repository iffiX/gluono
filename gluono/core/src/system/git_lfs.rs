//! The git-lfs program: its version, and the progress line of its
//! transfers.

use std::ffi::OsStr;
use std::path::PathBuf;

use crate::constants::{
    ENV_GIT_CONFIG_GLOBAL, ENV_GIT_TERMINAL_PROMPT, SYSTEM_GIT_LFS_PROGRAM,
    SYSTEM_GIT_LFS_SIZE_UNITS, SYSTEM_PROGRAM_TIMEOUT,
};
use crate::errors::ProgramRunError;
use crate::system::program::{ProgramOutput, run_program};

/// Returns the version in `git-lfs version`'s output.
fn parse_version(stdout: &str) -> Option<String> {
    let line = stdout.lines().next()?;
    let version = line.strip_prefix("git-lfs/")?.split_whitespace().next()?;
    Some(version.to_owned())
}

/// Returns the progress a piece of git-lfs's output shows, or `None` for a
/// piece that is no whole progress line. The line is
/// `<words>: <percent>% (<done>/<total>), <size> | <rate>/s`, padded with
/// blanks and ended by a carriage return, and its last one ends in
/// `, done.` and a line feed. git's own progress lines write sizes in units
/// of 1024, as `MiB` and `bytes`, and are no such line.
pub(super) fn parse_progress(piece: &str) -> Option<GitLfsProgress> {
    let line = piece.trim_end();
    let line = line.strip_suffix(", done.").unwrap_or(line);
    let (_, measure) = line.rsplit_once(':')?;
    let (percent, rest) = measure.trim_start().split_once("% (")?;
    percent.parse::<u8>().ok()?;
    let (counts, sizes) = rest.split_once("), ")?;
    let (objects, objects_total) = counts.split_once('/')?;
    let (bytes, rate) = match sizes.split_once(" | ") {
        Some((bytes, rate)) => (bytes, Some(parse_size(rate.strip_suffix("/s")?)?)),
        None => (sizes, None),
    };
    Some(GitLfsProgress {
        objects: parse_digits(objects)?,
        objects_total: parse_digits(objects_total)?,
        bytes: parse_size(bytes)?,
        rate: rate.filter(|rate| *rate > 0),
    })
}

/// Returns a number of decimal digits alone.
fn parse_digits(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Returns the bytes of a size git-lfs prints, as `1.2 GB`: a number with
/// at most one point, a blank, and a unit of 1000.
fn parse_size(text: &str) -> Option<u64> {
    let (number, unit) = text.split_once(' ')?;
    let power = SYSTEM_GIT_LFS_SIZE_UNITS
        .iter()
        .position(|known| *known == unit)?;
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    parse_digits(whole)?;
    if !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let digits: u128 = format!("{whole}{fraction}").parse().ok()?;
    let unit = 1000_u128.checked_pow(u32::try_from(power).ok()?)?;
    let divisor = 10_u128.checked_pow(u32::try_from(fraction.len()).ok()?)?;
    u64::try_from(digits.checked_mul(unit)? / divisor).ok()
}

/// How far a transfer of git-lfs is, as its progress line shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GitLfsProgress {
    /// The objects done: transferred, or skipped as the server holds them.
    pub objects: u64,
    /// The objects counted so far. The count grows while git-lfs scans.
    pub objects_total: u64,
    /// The bytes done, to the three digits git-lfs prints.
    pub bytes: u64,
    /// The bytes a second, or `None` before git-lfs measured one.
    pub rate: Option<u64>,
}

impl GitLfsProgress {
    /// Returns the percentage of the objects done, from 0 to 100.
    pub fn percent(&self) -> u8 {
        if self.objects_total == 0 {
            return 0;
        }
        let percent =
            u128::from(self.objects.min(self.objects_total)) * 100 / u128::from(self.objects_total);
        u8::try_from(percent).unwrap_or(100)
    }
}

/// The driver of the git-lfs program.
#[derive(Debug, Clone)]
pub struct GitLfsOperator {
    global_config: Option<PathBuf>,
}

impl GitLfsOperator {
    /// Returns the driver of the git-lfs on the `PATH`.
    ///
    /// # Arguments
    ///
    /// * `global_config` - The file git-lfs reads as git's global
    ///   configuration in place of the person's, set under `--dev`.
    pub fn new(global_config: Option<PathBuf>) -> Self {
        Self { global_config }
    }

    /// Returns git-lfs's version, as `3.4.1`.
    ///
    /// # Errors
    ///
    /// * [`ProgramRunError::NotInstalled`] when git-lfs is not on the `PATH`.
    /// * [`ProgramRunError::UnexpectedOutput`] when the output names no
    ///   version.
    /// * Any other [`ProgramRunError`] when git-lfs failed to run.
    pub fn version(&self) -> Result<String, ProgramRunError> {
        let output = self
            .run(&["version"])?
            .into_success(SYSTEM_GIT_LFS_PROGRAM)?;
        parse_version(&output.stdout).ok_or_else(|| ProgramRunError::UnexpectedOutput {
            program: SYSTEM_GIT_LFS_PROGRAM.to_owned(),
        })
    }

    fn run(&self, arguments: &[&str]) -> Result<ProgramOutput, ProgramRunError> {
        let arguments: Vec<&OsStr> = arguments.iter().map(OsStr::new).collect();
        let mut environment: Vec<(&str, &OsStr)> = vec![(ENV_GIT_TERMINAL_PROMPT, OsStr::new("0"))];
        environment.extend(
            self.global_config
                .iter()
                .map(|path| (ENV_GIT_CONFIG_GLOBAL, path.as_os_str())),
        );
        run_program(
            SYSTEM_GIT_LFS_PROGRAM,
            &arguments,
            &environment,
            SYSTEM_PROGRAM_TIMEOUT,
        )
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

    #[test]
    fn the_version_is_read_from_the_output() {
        assert_eq!(
            parse_version("git-lfs/3.0.2 (GitHub; linux amd64; go 1.18.1)\n").unwrap(),
            "3.0.2"
        );
        assert_eq!(
            parse_version("git-lfs/3.4.1 (GitHub; windows amd64; go 1.21.7; git 6abb9ea5)\n")
                .unwrap(),
            "3.4.1"
        );
        assert_eq!(parse_version("git: 'lfs' is not a git command."), None);
    }

    /// Returns a progress of whole numbers.
    fn progress(objects: u64, total: u64, bytes: u64, rate: Option<u64>) -> GitLfsProgress {
        GitLfsProgress {
            objects,
            objects_total: total,
            bytes,
            rate,
        }
    }

    #[test]
    fn the_line_of_git_lfs_3_0_2_and_3_8_1_is_read() {
        let padding = " ".repeat(20);
        assert_eq!(
            parse_progress(&format!(
                "Uploading LFS objects:  45% (4040/8984), 1.2 GB | 3.1 MB/s{padding}\r"
            )),
            Some(progress(4040, 8984, 1_200_000_000, Some(3_100_000)))
        );
        assert_eq!(
            parse_progress("Uploading LFS objects: 100% (8984/8984), 3.1 GB | 1.6 MB/s, done.\n"),
            Some(progress(8984, 8984, 3_100_000_000, Some(1_600_000)))
        );
        assert_eq!(
            parse_progress("Uploading LFS objects:   0% (0/1), 0 B | 0 B/s      \r"),
            Some(progress(0, 1, 0, None))
        );
        assert_eq!(
            parse_progress("Uploading LFS objects:   7% (21/300), 512 KB | 999 B/s\r"),
            Some(progress(21, 300, 512_000, Some(999)))
        );
        assert_eq!(
            parse_progress("Subiendo objetos LFS:  50% (1/2), 10 MB | 2.5 MB/s\r"),
            Some(progress(1, 2, 10_000_000, Some(2_500_000)))
        );
    }

    #[test]
    fn a_line_with_no_rate_is_read_with_none() {
        assert_eq!(
            parse_progress("Uploading LFS objects: 100% (3/3), 30 MB, done.\n"),
            Some(progress(3, 3, 30_000_000, None))
        );
    }

    #[test]
    fn a_line_cut_in_the_middle_is_no_progress() {
        let line = "Uploading LFS objects:  45% (4040/8984), 1.2 GB | 3.1 MB/s";
        for end in 0..line.len() {
            let cut = &line[..end];
            let read = parse_progress(cut);
            let is_whole = cut.trim_end().ends_with("1.2 GB");
            assert_eq!(read.is_some(), is_whole, "{cut:?}: {read:?}");
        }
        assert_eq!(parse_progress("Uploading LFS objects:  45% (4040/89"), None);
        assert_eq!(
            parse_progress("Uploading LFS objects:  45% (4040/8984), 1.2 G"),
            None
        );
    }

    #[test]
    fn git_s_own_progress_lines_are_no_progress() {
        for line in [
            "Writing objects:  45% (4/9), 1.20 MiB | 3.00 MiB/s\r",
            "Writing objects: 100% (3/3), 250 bytes | 250.00 KiB/s, done.\n",
            "Counting objects: 100% (5/5), done.\n",
            "Compressing objects:   4% (9/202)\r",
            "Enumerating objects: 203, done.\n",
            "remote: Resolving deltas: 100% (1/1), done.\n",
            "To https://github.com/acme/atlas.git\n",
            "",
        ] {
            assert_eq!(parse_progress(line), None, "{line:?}");
        }
    }

    #[test]
    fn a_carriage_return_stream_gives_each_line_in_order() {
        let padding = " ".repeat(30);
        let stream = format!(
            "Uploading LFS objects:   0% (0/1), 0 B | 0 B/s{padding}\r\
             Uploading LFS objects:  33% (100/300), 25 MB | 0 B/s{padding}\r\
             Uploading LFS objects:  66% (200/300), 51 MB | 12 MB/s{padding}\r\
             Uploading LFS objects: 100% (300/300), 77 MB | 12 MB/s{padding}\r\
             Uploading LFS objects: 100% (300/300), 77 MB | 12 MB/s, done.\n\
             Enumerating objects: 5, done.\n\
             Writing objects: 100% (3/3), 400 bytes | 400.00 KiB/s, done.\n"
        );
        let read: Vec<GitLfsProgress> = stream
            .split_inclusive(['\r', '\n'])
            .filter_map(parse_progress)
            .collect();
        assert_eq!(
            read,
            vec![
                progress(0, 1, 0, None),
                progress(100, 300, 25_000_000, None),
                progress(200, 300, 51_000_000, Some(12_000_000)),
                progress(300, 300, 77_000_000, Some(12_000_000)),
                progress(300, 300, 77_000_000, Some(12_000_000)),
            ]
        );
        assert_eq!(
            read.iter().map(GitLfsProgress::percent).collect::<Vec<_>>(),
            vec![0, 33, 66, 100, 100]
        );
    }
}
