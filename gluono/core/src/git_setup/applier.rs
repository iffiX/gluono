//! Writes the person's git configuration: Gluono's own file, and one
//! `[include]` of it as the last section of the person's global file.
//! Deinit removes exactly that section and deletes Gluono's file.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::config::{ServicePorts, Site};
use crate::errors::GitConfigFileError;
use crate::git_setup::GitConfigRenderer;
use crate::system::GitConfigEntry;

/// Returns the files git considers for its global configuration, by git's own
/// rule: the file `GIT_CONFIG_GLOBAL` names, or the XDG file and then
/// `~/.gitconfig`. Used with a git older than `git var GIT_CONFIG_GLOBAL`.
///
/// # Arguments
///
/// * `git_config_global` - `GIT_CONFIG_GLOBAL`.
/// * `home` - The home directory.
/// * `xdg_config_home` - `XDG_CONFIG_HOME`.
pub fn global_config_files(
    git_config_global: Option<&Path>,
    home: Option<&Path>,
    xdg_config_home: Option<&Path>,
) -> Vec<PathBuf> {
    if let Some(file) = git_config_global {
        return vec![file.to_path_buf()];
    }
    let Some(home) = home else {
        return Vec::new();
    };
    let xdg = match xdg_config_home {
        Some(directory) => directory.join("git").join("config"),
        None => home.join(".config").join("git").join("config"),
    };
    vec![xdg, home.join(".gitconfig")]
}

/// Returns the file git writes as its global configuration: `~/.gitconfig`,
/// unless only the XDG file exists.
///
/// # Arguments
///
/// * `files` - The files of [`global_config_files`] or of `git var`: the XDG
///   file first when there are two.
pub fn choose_global_config(files: &[PathBuf]) -> Option<PathBuf> {
    match files {
        [xdg, user] if !user.exists() && xdg.exists() => Some(xdg.clone()),
        _ => files.last().cloned(),
    }
}

/// Returns the include section of Gluono's file, as the person's file holds it.
///
/// # Arguments
///
/// * `gluono_config` - The path of Gluono's file, as git's configuration
///   names a path.
pub fn include_section(gluono_config: &str) -> String {
    let escaped = gluono_config.replace('\\', r"\\").replace('"', "\\\"");
    format!("[include]\n\tpath = \"{escaped}\"\n")
}

/// Returns the helpers git uses for an address, in order: every
/// `credential.helper` and `credential.<url>.helper` entry, an empty value
/// clearing the ones before it.
pub fn credential_helpers_for<'a>(
    entries: &'a [GitConfigEntry],
    url: &str,
) -> Vec<&'a GitConfigEntry> {
    let keys = [
        "credential.helper".to_owned(),
        format!("credential.{url}.helper"),
        format!("credential.{url}/.helper"),
    ];
    let mut helpers = Vec::new();
    for entry in entries.iter().filter(|entry| keys.contains(&entry.key)) {
        match entry.value.as_deref() {
            None | Some("") => helpers.clear(),
            Some(_) => helpers.push(entry),
        }
    }
    helpers
}

/// Returns the generic `credential.helper` entries git reads after the last
/// entry of Gluono's file. Each of them receives every `store` of Gluono's
/// addresses.
///
/// # Arguments
///
/// * `gluono_origin` - The origin of Gluono's file, as `file:<path>`.
pub fn generic_helpers_after<'a>(
    entries: &'a [GitConfigEntry],
    gluono_origin: &str,
) -> Vec<&'a GitConfigEntry> {
    let Some(last) = entries
        .iter()
        .rposition(|entry| entry.origin == gluono_origin)
    else {
        return Vec::new();
    };
    entries
        .iter()
        .skip(last + 1)
        .filter(|entry| {
            entry.key == "credential.helper"
                && entry.value.as_deref().is_some_and(|v| !v.is_empty())
        })
        .collect()
}

/// Returns where the include section of a file is.
pub fn include_state(bytes: Option<&[u8]>, section: &str) -> IncludeState {
    let Some(bytes) = bytes else {
        return IncludeState::Missing;
    };
    let lines = section_lines(section);
    let spans = line_spans(bytes);
    let mut found = None;
    let mut from = 0;
    while let Some(index) = find_section(bytes, &spans, &lines, from) {
        found = Some(index);
        from = index + 1;
    }
    let Some(index) = found else {
        return IncludeState::Missing;
    };
    let is_last = spans
        .iter()
        .skip(index + 2)
        .all(|span| span.text(bytes).trim_ascii_start().first() != Some(&b'['));
    if is_last {
        IncludeState::Last
    } else {
        IncludeState::NotLast
    }
}

