//! The attributes files git applies to a repository, and the tracked
//! patterns they hold: every `.gitattributes` of the tree, each over its own
//! folder, and `.git/info/attributes` of a clone. git's order holds: a
//! deeper file wins over its parent, and `.git/info/attributes` over all.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::constants::{
    LFS_ATTRIBUTES_FILE_NAME, LFS_INFO_ATTRIBUTES_LABEL, LFS_INFO_ATTRIBUTES_NAME,
};
use crate::errors::{GitCommandError, RepositoryLfsError};
use crate::lfs::git_attributes::{filter_lines, tracked_patterns_of_lines};
use crate::lfs::line_pattern;
use crate::system::GitOperator;

/// Returns whether a path from the top folder names a `.gitattributes`
/// file.
pub fn is_attributes_path(path: &str) -> bool {
    path.rsplit('/').next() == Some(LFS_ATTRIBUTES_FILE_NAME)
}

/// Returns a file's text, or `None` when it does not exist.
fn read_optional(path: &Path) -> io::Result<Option<String>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Returns a pattern of a file in `folder` as a pattern of the top folder
/// that matches the same paths. A pattern with no `/` matches a name at any
/// depth under its folder, and any other is matched from its folder.
fn scoped_pattern(folder: &str, pattern: &str) -> String {
    if folder.is_empty() {
        return pattern.to_owned();
    }
    let mut scoped: String = folder
        .chars()
        .flat_map(|c| match c {
            '*' | '?' | '[' | '\\' => vec!['\\', c],
            _ => vec![c],
        })
        .collect();
    match pattern.strip_prefix('/') {
        Some(rest) => scoped.push_str(rest),
        None if pattern.contains('/') => scoped.push_str(pattern),
        None => {
            scoped.push_str("**/");
            scoped.push_str(pattern);
        }
    }
    scoped
}

/// A tracked pattern and the attributes file whose line sets it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrackedPattern {
    /// The pattern, as its line writes it: `*.blend`.
    pub pattern: String,
    /// The file, from the top folder: `.gitattributes`,
    /// `assets/.gitattributes` or `.git/info/attributes`.
    pub file: String,
}

impl TrackedPattern {
    /// Returns a pattern of the top folder's `.gitattributes`.
    pub fn top(pattern: &str) -> Self {
        Self {
            pattern: pattern.to_owned(),
            file: LFS_ATTRIBUTES_FILE_NAME.to_owned(),
        }
    }

    /// Returns whether the top folder's `.gitattributes` holds it, the file
    /// configuring LFS adds a pattern to.
    pub fn is_top(&self) -> bool {
        self.file == LFS_ATTRIBUTES_FILE_NAME
    }

    /// Returns the pattern as the window and the command line show it: a
    /// pattern of the top file alone, and any other with its folder, as
    /// `*.bin (assets/)`, or with `.git/info/attributes`.
    pub fn label(&self) -> String {
        if self.is_top() {
            return self.pattern.clone();
        }
        let place = self
            .file
            .strip_suffix(LFS_ATTRIBUTES_FILE_NAME)
            .unwrap_or(&self.file);
        format!("{} ({place})", self.pattern)
    }
}

/// The attributes files of a repository, in git's order: the top folder's
/// `.gitattributes` first, each folder's after its parent's, and
/// `.git/info/attributes` last.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LfsAttributeFiles {
    files: Vec<AttributeFile>,
}

impl LfsAttributeFiles {
    /// Returns the files of a tree.
    ///
    /// # Arguments
    ///
    /// * `files` - Each `.gitattributes` with its path from the top folder,
    ///   in any order.
    /// * `info` - The text of `.git/info/attributes`, or `None` without one.
    pub fn new(files: Vec<(String, String)>, info: Option<String>) -> Self {
        let mut files: Vec<AttributeFile> = files
            .into_iter()
            .filter(|(path, _)| is_attributes_path(path))
            .map(|(path, text)| {
                let folder = path
                    .strip_suffix(LFS_ATTRIBUTES_FILE_NAME)
                    .unwrap_or_default()
                    .to_owned();
                AttributeFile {
                    is_defining: folder.is_empty(),
                    path,
                    folder,
                    text,
                }
            })
            .collect();
        files.sort_by(|a, b| {
            let depth = |file: &AttributeFile| file.folder.matches('/').count();
            depth(a).cmp(&depth(b)).then_with(|| a.path.cmp(&b.path))
        });
        files.extend(info.map(|text| AttributeFile {
            path: LFS_INFO_ATTRIBUTES_LABEL.to_owned(),
            folder: String::new(),
            is_defining: true,
            text,
        }));
        Self { files }
    }

