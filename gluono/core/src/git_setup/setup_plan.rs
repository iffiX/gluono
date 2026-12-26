//! The plan of `gluono init` and `gluono deinit`: each place they change,
//! a file, a registry value or the service manager's start at login, with
//! the lines they remove and the lines they add, as a diff shows them.
//! Composing a plan is pure.

use serde::Serialize;

use crate::constants::{
    GIT_SETUP_DIFF_CELLS_MAX, GIT_SETUP_START_AT_LOGIN_OFF, GIT_SETUP_START_AT_LOGIN_ON,
};

/// Returns the lines that change a text into another, in the order a diff
/// shows them: the lines the two share are left out, and in each run of
/// lines that differ the removed ones come before the added ones. A line is
/// compared without its `\n` or `\r\n`.
pub fn line_diff(before: &str, after: &str) -> Vec<PlanLine> {
    let old: Vec<&str> = before.lines().collect();
    let new: Vec<&str> = after.lines().collect();
    let prefix = old
        .iter()
        .zip(new.iter())
        .take_while(|(a, b)| a == b)
        .count();
    let old_rest = old.get(prefix..).unwrap_or_default();
    let new_rest = new.get(prefix..).unwrap_or_default();
    let suffix = old_rest
        .iter()
        .rev()
        .zip(new_rest.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let old_middle = old_rest.get(..old_rest.len() - suffix).unwrap_or_default();
    let new_middle = new_rest.get(..new_rest.len() - suffix).unwrap_or_default();
    middle_diff(old_middle, new_middle)
}

/// Returns the plan's lines of a file that is written whole: the diff of
/// its text before, empty for a file that does not exist, and after.
pub fn file_change(place: String, target: PlanTarget, before: &str, after: &str) -> PlanChange {
    PlanChange {
        place,
        target,
        lines: line_diff(before, after),
    }
}

/// Returns the word a plan writes for a start at login: `enabled` or
/// `disabled`, as the service managers name it.
pub fn start_at_login_word(is_start_at_login: bool) -> &'static str {
    if is_start_at_login {
        GIT_SETUP_START_AT_LOGIN_ON
    } else {
        GIT_SETUP_START_AT_LOGIN_OFF
    }
}

/// Returns the diff of two runs of lines that differ at both ends, from the
/// longest run of lines they share in order. Past `GIT_SETUP_DIFF_CELLS_MAX`
/// cells it shares none.
fn middle_diff(old: &[&str], new: &[&str]) -> Vec<PlanLine> {
    let removed = |text: &str| PlanLine::new(PlanLineKind::Removed, text);
    let added = |text: &str| PlanLine::new(PlanLineKind::Added, text);
    let width = new.len() + 1;
    let cells = (old.len() + 1).saturating_mul(width);
    if old.len().saturating_mul(new.len()) > GIT_SETUP_DIFF_CELLS_MAX {
        return old
            .iter()
            .map(|text| removed(text))
            .chain(new.iter().map(|text| added(text)))
            .collect();
    }
    // shared[i * width + j] is the length of the longest run of lines that
    // old[i..] and new[j..] share in order.
    let mut shared = vec![0_u32; cells];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            let value = if old.get(i) == new.get(j) {
                shared.get((i + 1) * width + j + 1).copied().unwrap_or(0) + 1
            } else {
                let below = shared.get((i + 1) * width + j).copied().unwrap_or(0);
                let right = shared.get(i * width + j + 1).copied().unwrap_or(0);
                below.max(right)
            };
            if let Some(cell) = shared.get_mut(i * width + j) {
                *cell = value;
            }
        }
    }
    let mut lines = Vec::new();
    let (mut i, mut j) = (0, 0);
    while let (Some(old_line), Some(new_line)) = (old.get(i), new.get(j)) {
        if old_line == new_line {
            i += 1;
            j += 1;
            continue;
        }
        let below = shared.get((i + 1) * width + j).copied().unwrap_or(0);
        let right = shared.get(i * width + j + 1).copied().unwrap_or(0);
        if below >= right {
            lines.push(removed(old_line));
            i += 1;
        } else {
            lines.push(added(new_line));
            j += 1;
        }
    }
    lines.extend(
        old.get(i..)
            .unwrap_or_default()
            .iter()
            .map(|text| removed(text)),
    );
    lines.extend(
        new.get(j..)
            .unwrap_or_default()
            .iter()
            .map(|text| added(text)),
    );
    lines
}