/// Returns a file's bytes with the include section appended. An existing
/// file gets a newline before the section, and a missing file is the section
/// alone.
pub fn add_include(bytes: Option<&[u8]>, section: &str) -> Vec<u8> {
    match bytes {
        None => section.as_bytes().to_vec(),
        Some(bytes) => {
            let mut added = bytes.to_vec();
            added.push(b'\n');
            added.extend_from_slice(section.as_bytes());
            added
        }
    }
}

/// Returns the bytes an init writes into the person's file: the include
/// moved to the end or appended, or `None` when it is the last section
/// already and the file stays as it is.
pub fn init_bytes(bytes: Option<&[u8]>, section: &str) -> Option<Vec<u8>> {
    if include_state(bytes, section) == IncludeState::Last {
        return None;
    }
    let kept = bytes.and_then(|bytes| remove_include(bytes, section));
    Some(add_include(kept.as_deref(), section))
}

/// Returns a file's bytes with every include section removed, together with
/// the newline [`add_include`] put before it. Returns `None` when the file
/// held the section alone from its first byte, which `add_include` creates.
/// A key the person added inside the section is kept with its header.
pub fn remove_include(bytes: &[u8], section: &str) -> Option<Vec<u8>> {
    let lines = section_lines(section);
    let mut bytes = bytes.to_vec();
    let mut from = 0;
    let mut is_created = false;
    loop {
        let spans = line_spans(&bytes);
        let Some(index) = find_section(&bytes, &spans, &lines, from) else {
            break;
        };
        let (Some(header), Some(path)) = (spans.get(index), spans.get(index + 1)) else {
            break;
        };
        let has_person_keys = spans
            .get(index + 2)
            .is_some_and(|next| is_key_line(next.text(&bytes)));
        if has_person_keys {
            bytes.drain(path.start..path.end);
            from = index + 1;
            continue;
        }
        let start = if header.start == 0 {
            is_created = true;
            0
        } else if header.end - header.text_end == 2
            && bytes
                .get(..header.start)
                .is_some_and(|before| before.ends_with(b"\r\n"))
        {
            header.start - 2
        } else {
            header.start - 1
        };
        bytes.drain(start..path.end);
        from = index.saturating_sub(1);
    }
    if is_created && bytes.is_empty() {
        None
    } else {
        Some(bytes)
    }
}

/// Returns the lines of a file: the start, the end of the text and the end
/// with the line's terminator.
fn line_spans(bytes: &[u8]) -> Vec<LineSpan> {
    let mut spans = Vec::new();
    let mut start = 0;
    while start < bytes.len() {
        let end = bytes
            .iter()
            .skip(start)
            .position(|byte| *byte == b'\n')
            .map_or(bytes.len(), |offset| start + offset + 1);
        let mut text_end = end;
        if bytes.get(end - 1) == Some(&b'\n') {
            text_end = end - 1;
            if text_end > start && bytes.get(text_end - 1) == Some(&b'\r') {
                text_end -= 1;
            }
        }
        spans.push(LineSpan {
            start,
            text_end,
            end,
        });
        start = end;
    }
    spans
}

/// Returns the index of the first line at or after `from` that opens the
/// include section.
fn find_section(
    bytes: &[u8],
    spans: &[LineSpan],
    section: &[&[u8]; 2],
    from: usize,
) -> Option<usize> {
    (from..spans.len()).find(|index| {
        spans.get(*index..*index + 2).is_some_and(|pair| {
            pair.iter()
                .zip(section)
                .all(|(span, line)| span.text(bytes) == *line)
        })
    })
}

/// Returns the two lines of the include section, without their terminators.
fn section_lines(section: &str) -> [&[u8]; 2] {
    let mut lines = section.lines().map(str::as_bytes);
    [
        lines.next().unwrap_or_default(),
        lines.next().unwrap_or_default(),
    ]
}

/// Returns whether a line holds a key: neither empty, a comment nor a section
/// header.
fn is_key_line(text: &[u8]) -> bool {
    let trimmed = text.trim_ascii_start();
    !trimmed.is_empty() && !matches!(trimmed.first(), Some(b'#' | b';' | b'['))
}

