//! Drives `gluono settings show` through the built program, against a
//! scratch root.

// A test fails by panicking.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]

mod fakes;

use std::env::consts::EXE_SUFFIX;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use fakes::{ServeProcess, git, gluono, has_git, stdout_lines};

/// Returns the directory on the `PATH` that holds a program.
fn directory_of(program: &str) -> Option<PathBuf> {
    let name = format!("{program}{EXE_SUFFIX}");
    std::env::split_paths(&std::env::var_os("PATH")?)
        .find(|directory| directory.join(&name).is_file())
}

/// Returns a `PATH` with git and without git-lfs: git's own directory when
/// it holds no git-lfs, else a scratch directory with a copy of git.
fn path_without_git_lfs(scratch: &Path) -> OsString {
    let git = format!("git{EXE_SUFFIX}");
    let bin = scratch.join("bin");
    fs::create_dir_all(&bin).unwrap();
    match directory_of("git") {
        Some(directory) if !directory.join(format!("git-lfs{EXE_SUFFIX}")).exists() => {
            directory.into_os_string()
        }
        Some(directory) => {
            fs::copy(directory.join(&git), bin.join(&git)).unwrap();
            bin.into_os_string()
        }
        None => bin.into_os_string(),
    }
}

#[test]
fn a_first_run_creates_both_files_and_prints_twelve_facts() {
    let scratch = tempfile::tempdir().unwrap();
    let dev_root = scratch.path().join("dev");
    let output = gluono(scratch.path())
        .args(["--dev", "settings", "show"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let lines = stdout_lines(&output);
    assert_eq!(lines.len(), 12, "{lines:?}");
    assert_eq!(lines[0], format!("Gluono: {}", env!("CARGO_PKG_VERSION")));
    assert!(
        lines[1].starts_with("Service: 127.0.0.1:23246 · "),
        "{}",
        lines[1]
    );
    assert_eq!(
        lines[2],
        format!("Configuration directory: {}", dev_root.display())
    );
    assert!(lines[3].starts_with("git: "), "{}", lines[3]);
    assert!(lines[4].starts_with("git-lfs: "), "{}", lines[4]);
    assert_eq!(lines[5], "git credential helper: not set");
    assert_eq!(lines[6], "Registration: none under --dev");
    assert_eq!(
        lines[7],
        format!(
            "Gluono's include in {}: in place",
            dev_root.join("gitconfig").display()
        )
    );
    assert_eq!(lines[8], "Credentials for http://127.0.0.1:23246: not set");
    assert_eq!(
        lines[9..],
        ["Language: System", "Theme: System", "Start at login: off"]
    );
    let mut names: Vec<String> = fs::read_dir(&dev_root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        ["config.json", "config.lock", "gitconfig", "secrets.json"]
    );
    assert!(!scratch.path().join("home").exists());
}

#[test]
fn a_second_run_keeps_the_machine_key() {
    let scratch = tempfile::tempdir().unwrap();
    let secrets = scratch.path().join("dev").join("secrets.json");
    let first = gluono(scratch.path())
        .args(["--dev", "settings", "show"])
        .output()
        .unwrap();
    assert!(first.status.success(), "{first:?}");
    let before = fs::read(&secrets).unwrap();
    let second = gluono(scratch.path())
        .args(["--dev", "settings", "show"])
        .output()
        .unwrap();
    assert!(second.status.success(), "{second:?}");
    assert_eq!(fs::read(&secrets).unwrap(), before);
}

#[test]
fn git_lfs_missing_from_the_path_is_reported() {
    let scratch = tempfile::tempdir().unwrap();
    let output = gluono(scratch.path())
        .env("PATH", path_without_git_lfs(scratch.path()))
        .args(["--dev", "settings", "show"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let lines = stdout_lines(&output);
    assert_eq!(lines[4], "git-lfs: not installed");
}

#[test]
fn git_lfs_on_the_path_is_reported_with_its_version() {
    let scratch = tempfile::tempdir().unwrap();
    let output = gluono(scratch.path())
        .args(["--dev", "settings", "show"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let lines = stdout_lines(&output);
    let version = lines[4].strip_prefix("git-lfs: ").unwrap();
    assert!(
        version.starts_with(|c: char| c.is_ascii_digit()),
        "{}",
        lines[4]
    );
}

#[test]
fn the_credential_helper_is_read_from_the_dev_git_configuration() {
    let scratch = tempfile::tempdir().unwrap();
    let dev_root = scratch.path().join("dev");
    fs::create_dir_all(&dev_root).unwrap();
    let include =
        gluono::git_setup::include_section(&fakes::slash_path(&dev_root.join("gluono.gitconfig")));
    fs::write(
        dev_root.join("gitconfig"),
        format!(
            "[credential \"http://127.0.0.1:23246\"]\n\thelper =\n\thelper = gluono credential\n{include}"
        ),
    )
    .unwrap();
    let output = gluono(scratch.path())
        .args(["--dev", "settings", "show"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let lines = stdout_lines(&output);
    if lines[3] != "git: not installed" {
        assert_eq!(lines[5], "git credential helper: gluono credential");
    }
}

#[test]
fn a_chinese_window_leaves_the_command_line_in_english() {
    let scratch = tempfile::tempdir().unwrap();
    let first = gluono(scratch.path())
        .args(["--dev", "settings", "show"])
        .output()
        .unwrap();
    assert!(first.status.success(), "{first:?}");
    let config = scratch.path().join("dev").join("config.json");
    let text = fs::read_to_string(&config)
        .unwrap()
        .replace("\"language\": \"system\"", "\"language\": \"zh-CN\"");
    fs::write(&config, text).unwrap();
    let output = gluono(scratch.path())
        .env("LC_ALL", "zh_CN.UTF-8")
        .args(["--dev", "settings", "show"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let lines = stdout_lines(&output);
    assert!(
        lines[2].starts_with("Configuration directory: "),
        "{}",
        lines[2]
    );
    assert_eq!(
        lines[lines.len() - 3..],
        [
            "Language: Simplified Chinese",
            "Theme: System",
            "Start at login: off"
        ]
    );
}

#[test]
fn a_configuration_with_a_section_this_gluono_does_not_know_is_read_and_left_as_it_is() {
    let scratch = tempfile::tempdir().unwrap();
    let dev_root = scratch.path().join("dev");
    fs::create_dir_all(&dev_root).unwrap();
    let config = dev_root.join("config.json");
    let text = format!(
        "{{\"gluono\": \"{}\", \"profiles\": [], \"sites\": [], \"storages\": [], \
         \"repositories\": [], \"appearance\": {{\"language\": \"en\", \
         \"theme\": \"dark\"}}, \"is_start_at_login\": true}}\n",
        env!("CARGO_PKG_VERSION")
    );
    fs::write(&config, &text).unwrap();
    let output = gluono(scratch.path())
        .args(["--dev", "settings", "show"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("Theme: Dark"), "{stdout}");
    assert_eq!(fs::read_to_string(&config).unwrap(), text);
}

#[test]
fn a_configuration_that_does_not_parse_is_refused_with_its_line() {
    let scratch = tempfile::tempdir().unwrap();
    let dev_root = scratch.path().join("dev");
    fs::create_dir_all(&dev_root).unwrap();
    let config = dev_root.join("config.json");
    fs::write(&config, "{\n  \"version\": 1,\n  oops\n}\n").unwrap();
    let output = gluono(scratch.path())
        .args(["--dev", "settings", "show"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        format!(
            "{} is not valid at line 3. Correct it, or move it away to set this machine up \
             again.\n",
            config.display()
        )
    );
}

#[test]
fn without_a_home_directory_the_roots_are_refused() {
    let scratch = tempfile::tempdir().unwrap();
    let output = gluono(scratch.path())
        .env_remove("HOME")
        .env_remove("USERPROFILE")
        .env_remove("APPDATA")
        .env_remove("LOCALAPPDATA")
        .args(["settings", "show"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.ends_with(" is not set. Set it to your home directory.\n"),
        "{stderr}"
    );
}

#[test]
fn dev_without_a_root_is_refused() {
    let scratch = tempfile::tempdir().unwrap();
    let output = gluono(scratch.path())
        .env_remove("GLUONO_DEV_ROOT")
        .args(["--dev", "settings", "show"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("GLUONO_DEV_ROOT"), "{stderr}");
}

#[test]
fn without_dev_the_roots_are_under_the_home_directory() {
    let scratch = tempfile::tempdir().unwrap();
    let home = scratch.path().join("home");
    let output = fakes::gluono_not_set_up(scratch.path())
        .args(["init", "--dry-run"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let lines = stdout_lines(&output);
    assert_eq!(lines[0], "Git of this account does not use Gluono.");
    let gluono_config = lines
        .iter()
        .map(PathBuf::from)
        .find(|path| path.ends_with("gluono.gitconfig"))
        .unwrap();
    assert!(gluono_config.starts_with(&home), "{lines:?}");
    let refused = fakes::gluono_not_set_up(scratch.path())
        .args(["settings", "show"])
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    assert!(!gluono_config.parent().unwrap().join("config.json").exists());
    assert!(!scratch.path().join("dev").exists());
}

#[test]
fn after_an_init_git_uses_gluono_for_the_service() {
    let scratch = tempfile::tempdir().unwrap();
    if !has_git() {
        return;
    }
    let init = gluono(scratch.path())
        .args(["--dev", "init", "--yes"])
        .output()
        .unwrap();
    assert!(init.status.success(), "{init:?}");
    let output = gluono(scratch.path())
        .args(["--dev", "settings", "show"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let lines = stdout_lines(&output);
    assert!(lines[5].ends_with(" --dev credential"), "{}", lines[5]);
    assert!(lines[7].ends_with("gitconfig: in place"), "{}", lines[7]);
    assert_eq!(lines[8], "Credentials for http://127.0.0.1:23246: Gluono");
    assert_eq!(lines.len(), 12, "{lines:?}");
}

#[test]
fn a_generic_helper_after_the_include_is_warned_of() {
    let scratch = tempfile::tempdir().unwrap();
    if !has_git() {
        return;
    }
    let global_config = scratch.path().join("dev").join("gitconfig");
    let init = gluono(scratch.path())
        .args(["--dev", "init", "--yes"])
        .output()
        .unwrap();
    assert!(init.status.success(), "{init:?}");
    let added = git(scratch.path(), &global_config)
        .args(["config", "--global", "--add", "credential.helper", "store"])
        .output()
        .unwrap();
    assert!(added.status.success(), "{added:?}");
    let output = gluono(scratch.path())
        .args(["--dev", "settings", "show"])
        .output()
        .unwrap();
    let lines = stdout_lines(&output);
    assert!(
        lines[7].ends_with("gitconfig: not the last section"),
        "{}",
        lines[7]
    );
    assert!(
        lines[8].starts_with("Credentials for http://127.0.0.1:23246: "),
        "{}",
        lines[8]
    );
    assert!(lines[8].ends_with(", store"), "{}", lines[8]);
    assert_eq!(
        lines[9],
        "Warning: git reads the credential helper store after Gluono's include. \
         It receives the machine key and every site's token."
    );
}

#[test]
fn status_names_gluono_s_service_and_its_version() {
    let scratch = tempfile::tempdir().unwrap();
    let service = ServeProcess::start(scratch.path());
    let output = gluono(scratch.path())
        .env("GLUONO_DEV_SERVICE_PORT", service.port().to_string())
        .args(["--dev", "settings", "show"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        stdout_lines(&output)[1],
        format!(
            "Service: 127.0.0.1:{} · Gluono {}",
            service.port(),
            env!("CARGO_PKG_VERSION")
        )
    );
    service.stop();
}

#[test]
fn status_names_the_recorded_port_and_another_account_s_service_as_another_program() {
    let other_account = tempfile::tempdir().unwrap();
    let service = ServeProcess::start(other_account.path());
    let scratch = tempfile::tempdir().unwrap();
    let shown = gluono(scratch.path())
        .env("GLUONO_DEV_SERVICE_PORT", service.port().to_string())
        .args(["--dev", "settings", "show"])
        .output()
        .unwrap();
    assert!(shown.status.success(), "{shown:?}");
    assert_eq!(
        stdout_lines(&shown)[1],
        format!("Service: 127.0.0.1:{} · another program", service.port())
    );
    let config = scratch.path().join("dev").join("config.json");
    let mut document: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&config).unwrap()).unwrap();
    document["service_port"] = service.port().into();
    std::fs::write(&config, document.to_string()).unwrap();
    let output = gluono(scratch.path())
        .env("GLUONO_DEV_SERVICE_PORT", "1")
        .args(["--dev", "settings", "show"])
        .output()
        .unwrap();
    assert_eq!(
        stdout_lines(&output)[1],
        format!("Service: 127.0.0.1:{} · another program", service.port())
    );
    service.stop();
}

#[test]
fn status_names_another_program_on_the_port() {
    let scratch = tempfile::tempdir().unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let other = std::thread::spawn(move || {
        use std::io::{Read, Write};
        for stream in listener.incoming().take(2) {
            let mut stream = stream.unwrap();
            let mut request = [0_u8; 1024];
            if stream.read(&mut request).unwrap_or(0) > 0 {
                let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n");
            }
        }
    });
    let output = gluono(scratch.path())
        .env("GLUONO_DEV_SERVICE_PORT", port.to_string())
        .args(["--dev", "settings", "show"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        stdout_lines(&output)[1],
        format!("Service: 127.0.0.1:{port} · another program")
    );
    other.join().unwrap();
}