    /// Reads the attributes files git applies to a clone: each
    /// `.gitattributes` of the index and each untracked one no ignore rule
    /// names, from the working tree, and `.git/info/attributes`.
    ///
    /// # Errors
    ///
    /// * [`RepositoryLfsError::Git`] when git failed.
    /// * [`RepositoryLfsError::File`] when a file that exists cannot be read.
    pub fn read(git: &GitOperator, folder: &Path) -> Result<Self, RepositoryLfsError> {
        let paths = git.attributes_files(folder)?;
        let mut files = Vec::with_capacity(paths.len());
        for path in paths {
            let file = folder.join(&path);
            let text = read_optional(&file)
                .map_err(|source| RepositoryLfsError::File { path: file, source })?;
            if let Some(text) = text {
                files.push((path, text));
            }
        }
        let info_file = git
            .git_path(folder, LFS_INFO_ATTRIBUTES_NAME)
            .map_err(GitCommandError::from)?;
        let info = read_optional(&info_file).map_err(|source| RepositoryLfsError::File {
            path: info_file,
            source,
        })?;
        Ok(Self::new(files, info))
    }

    /// Returns the tracked patterns of every file, in git's order of the
    /// files and each file's order of lines. A pattern is tracked in a file
    /// when the file's last line of it sets `filter=lfs`, directly or
    /// through a macro of the top file or of `.git/info/attributes`.
    pub fn tracked_patterns(&self) -> Vec<TrackedPattern> {
        let macros = self.lfs_macros();
        self.files
            .iter()
            .flat_map(|file| {
                let lines = filter_lines(&file.text, &mut macros.clone(), false);
                tracked_patterns_of_lines(&lines)
                    .into_iter()
                    .map(|pattern| TrackedPattern {
                        pattern,
                        file: file.path.clone(),
                    })
            })
            .collect()
    }

    /// Returns an attributes file of the top folder that sets `attribute` to
    /// the number in `tracked` of the pattern that leaves a path's filter
    /// LFS, and leaves it unspecified where a line leaves the filter
    /// another. Its lines come in git's order, so git's last line decides as
    /// it does for the filter.
    ///
    /// # Arguments
    ///
    /// * `tracked` - What [`LfsAttributeFiles::tracked_patterns`] returned.
    pub fn numbered_lines(&self, tracked: &[TrackedPattern], attribute: &str) -> String {
        let macros = self.lfs_macros();
        let mut text = String::new();
        for file in &self.files {
            for (pattern, is_lfs) in filter_lines(&file.text, &mut macros.clone(), false) {
                if pattern.ends_with('/') {
                    continue;
                }
                let number = tracked
                    .iter()
                    .position(|found| found.pattern == pattern && found.file == file.path)
                    .filter(|_| is_lfs);
                let line = line_pattern(&scoped_pattern(&file.folder, &pattern));
                match number {
                    Some(number) => text.push_str(&format!("{line} {attribute}={number}\n")),
                    None => text.push_str(&format!("{line} !{attribute}\n")),
                }
            }
        }
        text
    }

    /// Returns the path of each file, as [`TrackedPattern::file`] names it,
    /// in git's order.
    pub fn paths(&self) -> Vec<&str> {
        self.files.iter().map(|file| file.path.as_str()).collect()
    }

    /// Returns the macros whose definition sets `filter=lfs`, from the top
    /// file and `.git/info/attributes`, the files git takes definitions
    /// from.
    pub fn lfs_macros(&self) -> BTreeSet<String> {
        let mut macros = BTreeSet::new();
        for file in self.files.iter().filter(|file| file.is_defining) {
            filter_lines(&file.text, &mut macros, true);
        }
        macros
    }
}