/// Reads a file, or `None` when it does not exist.
fn read_optional(path: &Path) -> Result<Option<Vec<u8>>, GitConfigFileError> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(GitConfigFileError::Read {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Replaces a file's bytes. The bytes go to a new file beside the file's
/// target, which takes the old file's permissions and is renamed over it. A
/// symbolic link keeps pointing at its target.
///
/// # Errors
///
/// Returns the [`io::Error`] of a file that could not be written or renamed.
pub fn replace_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let target = match fs::canonicalize(path) {
        Ok(target) => target,
        Err(error) if error.kind() == io::ErrorKind::NotFound => path.to_path_buf(),
        Err(error) => return Err(error),
    };
    let permissions = fs::metadata(&target)
        .ok()
        .map(|metadata| metadata.permissions());
    let directory = target.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(directory)?;
    let mut temporary_name = target.file_name().unwrap_or_default().to_os_string();
    temporary_name.push(format!(".{}.tmp", std::process::id()));
    let temporary = directory.join(temporary_name);
    let written = File::create(&temporary).and_then(|mut file| {
        file.write_all(bytes)?;
        file.sync_all()?;
        if let Some(permissions) = permissions {
            fs::set_permissions(&temporary, permissions)?;
        }
        Ok(())
    });
    let replaced = written.and_then(|()| fs::rename(&temporary, &target));
    if replaced.is_err() {
        // The new file is removed. The first error is the one returned.
        let _ = fs::remove_file(&temporary);
    }
    replaced
}

/// Where the include of Gluono's file is in the person's file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IncludeState {
    /// The file has no include of Gluono's, or does not exist.
    Missing,
    /// The include is the file's last section.
    Last,
    /// A section of the person's follows the include.
    NotLast,
}

/// What writes Gluono's own file again after the sites or the service's
/// port change: the applier and the helper's command an init writes.
#[derive(Debug, Clone)]
pub struct GitConfigRewriter {
    /// The applier of the person's file and Gluono's own file.
    pub applier: GitConfigApplier,
    /// The command of [`helper_command`](crate::git_setup::helper_command).
    pub helper_command: String,
}

impl GitConfigRewriter {
    /// Renders Gluono's own file from the sites and the service's ports and
    /// writes it again when it exists, and returns whether it did, as
    /// [`GitConfigApplier::rewrite`].
    ///
    /// # Errors
    ///
    /// Returns [`GitConfigFileError::Write`] when the file cannot be written.
    pub fn rewrite(
        &self,
        sites: &[Site],
        service_ports: ServicePorts,
    ) -> Result<bool, GitConfigFileError> {
        let rendered =
            GitConfigRenderer::new(sites, self.helper_command.clone(), service_ports).render();
        self.applier.rewrite(&rendered)
    }
}

/// The applier of Gluono's git configuration: the only code that writes the
/// person's git configuration.
#[derive(Debug, Clone)]
pub struct GitConfigApplier {
    person_config: PathBuf,
    gluono_config: PathBuf,
    gluono_config_text: String,
    section: String,
}

impl GitConfigApplier {
    /// Returns the applier for a person's global file and Gluono's own file.
    ///
    /// # Arguments
    ///
    /// * `person_config` - The global git configuration file git reads.
    /// * `gluono_config` - Gluono's own file in the configuration root.
    /// * `gluono_config_text` - `gluono_config` as git's configuration names
    ///   a path.
    pub fn new(person_config: PathBuf, gluono_config: PathBuf, gluono_config_text: &str) -> Self {
        Self {
            person_config,
            gluono_config,
            gluono_config_text: gluono_config_text.to_owned(),
            section: include_section(gluono_config_text),
        }
    }

    /// Returns the person's global git configuration file.
    pub fn person_config(&self) -> &Path {
        &self.person_config
    }

    /// Returns Gluono's own file.
    pub fn gluono_config(&self) -> &Path {
        &self.gluono_config
    }

    /// Returns the origin git gives a setting of Gluono's file, as
    /// `file:<path>`.
    pub fn gluono_origin(&self) -> String {
        format!("file:{}", self.gluono_config_text)
    }

    /// Returns the include section the person's file gets.
    pub fn include_section(&self) -> &str {
        &self.section
    }