/// Whether a line of a plan is removed or added.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanLineKind {
    /// The line is removed: `-` in a diff.
    Removed,
    /// The line is added: `+` in a diff.
    Added,
}

/// One line a plan removes or adds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlanLine {
    /// Whether the line is removed or added.
    pub kind: PlanLineKind,
    /// The line's text, without its line end.
    pub text: String,
}

impl PlanLine {
    /// Returns a line of a plan.
    pub fn new(kind: PlanLineKind, text: &str) -> Self {
        Self {
            kind,
            text: text.to_owned(),
        }
    }
}

/// What a place of a plan is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanTarget {
    /// The person's global git configuration.
    PersonConfig,
    /// Gluono's own git configuration file.
    GluonoConfig,
    /// The service's registration: the systemd unit, the LaunchAgent or the
    /// `Run` value.
    Registration,
    /// The service manager's start at login of the service.
    StartAtLogin,
}

/// What a plan changes in one place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlanChange {
    /// The place as a person reads it: a file's path, or a registry value's
    /// key and name, or the name the service manager gives the start at
    /// login.
    pub place: String,
    /// What the place is.
    #[serde(skip)]
    pub target: PlanTarget,
    /// The lines removed and added, in the order of the diff.
    pub lines: Vec<PlanLine>,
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

    /// Returns the lines of a diff as `-text` and `+text`.
    fn signed(lines: &[PlanLine]) -> Vec<String> {
        lines
            .iter()
            .map(|line| match line.kind {
                PlanLineKind::Removed => format!("-{}", line.text),
                PlanLineKind::Added => format!("+{}", line.text),
            })
            .collect()
    }

    #[test]
    fn a_new_file_is_every_line_added_and_an_equal_one_is_no_line() {
        assert_eq!(signed(&line_diff("", "a\nb\n")), ["+a", "+b"]);
        assert_eq!(signed(&line_diff("a\nb\n", "")), ["-a", "-b"]);
        assert!(line_diff("a\nb\n", "a\nb\n").is_empty());
        assert!(line_diff("a\r\nb", "a\nb\n").is_empty());
    }

    #[test]
    fn the_lines_two_texts_share_are_left_out() {
        let before = "# head uninstall\n[a]\n\thelper = /old/gluono credential\n[b]\n\tc = d\n";
        let after = "# head deinit\n[a]\n\thelper = /new/gluono credential\n[b]\n\tc = d\n";
        assert_eq!(
            signed(&line_diff(before, after)),
            [
                "-# head uninstall",
                "+# head deinit",
                "-\thelper = /old/gluono credential",
                "+\thelper = /new/gluono credential",
            ]
        );
    }

    #[test]
    fn a_moved_include_shows_the_fewest_lines() {
        let before =
            "[user]\n\tname = S\n\n[include]\n\tpath = \"/g\"\n[credential]\n\thelper = store\n";
        let after =
            "[user]\n\tname = S\n[credential]\n\thelper = store\n\n[include]\n\tpath = \"/g\"\n";
        assert_eq!(
            signed(&line_diff(before, after)),
            [
                "+[credential]",
                "+\thelper = store",
                "-[credential]",
                "-\thelper = store"
            ]
        );
    }

    #[test]
    fn a_diff_past_the_cells_lists_every_line_of_the_part_that_differs() {
        let side = 2_001;
        let before: String = (0..side).map(|n| format!("a{n}\n")).collect();
        let after: String = (0..side).map(|n| format!("b{n}\n")).collect();
        let lines = line_diff(&before, &after);
        assert_eq!(lines.len(), 2 * side);
        assert!(
            lines[..side]
                .iter()
                .all(|l| l.kind == PlanLineKind::Removed)
        );
        assert!(lines[side..].iter().all(|l| l.kind == PlanLineKind::Added));
    }

    #[test]
    fn a_start_at_login_is_the_service_manager_s_word() {
        assert_eq!(start_at_login_word(true), "enabled");
        assert_eq!(start_at_login_word(false), "disabled");
    }
}