/// One attributes file.
#[derive(Debug, Clone, PartialEq, Eq)]
struct AttributeFile {
    /// The file, from the top folder, as [`TrackedPattern::file`] names it.
    path: String,
    /// The folder its patterns apply under, as `assets/`, empty for the top.
    folder: String,
    /// Whether its macro definitions count.
    is_defining: bool,
    /// Its text.
    text: String,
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

    fn files(list: &[(&str, &str)], info: Option<&str>) -> LfsAttributeFiles {
        LfsAttributeFiles::new(
            list.iter()
                .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
                .collect(),
            info.map(str::to_owned),
        )
    }

    fn labels(files: &LfsAttributeFiles) -> Vec<String> {
        files
            .tracked_patterns()
            .iter()
            .map(TrackedPattern::label)
            .collect()
    }

    #[test]
    fn a_sub_folder_s_pattern_is_tracked_with_its_folder() {
        let found = files(
            &[
                ("models/deep/.gitattributes", "*.npz filter=lfs\n"),
                ("assets/.gitattributes", "*.bin filter=lfs\n"),
                (".gitattributes", "*.bin filter=lfs\n"),
                ("notes.txt", "*.txt filter=lfs\n"),
            ],
            None,
        );
        assert_eq!(
            labels(&found),
            ["*.bin", "*.bin (assets/)", "*.npz (models/deep/)"]
        );
        assert!(found.tracked_patterns()[0].is_top());
        assert!(!found.tracked_patterns()[1].is_top());
    }

    #[test]
    fn a_top_macro_tracks_a_sub_folder_s_line_and_a_sub_folder_s_definition_does_not() {
        let found = files(
            &[
                (".gitattributes", "[attr]big filter=lfs diff=lfs\n"),
                (
                    "assets/.gitattributes",
                    "[attr]small filter=lfs\n*.ckpt big\n*.npz small\n",
                ),
            ],
            Some("*.info big\n"),
        );
        assert_eq!(
            labels(&found),
            ["*.ckpt (assets/)", "*.info (.git/info/attributes)"]
        );
    }

    #[test]
    fn a_line_that_unsets_a_parent_s_pattern_leaves_the_parent_s_pattern_tracked() {
        let found = files(
            &[
                (".gitattributes", "*.bin filter=lfs\n"),
                ("assets/.gitattributes", "*.bin -filter\n"),
            ],
            None,
        );
        assert_eq!(labels(&found), ["*.bin"]);
        let tracked = found.tracked_patterns();
        assert_eq!(
            found.numbered_lines(&tracked, "n"),
            "*.bin n=0\nassets/**/*.bin !n\n"
        );
    }

    #[test]
    fn numbered_lines_scope_each_pattern_to_its_folder_in_git_s_order() {
        let found = files(
            &[
                ("a b/[x]/.gitattributes", "/top.bin filter=lfs\n"),
                (
                    "a b/.gitattributes",
                    "sub/*.dat filter=lfs\n*.png filter=lfs\n",
                ),
                (".gitattributes", "*.psd filter=lfs\nraw/ filter=lfs\n"),
            ],
            Some("*.psd !filter\n"),
        );
        let tracked = found.tracked_patterns();
        assert_eq!(
            found.numbered_lines(&tracked, "n"),
            concat!(
                "*.psd n=0\n",
                "\"a b/sub/*.dat\" n=2\n",
                "\"a b/**/*.png\" n=3\n",
                "\"a b/\\\\[x]/top.bin\" n=4\n",
                "*.psd !n\n",
            )
        );
        assert_eq!(tracked[1].pattern, "raw/");
    }

    #[test]
    fn no_file_tracks_nothing() {
        assert!(files(&[], None).tracked_patterns().is_empty());
        assert_eq!(
            TrackedPattern::top("*.psd").label(),
            "*.psd",
            "a top pattern shows alone"
        );
    }
}