    /// Returns where the include is in the person's file.
    ///
    /// # Errors
    ///
    /// Returns [`GitConfigFileError::Read`] when the file cannot be read.
    pub fn include_state(&self) -> Result<IncludeState, GitConfigFileError> {
        let bytes = read_optional(&self.person_config)?;
        Ok(include_state(bytes.as_deref(), &self.section))
    }

    /// Returns the bytes of the person's file, or `None` when it does not
    /// exist.
    ///
    /// # Errors
    ///
    /// Returns [`GitConfigFileError::Read`] when the file cannot be read.
    pub fn read_person_config(&self) -> Result<Option<Vec<u8>>, GitConfigFileError> {
        read_optional(&self.person_config)
    }

    /// Returns the bytes of Gluono's own file, or `None` when it does not
    /// exist.
    ///
    /// # Errors
    ///
    /// Returns [`GitConfigFileError::Read`] when the file cannot be read.
    pub fn read_gluono_config(&self) -> Result<Option<Vec<u8>>, GitConfigFileError> {
        read_optional(&self.gluono_config)
    }

    /// Returns whether Gluono's own file exists.
    pub fn has_gluono_config(&self) -> bool {
        self.gluono_config.is_file()
    }

    /// Writes Gluono's own file, and makes its include the last section of
    /// the person's file. An include that is already last leaves the
    /// person's file as it is.
    ///
    /// # Arguments
    ///
    /// * `rendered` - The text of Gluono's file.
    ///
    /// # Errors
    ///
    /// * [`GitConfigFileError::Read`] when the person's file cannot be read.
    /// * [`GitConfigFileError::Write`] when a file cannot be written.
    pub fn init(&self, rendered: &str) -> Result<(), GitConfigFileError> {
        replace_file(&self.gluono_config, rendered.as_bytes()).map_err(|source| {
            GitConfigFileError::Write {
                path: self.gluono_config.clone(),
                source,
            }
        })?;
        let bytes = read_optional(&self.person_config)?;
        let Some(written) = init_bytes(bytes.as_deref(), &self.section) else {
            return Ok(());
        };
        replace_file(&self.person_config, &written).map_err(|source| GitConfigFileError::Write {
            path: self.person_config.clone(),
            source,
        })
    }

    /// Writes Gluono's own file again when it exists, and returns whether it
    /// did. The person's file is left as it is. A machine where
    /// `gluono init` never ran gets no file.
    ///
    /// # Arguments
    ///
    /// * `rendered` - The text of Gluono's file.
    ///
    /// # Errors
    ///
    /// Returns [`GitConfigFileError::Write`] when the file cannot be written.
    pub fn rewrite(&self, rendered: &str) -> Result<bool, GitConfigFileError> {
        if !self.has_gluono_config() {
            return Ok(false);
        }
        replace_file(&self.gluono_config, rendered.as_bytes()).map_err(|source| {
            GitConfigFileError::Write {
                path: self.gluono_config.clone(),
                source,
            }
        })?;
        Ok(true)
    }

    /// Removes the include from the person's file and deletes Gluono's own
    /// file. A person's file that held the include alone since Gluono
    /// created it is deleted.
    ///
    /// # Errors
    ///
    /// * [`GitConfigFileError::Read`] when the person's file cannot be read.
    /// * [`GitConfigFileError::Write`] when a file cannot be written or
    ///   deleted.
    pub fn deinit(&self) -> Result<(), GitConfigFileError> {
        let write_error = |path: &Path| {
            let path = path.to_path_buf();
            move |source| GitConfigFileError::Write { path, source }
        };
        if let Some(bytes) = read_optional(&self.person_config)? {
            match remove_include(&bytes, &self.section) {
                None => fs::remove_file(&self.person_config)
                    .map_err(write_error(&self.person_config))?,
                Some(kept) if kept != bytes => replace_file(&self.person_config, &kept)
                    .map_err(write_error(&self.person_config))?,
                Some(_) => {}
            }
        }
        match fs::remove_file(&self.gluono_config) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                Err(write_error(&self.gluono_config)(error))
            }
            _ => Ok(()),
        }
    }
}

/// A line of a file, as byte offsets.
#[derive(Debug, Clone, Copy)]
struct LineSpan {
    start: usize,
    text_end: usize,
    end: usize,
}

impl LineSpan {
    fn text<'a>(&self, bytes: &'a [u8]) -> &'a [u8] {
        bytes.get(self.start..self.text_end).unwrap_or_default()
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
    use crate::config::UnknownFields;

    const GLUONO_FILE: &str = "/home/sample/.config/gluono/gluono.gitconfig";

    /// Files a person keeps, each hard for a byte-exact restore.
    const HARD_FILES: [&[u8]; 9] = [
        b"[user]\n\tname = Sample\n\temail = sample@example.org\n",
        b"# A comment line\n; another\n[user]   # trailing comment\n   name=Sample   \n\n\n",
        b"[user]\r\n\tname = Sample\r\n[core]\r\n\tautocrlf = true\r\n",
        b"[user]\n\tname = Sample",
        b"[user]\r\n\tname = Sample",
        b"[include]\n\tpath = ~/.gitconfig.local\n",
        b"[user]\n\tname = Sample\n[include]\n\tpath = \"/home/sample/.config/gluono/other.gitconfig\"\n",
        b"",
        b"\xff\xfe latin-1 \xe9 bytes\n[a]\n\tb = c\n",
    ];

    fn section() -> String {
        include_section(GLUONO_FILE)
    }

    #[test]
    fn the_section_names_gluono_s_file_in_quotes() {
        assert_eq!(
            section(),
            "[include]\n\tpath = \"/home/sample/.config/gluono/gluono.gitconfig\"\n"
        );
        assert_eq!(
            include_section("C:/Users/sample/App Data/a#b/gluono.gitconfig"),
            "[include]\n\tpath = \"C:/Users/sample/App Data/a#b/gluono.gitconfig\"\n"
        );
    }

    #[test]
    fn every_hard_file_comes_back_byte_for_byte() {
        for original in HARD_FILES {
            let after_init = add_include(Some(original), &section());
            assert_eq!(
                include_state(Some(&after_init), &section()),
                IncludeState::Last,
                "{original:?}"
            );
            assert!(after_init.starts_with(original));
            let restored = remove_include(&after_init, &section()).unwrap();
            assert_eq!(restored, original, "{original:?}");
        }
    }

    #[test]
    fn a_missing_file_is_created_and_deleted_again() {
        let after_init = add_include(None, &section());
        assert_eq!(after_init, section().as_bytes());
        assert_eq!(remove_include(&after_init, &section()), None);
    }

    #[test]
    fn a_file_converted_to_crlf_loses_the_section_and_its_newline() {
        let original = b"[user]\r\n\tname = Sample\r\n";
        let converted = b"[user]\r\n\tname = Sample\r\n\r\n[include]\r\n\tpath = \"/home/sample/.config/gluono/gluono.gitconfig\"\r\n";
        assert_eq!(
            include_state(Some(converted), &section()),
            IncludeState::Last
        );
        assert_eq!(remove_include(converted, &section()).unwrap(), original);
    }

    #[test]
    fn a_section_after_the_include_makes_it_not_last() {
        let mut after_init = add_include(Some(b"[user]\n\tname = Sample\n"), &section());
        after_init.extend_from_slice(b"[credential]\n\thelper = store\n");
        assert_eq!(
            include_state(Some(&after_init), &section()),
            IncludeState::NotLast
        );
        assert_eq!(
            remove_include(&after_init, &section()).unwrap(),
            b"[user]\n\tname = Sample\n[credential]\n\thelper = store\n"
        );
        assert_eq!(
            include_state(Some(b"[a]\n"), &section()),
            IncludeState::Missing
        );
        assert_eq!(include_state(None, &section()), IncludeState::Missing);
    }

    #[test]
    fn a_key_the_person_added_inside_the_section_is_kept() {
        let mut after_init = add_include(Some(b"[user]\n\tname = Sample\n"), &section());
        after_init.extend_from_slice(b"\tpath = ~/.gitconfig.local\n");
        assert_eq!(
            include_state(Some(&after_init), &section()),
            IncludeState::Last
        );
        assert_eq!(
            remove_include(&after_init, &section()).unwrap(),
            b"[user]\n\tname = Sample\n\n[include]\n\tpath = ~/.gitconfig.local\n"
        );
    }

    #[test]
    fn two_sections_are_both_removed() {
        let once = add_include(Some(b"[a]\n\tb = c\n"), &section());
        let twice = add_include(Some(&once), &section());
        assert_eq!(
            remove_include(&twice, &section()).unwrap(),
            b"[a]\n\tb = c\n"
        );
    }

    #[test]
    fn init_and_deinit_restore_the_person_s_file_on_disk() {
        let scratch = tempfile::tempdir().unwrap();
        for (number, original) in HARD_FILES.iter().enumerate() {
            let person = scratch.path().join(format!("gitconfig-{number}"));
            let gluono = scratch
                .path()
                .join("gluono")
                .join(format!("{number}.gitconfig"));
            fs::write(&person, original).unwrap();
            let applier = GitConfigApplier::new(person.clone(), gluono.clone(), GLUONO_FILE);
            applier.init("[a]\n\tb = c\n").unwrap();
            assert_eq!(fs::read(&gluono).unwrap(), b"[a]\n\tb = c\n");
            assert_eq!(applier.include_state().unwrap(), IncludeState::Last);
            let after_init = fs::read(&person).unwrap();
            applier.init("[a]\n\tb = d\n").unwrap();
            assert_eq!(fs::read(&person).unwrap(), after_init, "a second init");
            applier.deinit().unwrap();
            assert_eq!(fs::read(&person).unwrap(), *original);
            assert!(!gluono.exists());
            assert!(!applier.has_gluono_config());
        }
    }

    #[test]
    fn init_moves_an_include_that_is_not_last() {
        let scratch = tempfile::tempdir().unwrap();
        let person = scratch.path().join("gitconfig");
        let gluono = scratch.path().join("gluono.gitconfig");
        let applier = GitConfigApplier::new(person.clone(), gluono, GLUONO_FILE);
        fs::write(&person, b"[user]\n\tname = Sample\n").unwrap();
        applier.init("").unwrap();
        let mut bytes = fs::read(&person).unwrap();
        bytes.extend_from_slice(b"[credential]\n\thelper = store\n");
        fs::write(&person, &bytes).unwrap();
        assert_eq!(applier.include_state().unwrap(), IncludeState::NotLast);
        applier.init("").unwrap();
        assert_eq!(applier.include_state().unwrap(), IncludeState::Last);
        applier.deinit().unwrap();
        assert_eq!(
            fs::read(&person).unwrap(),
            b"[user]\n\tname = Sample\n[credential]\n\thelper = store\n"
        );
    }

    #[test]
    fn a_rewrite_changes_gluono_s_file_alone_and_only_after_an_init() {
        let scratch = tempfile::tempdir().unwrap();
        let person = scratch.path().join("gitconfig");
        let gluono = scratch.path().join("gluono.gitconfig");
        let applier = GitConfigApplier::new(person.clone(), gluono.clone(), GLUONO_FILE);
        fs::write(&person, b"[user]\n\tname = Sample\n").unwrap();
        assert!(!applier.rewrite("[a]\n").unwrap());
        assert!(!gluono.exists());
        applier.init("[a]\n").unwrap();
        let after_init = fs::read(&person).unwrap();
        assert!(applier.rewrite("[b]\n").unwrap());
        assert_eq!(fs::read(&gluono).unwrap(), b"[b]\n");
        assert_eq!(fs::read(&person).unwrap(), after_init);
    }

    #[test]
    fn a_rewriter_renders_the_sites_into_gluono_s_file_after_an_init() {
        let scratch = tempfile::tempdir().unwrap();
        let person = scratch.path().join("gitconfig");
        let gluono = scratch.path().join("gluono.gitconfig");
        let rewriter = GitConfigRewriter {
            applier: GitConfigApplier::new(person.clone(), gluono.clone(), GLUONO_FILE),
            helper_command: "gluono credential".to_owned(),
        };
        let sites = [Site {
            kind: crate::config::SiteKind::Github,
            host: "github.com".to_owned(),
            account: "sample".to_owned(),
            scopes: None,
            is_used_by_git: true,
            unknown_fields: UnknownFields::default(),
        }];
        assert!(
            !rewriter
                .rewrite(&sites, ServicePorts::unmoved(23245))
                .unwrap()
        );
        assert!(!gluono.exists());
        rewriter.applier.init("").unwrap();
        let after_init = fs::read(&person).unwrap();
        assert!(
            rewriter
                .rewrite(&sites, ServicePorts::unmoved(23245))
                .unwrap()
        );
        let text = fs::read_to_string(&gluono).unwrap();
        assert!(
            text.contains("[credential \"https://github.com\"]"),
            "{text}"
        );
        assert!(rewriter.rewrite(&[], ServicePorts::unmoved(23245)).unwrap());
        let text = fs::read_to_string(&gluono).unwrap();
        assert!(!text.contains("github.com"), "{text}");
        assert_eq!(fs::read(&person).unwrap(), after_init);
    }

    #[test]
    fn a_missing_person_s_file_is_created_and_deleted() {
        let scratch = tempfile::tempdir().unwrap();
        let person = scratch.path().join("home").join(".gitconfig");
        let gluono = scratch.path().join("gluono.gitconfig");
        let applier = GitConfigApplier::new(person.clone(), gluono, GLUONO_FILE);
        applier.init("").unwrap();
        assert_eq!(fs::read(&person).unwrap(), section().as_bytes());
        applier.deinit().unwrap();
        assert!(!person.exists());
        applier.deinit().unwrap();
    }

    #[test]
    fn the_global_file_follows_git_s_rule() {
        let scratch = tempfile::tempdir().unwrap();
        let home = scratch.path().join("home");
        let files = global_config_files(None, Some(&home), None);
        assert_eq!(
            files,
            [home.join(".config/git/config"), home.join(".gitconfig")]
        );
        assert_eq!(choose_global_config(&files), Some(home.join(".gitconfig")));
        fs::create_dir_all(home.join(".config/git")).unwrap();
        fs::write(home.join(".config/git/config"), "").unwrap();
        assert_eq!(
            choose_global_config(&files),
            Some(home.join(".config/git/config"))
        );
        fs::write(home.join(".gitconfig"), "").unwrap();
        assert_eq!(choose_global_config(&files), Some(home.join(".gitconfig")));
        let xdg = scratch.path().join("xdg");
        assert_eq!(
            global_config_files(None, Some(&home), Some(&xdg))[0],
            xdg.join("git/config")
        );
        let named = scratch.path().join("named");
        assert_eq!(
            global_config_files(Some(&named), Some(&home), Some(&xdg)),
            std::slice::from_ref(&named)
        );
        assert_eq!(
            choose_global_config(std::slice::from_ref(&named)),
            Some(named)
        );
        assert_eq!(global_config_files(None, None, None), Vec::<PathBuf>::new());
        assert_eq!(choose_global_config(&[]), None);
    }

    fn entry(origin: &str, key: &str, value: &str) -> GitConfigEntry {
        GitConfigEntry {
            origin: origin.to_owned(),
            key: key.to_owned(),
            value: Some(value.to_owned()),
        }
    }

    #[test]
    fn the_helpers_of_an_address_follow_git_s_order() {
        let gluono = "file:/g/gluono.gitconfig";
        let entries = [
            entry("file:/h/.gitconfig", "credential.helper", "cache"),
            entry(gluono, "credential.http://127.0.0.1:23245.helper", ""),
            entry(
                gluono,
                "credential.http://127.0.0.1:23245.helper",
                "/g/gluono credential",
            ),
            entry(gluono, "credential.https://github.com.helper", ""),
            entry(
                gluono,
                "credential.https://github.com.helper",
                "/g/gluono credential",
            ),
            entry(
                "file:/h/.gitconfig",
                "credential.https://example.org.helper",
                "other",
            ),
        ];
        let origins = |url| -> Vec<String> {
            credential_helpers_for(&entries, url)
                .iter()
                .map(|entry| entry.origin.clone())
                .collect()
        };
        assert_eq!(origins("http://127.0.0.1:23245"), [gluono]);
        assert_eq!(origins("https://github.com"), [gluono]);
        assert_eq!(
            origins("https://example.org"),
            ["file:/h/.gitconfig", "file:/h/.gitconfig"]
        );
        assert!(generic_helpers_after(&entries, gluono).is_empty());
        let mut after = entries.to_vec();
        after.push(entry("file:/h/.gitconfig", "credential.helper", "store"));
        assert_eq!(
            credential_helpers_for(&after, "https://github.com").len(),
            2
        );
        let generic = generic_helpers_after(&after, gluono);
        assert_eq!(generic.len(), 1);
        assert_eq!(generic[0].value.as_deref(), Some("store"));
        assert!(generic_helpers_after(&after, "file:/nowhere").is_empty());
    }
}
