//! Drives `gluono init` and `gluono deinit` through the built
//! program, then asks git what it reads: the question, the dry runs, a
//! missing git-lfs with no package manager or with one that installs
//! nothing, a program path that git's configuration cannot name, and the
//! service of an account with no service manager.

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
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use gluono::constants::SERVICE_PORT;

use fakes::{
    fake_service_managers, git, gluono_not_set_up as gluono, has_git, machine_key,
    output_of_copied_program, run_with_input, scratch_command, stdout_lines,
};

/// A person's global file with comments, odd spacing, CRLF line ends, an
/// include of the person's own and no final newline.
const HARD_FILE: &[u8] = b"# The person's own settings\r\n\
    [user]\r\n\
    \tname = Sample   ; a comment\r\n\
    [core]  \n\
        editor=vi\n\
    [include]\n\
    \tpath = ~/.gitconfig.local\n\
    [alias]\n\
    \tst = status";

/// Held by each test whose init or deinit reaches the service's port:
/// a deinit with no registration stops the service another test started.
static SERVICE_PORT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Waits for the service's port to be this test's alone.
fn lock_service_port() -> std::sync::MutexGuard<'static, ()> {
    SERVICE_PORT_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Returns the helpers git reads for an address, each after its origin.
fn helper_origins(scratch: &Path, global_config: &Path, url: &str) -> Vec<String> {
    let output = git(scratch, global_config)
        .args([
            "config",
            "--show-origin",
            "--get-all",
            &format!("credential.{url}.helper"),
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    stdout_lines(&output)
}

/// Asks git for the credential of an address through its helpers.
fn credential_fill(scratch: &Path, global_config: &Path, protocol: &str, host: &str) -> String {
    let output = run_with_input(
        git(scratch, global_config).args(["credential", "fill"]),
        &format!("protocol={protocol}\nhost={host}\n\n"),
    );
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn a_dev_init_is_read_by_git_and_a_deinit_restores_the_bytes() {
    let scratch = tempfile::tempdir().unwrap();
    if !has_git() {
        return;
    }
    let dev_root = scratch.path().join("dev");
    let global_config = dev_root.join("gitconfig");
    fs::create_dir_all(&dev_root).unwrap();
    fs::write(&global_config, HARD_FILE).unwrap();
    let init = gluono(scratch.path())
        .args(["--dev", "init", "--yes"])
        .output()
        .unwrap();
    assert!(init.status.success(), "{init:?}");
    let gluono_config = dev_root.join("gluono.gitconfig");
    assert!(gluono_config.is_file());
    let after_init = fs::read(&global_config).unwrap();
    assert!(after_init.starts_with(HARD_FILE));
    let origins = helper_origins(scratch.path(), &global_config, "http://127.0.0.1:23246");
    assert_eq!(origins.len(), 2, "{origins:?}");
    for origin in &origins {
        assert!(origin.contains("gluono.gitconfig"), "{origin}");
    }
    assert!(origins[1].contains("--dev credential"), "{}", origins[1]);
    let answer = credential_fill(scratch.path(), &global_config, "http", "127.0.0.1:23246");
    assert!(
        answer.contains(&format!(
            "username=gluono\npassword={}\n",
            machine_key(&dev_root)
        )),
        "{answer}"
    );
    let deinit = gluono(scratch.path())
        .args(["--dev", "deinit", "--yes"])
        .output()
        .unwrap();
    assert!(deinit.status.success(), "{deinit:?}");
    assert_eq!(fs::read(&global_config).unwrap(), HARD_FILE);
    assert!(!gluono_config.exists());
    assert!(dev_root.join("secrets.json").is_file());
}

#[test]
fn a_dry_run_prints_the_change_and_writes_nothing() {
    let scratch = tempfile::tempdir().unwrap();
    let output = gluono(scratch.path())
        .args(["--dev", "init", "--dry-run"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let lines = stdout_lines(&output);
    let dev_root = scratch.path().join("dev");
    let gluono_config = dev_root.join("gluono.gitconfig");
    assert_eq!(
        lines[..5],
        [
            "Git of this account does not use Gluono.".to_owned(),
            dev_root.join("gitconfig").display().to_string(),
            "+ [include]".to_owned(),
            format!(
                "+ \tpath = \"{}\"",
                gluono_config.display().to_string().replace('\\', "/")
            ),
            gluono_config.display().to_string(),
        ],
        "{lines:?}"
    );
    assert!(
        lines.contains(&"+ [filter \"lfs\"]".to_owned()),
        "{lines:?}"
    );
    assert_eq!(
        lines.last().unwrap(),
        "--dev registers no service. Start it with gluono --dev serve."
    );
    assert!(!dev_root.exists());
}

#[test]
fn a_second_init_leaves_the_person_s_file_as_it_is() {
    let scratch = tempfile::tempdir().unwrap();
    if !has_git() {
        return;
    }
    let global_config = scratch.path().join("dev").join("gitconfig");
    let first = gluono(scratch.path())
        .args(["--dev", "init", "--yes"])
        .output()
        .unwrap();
    assert!(first.status.success(), "{first:?}");
    let after_init = fs::read(&global_config).unwrap();
    let second = gluono(scratch.path())
        .args(["--dev", "init", "--yes"])
        .output()
        .unwrap();
    assert!(second.status.success(), "{second:?}");
    assert_eq!(
        stdout_lines(&second)[0],
        "This account is set up, and nothing changes.",
        "{second:?}"
    );
    assert_eq!(fs::read(&global_config).unwrap(), after_init);
    let deinit = gluono(scratch.path())
        .args(["--dev", "deinit", "--yes"])
        .output()
        .unwrap();
    assert!(deinit.status.success(), "{deinit:?}");
    assert!(!global_config.exists());
}

#[test]
fn a_program_path_with_a_space_and_other_characters_is_run_by_git() {
    let scratch = tempfile::tempdir().unwrap();
    if !has_git() {
        return;
    }
    let directory = scratch.path().join("my tools (x) 样例 it's");
    fs::create_dir_all(&directory).unwrap();
    let program = directory.join(format!("gluono{EXE_SUFFIX}"));
    fs::copy(env!("CARGO_BIN_EXE_gluono"), &program).unwrap();
    let init = output_of_copied_program(
        scratch_command(&program, scratch.path()).args(["--dev", "init", "--yes"]),
    );
    assert!(init.status.success(), "{init:?}");
    let dev_root = scratch.path().join("dev");
    let answer = credential_fill(
        scratch.path(),
        &dev_root.join("gitconfig"),
        "http",
        "127.0.0.1:23246",
    );
    assert!(
        answer.contains(&format!("password={}\n", machine_key(&dev_root))),
        "{answer}"
    );
}

#[test]
fn a_deinit_answered_no_changes_nothing() {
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
    let after_init = fs::read(&global_config).unwrap();
    let output = run_with_input(gluono(scratch.path()).args(["--dev", "deinit"]), "n\n");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let lines = stdout_lines(&output);
    assert!(
        lines
            .last()
            .unwrap()
            .ends_with("? [y/N] Nothing was changed."),
        "{lines:?}"
    );
    assert_eq!(fs::read(&global_config).unwrap(), after_init);
    assert!(
        scratch
            .path()
            .join("dev")
            .join("gluono.gitconfig")
            .is_file()
    );
}

#[test]
fn an_init_with_no_terminal_prints_its_opening_line_and_changes_nothing() {
    let scratch = tempfile::tempdir().unwrap();
    if !has_git() {
        return;
    }
    let output = run_with_input(gluono(scratch.path()).args(["--dev", "init"]), "y\n");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        stdout_lines(&output),
        ["Git of this account does not use Gluono."]
    );
    assert!(!scratch.path().join("dev").exists());
}

#[test]
fn a_command_on_an_account_not_set_up_is_refused_with_no_terminal_or_with_yes() {
    let scratch = tempfile::tempdir().unwrap();
    if !has_git() {
        return;
    }
    let dev_root = scratch.path().join("dev");
    fs::create_dir_all(&dev_root).unwrap();
    let global_config = dev_root.join("gitconfig");
    fs::write(&global_config, HARD_FILE).unwrap();
    for line in [
        &["--dev", "settings", "show"][..],
        &["--dev", "storage", "list"],
        &["--dev", "repo", "list"],
        &["--dev", "settings", "set", "--theme", "dark", "--yes"],
    ] {
        let output = run_with_input(gluono(scratch.path()).args(line), "y\n");
        assert_eq!(output.status.code(), Some(1), "{line:?}: {output:?}");
        assert_eq!(output.stdout, b"", "{line:?}");
        assert_eq!(
            String::from_utf8(output.stderr).unwrap(),
            "Git of this account does not use Gluono. Run gluono init.\n",
            "{line:?}"
        );
        assert_eq!(fs::read(&global_config).unwrap(), HARD_FILE, "{line:?}");
        assert_eq!(fs::read_dir(&dev_root).unwrap().count(), 1, "{line:?}");
    }
    let init = gluono(scratch.path())
        .args(["--dev", "init", "--yes"])
        .output()
        .unwrap();
    assert!(init.status.success(), "{init:?}");
    let output = gluono(scratch.path())
        .args(["--dev", "storage", "list"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn a_deinit_dry_run_prints_and_removes_nothing() {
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
    let after_init = fs::read(&global_config).unwrap();
    let output = gluono(scratch.path())
        .args(["--dev", "deinit", "--dry-run"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let lines = stdout_lines(&output);
    let dev_root = scratch.path().join("dev");
    assert_eq!(lines[0], global_config.display().to_string(), "{lines:?}");
    assert_eq!(lines[1], "- [include]", "{lines:?}");
    assert_eq!(
        lines[2],
        format!(
            "- \tpath = \"{}\"",
            dev_root
                .join("gluono.gitconfig")
                .display()
                .to_string()
                .replace('\\', "/")
        ),
        "{lines:?}"
    );
    assert_eq!(
        lines[3],
        dev_root.join("gluono.gitconfig").display().to_string()
    );
    assert!(
        lines[4..].iter().all(|line| line.starts_with('-')),
        "{lines:?}"
    );
    assert!(
        !lines.iter().any(|line| line.contains("[y/N]")),
        "{lines:?}"
    );
    assert_eq!(fs::read(&global_config).unwrap(), after_init);
}

#[test]
fn a_deinit_with_nothing_set_up_changes_nothing() {
    let scratch = tempfile::tempdir().unwrap();
    let output = gluono(scratch.path())
        .args(["--dev", "deinit"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        stdout_lines(&output),
        ["git's configuration has no line of Gluono's."]
    );
    assert!(!scratch.path().join("dev").exists());
}

#[test]
fn without_dev_the_file_git_names_gets_the_include() {
    let _port = lock_service_port();
    let scratch = tempfile::tempdir().unwrap();
    // Windows finds its own reg before the PATH, and a test writes no value
    // into the account's registry.
    if !has_git() || std::env::consts::OS == "windows" {
        return;
    }
    let path = fake_service_managers(scratch.path());
    let global_config = scratch.path().join("gitconfig");
    fs::write(&global_config, HARD_FILE).unwrap();
    let init = gluono(scratch.path())
        .env("PATH", &path)
        .args(["init", "--yes"])
        .output()
        .unwrap();
    if !init.status.success() {
        let lines = stdout_lines(&init);
        assert!(
            lines.iter().any(|line| line.starts_with("Missing: ")),
            "{init:?}"
        );
        assert_eq!(fs::read(&global_config).unwrap(), HARD_FILE);
        return;
    }
    let after_init = String::from_utf8(fs::read(&global_config).unwrap()).unwrap();
    assert!(after_init.ends_with("gluono.gitconfig\"\n"), "{after_init}");
    let home = scratch.path().join("home");
    assert!(after_init.contains(&home.display().to_string().replace('\\', "/")));
    let answer = credential_fill(scratch.path(), &global_config, "http", "127.0.0.1:23245");
    assert!(answer.contains("username=gluono\n"), "{answer}");
    let deinit = gluono(scratch.path())
        .env("PATH", &path)
        .args(["deinit", "--yes"])
        .output()
        .unwrap();
    assert!(deinit.status.success(), "{deinit:?}");
    assert_eq!(fs::read(&global_config).unwrap(), HARD_FILE);
    assert!(!scratch.path().join("dev").exists());
}

/// Returns the path of the service's registration file in the scratch home
/// on Linux and macOS.
fn unit_path(scratch: &Path) -> std::path::PathBuf {
    let home = scratch.join("home");
    if std::env::consts::OS == "macos" {
        home.join("Library/LaunchAgents/com.gluono.service.plist")
    } else {
        home.join(".config/systemd/user/gluono.service")
    }
}

#[test]
fn an_init_registers_the_service_and_a_deinit_removes_it() {
    let _port = lock_service_port();
    let scratch = tempfile::tempdir().unwrap();
    if !has_git() || std::env::consts::OS == "windows" {
        return;
    }
    let path = fake_service_managers(scratch.path());
    let fake = scratch.path().join("fake");
    let dry_run = gluono(scratch.path())
        .env("PATH", &path)
        .args(["init", "--dry-run"])
        .output()
        .unwrap();
    assert!(dry_run.status.success(), "{dry_run:?}");
    let lines = stdout_lines(&dry_run);
    let unit = unit_path(scratch.path());
    let unit_at = lines
        .iter()
        .position(|line| *line == unit.display().to_string())
        .unwrap_or_else(|| panic!("{lines:?}"));
    assert!(
        lines[unit_at + 1..]
            .iter()
            .any(|line| line.starts_with('+') && line.contains("Gluono's service.")),
        "{lines:?}"
    );
    let start_place = if std::env::consts::OS == "macos" {
        "com.gluono.service".to_owned()
    } else {
        unit.parent()
            .unwrap()
            .join("default.target.wants/gluono.service")
            .display()
            .to_string()
    };
    assert!(lines[lines.len() - 2].ends_with(&start_place), "{lines:?}");
    assert_eq!(lines.last().unwrap(), "+ enabled", "{lines:?}");
    assert!(!unit.exists());
    let calls = fs::read_to_string(fake.join("calls")).unwrap_or_default();
    for verb in [
        "enable",
        "disable",
        "start",
        "daemon-reload",
        "bootstrap",
        "bootout",
    ] {
        assert!(
            !calls
                .lines()
                .any(|call| call.split(' ').any(|word| word == verb)),
            "{calls}"
        );
    }
    let init = gluono(scratch.path())
        .env("PATH", &path)
        .args(["init", "--yes"])
        .output()
        .unwrap();
    assert!(init.status.success(), "{init:?}");
    let program = fs::canonicalize(env!("CARGO_BIN_EXE_gluono")).unwrap();
    let text = fs::read_to_string(&unit).unwrap();
    assert!(text.contains(program.to_str().unwrap()), "{text}");
    let lines = stdout_lines(&init);
    let is_running = lines.contains(&"Gluono's service runs already.".to_owned());
    assert!(
        is_running || lines.contains(&"Gluono's service is started.".to_owned()),
        "{lines:?}"
    );
    let state = if std::env::consts::OS == "macos" {
        ["running", "loaded"]
    } else {
        ["active", "enabled"]
    };
    assert!(is_running || fake.join(state[0]).exists());
    if std::env::consts::OS != "macos" {
        assert!(fake.join(state[1]).exists());
    }
    let status = gluono(scratch.path())
        .env("PATH", &path)
        .args(["settings", "show"])
        .output()
        .unwrap();
    let lines = stdout_lines(&status);
    assert!(
        lines.contains(&format!(
            "Registration: {} · starts at login",
            unit.display()
        )),
        "{lines:?}"
    );
    let deinit = gluono(scratch.path())
        .env("PATH", &path)
        .args(["deinit", "--yes"])
        .output()
        .unwrap();
    assert!(deinit.status.success(), "{deinit:?}");
    let lines = stdout_lines(&deinit);
    assert!(lines.contains(&unit.display().to_string()), "{lines:?}");
    assert!(
        lines.contains(&"Stops the service and removes its registration.".to_owned()),
        "{lines:?}"
    );
    assert!(lines.contains(&"Gluono's service is stopped and removed.".to_owned()));
    assert!(!unit.exists());
    for file in state {
        assert!(!fake.join(file).exists(), "{file}");
    }
    let again = gluono(scratch.path())
        .env("PATH", &path)
        .args(["deinit", "--yes"])
        .output()
        .unwrap();
    assert!(again.status.success(), "{again:?}");
    assert_eq!(
        stdout_lines(&again),
        ["git's configuration has no line of Gluono's."]
    );
}

/// Returns whether a program listens on the service's port.
fn is_service_port_taken() -> bool {
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], SERVICE_PORT));
    std::net::TcpStream::connect_timeout(&address, Duration::from_millis(500)).is_ok()
}

/// Waits up to 30 seconds until the service's port is taken or free.
fn wait_for_service_port(is_taken: bool) {
    let started = Instant::now();
    while is_service_port_taken() != is_taken {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "the port is still {}",
            if is_taken { "free" } else { "taken" }
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Runs `gluono deinit --yes` when dropped, so that a failed test leaves
/// no service running.
struct DeinitOnDrop<'a> {
    scratch: &'a Path,
    path: &'a std::ffi::OsStr,
}

impl Drop for DeinitOnDrop<'_> {
    fn drop(&mut self) {
        let _ = gluono(self.scratch)
            .env("PATH", self.path)
            .args(["deinit", "--yes"])
            .output();
    }
}

#[test]
fn an_init_with_no_user_session_starts_the_service_and_a_deinit_stops_it() {
    let _port = lock_service_port();
    let scratch = tempfile::tempdir().unwrap();
    // The service of a machine's own init keeps the port.
    if !has_git() || std::env::consts::OS == "windows" || is_service_port_taken() {
        return;
    }
    let path = fake_service_managers(scratch.path());
    fs::write(scratch.path().join("fake").join("no_session"), "").unwrap();
    let _deinit = DeinitOnDrop {
        scratch: scratch.path(),
        path: &path,
    };
    let init = gluono(scratch.path())
        .env("PATH", &path)
        .args(["init", "--yes"])
        .output()
        .unwrap();
    assert!(init.status.success(), "{init:?}");
    let lines = stdout_lines(&init);
    let manager = if std::env::consts::OS == "macos" {
        "launchd"
    } else {
        "systemd"
    };
    let no_session = format!("This account has no {manager} session.");
    assert!(lines.contains(&"git is set up to use Gluono.".to_owned()));
    assert_eq!(
        lines.last().unwrap(),
        &format!(
            "Gluono's service runs now and does not start at login on this machine. {no_session}"
        )
    );
    assert!(!unit_path(scratch.path()).exists());
    wait_for_service_port(true);
    let status = gluono(scratch.path())
        .env("PATH", &path)
        .args(["settings", "show"])
        .output()
        .unwrap();
    let lines = stdout_lines(&status);
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with(&format!("Service: 127.0.0.1:{SERVICE_PORT} · Gluono "))),
        "{lines:?}"
    );
    assert!(
        lines.contains(&format!(
            "Registration: none · does not start at login. {no_session}"
        )),
        "{lines:?}"
    );
    let deinit = gluono(scratch.path())
        .env("PATH", &path)
        .args(["deinit", "--yes"])
        .output()
        .unwrap();
    assert!(deinit.status.success(), "{deinit:?}");
    let lines = stdout_lines(&deinit);
    assert!(
        lines.contains(&format!(
            "Stops the service that listens on 127.0.0.1:{SERVICE_PORT}"
        )),
        "{lines:?}"
    );
    assert!(
        lines.contains(&"Gluono's service is stopped.".to_owned()),
        "{lines:?}"
    );
    wait_for_service_port(false);
}

#[test]
fn a_dev_init_registers_no_service() {
    let scratch = tempfile::tempdir().unwrap();
    if !has_git() {
        return;
    }
    let path = fake_service_managers(scratch.path());
    let init = gluono(scratch.path())
        .env("PATH", &path)
        .args(["--dev", "init", "--yes"])
        .output()
        .unwrap();
    assert!(init.status.success(), "{init:?}");
    assert!(
        stdout_lines(&init)
            .contains(&"--dev registers no service. Start it with gluono --dev serve.".to_owned())
    );
    assert!(!scratch.path().join("fake").join("calls").exists());
    assert!(!scratch.path().join("home").exists());
}

/// Returns a `PATH` of one scratch directory: a link to git, no git-lfs, no
/// package manager, and the fake programs given.
#[cfg(unix)]
fn path_with_git_alone(scratch: &Path, programs: &[(&str, &str)]) -> std::ffi::OsString {
    let bin = scratch.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let git = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|directory| directory.join("git"))
        .find(|program| program.is_file())
        .unwrap();
    std::os::unix::fs::symlink(git, bin.join("git")).unwrap();
    for (name, text) in programs {
        fakes::write_program(&bin.join(name), text);
    }
    bin.into_os_string()
}

#[cfg(unix)]
#[test]
fn a_missing_git_lfs_with_no_package_manager_is_refused() {
    let scratch = tempfile::tempdir().unwrap();
    if !has_git() {
        return;
    }
    let path = path_with_git_alone(scratch.path(), &[]);
    let output = gluono(scratch.path())
        .env("PATH", &path)
        .args(["init", "--yes"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        format!("{}\n", no_package_manager_text("git-lfs"))
    );
    assert!(!scratch.path().join("gitconfig").exists());
}

/// Returns the refusal of missing programs on this system with none of
/// its package managers.
fn no_package_manager_text(programs: &str) -> String {
    match std::env::consts::OS {
        "macos" => format!(
            "{programs} missing, and Homebrew is not installed. Install Homebrew from \
             https://brew.sh, then run gluono init again."
        ),
        "windows" => format!(
            "{programs} missing, and winget is not installed. Install winget from \
             https://aka.ms/getwinget, then run gluono init again."
        ),
        _ => format!(
            "{programs} missing, and none of apt, dnf, pacman, zypper is installed. Install \
             {programs} with this system's package manager, then run gluono init again."
        ),
    }
}

#[test]
fn a_system_with_no_git_and_no_package_manager_is_told_what_installs_them() {
    let scratch = tempfile::tempdir().unwrap();
    let bin = scratch.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let refusal = format!("{}\n", no_package_manager_text("git, git-lfs"));
    let output = gluono(scratch.path())
        .env("PATH", &bin)
        .args(["init", "--yes"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(String::from_utf8(output.stderr).unwrap(), refusal);
    let unanswered = gluono(scratch.path())
        .env("PATH", &bin)
        .arg("init")
        .output()
        .unwrap();
    assert_eq!(unanswered.status.code(), Some(1), "{unanswered:?}");
    assert_eq!(
        stdout_lines(&unanswered),
        ["Git of this account does not use Gluono."]
    );
    assert_eq!(String::from_utf8(unanswered.stderr).unwrap(), refusal);
    assert!(!scratch.path().join("gitconfig").exists());
}

#[cfg(unix)]
#[test]
fn a_git_that_fails_to_run_counts_as_missing() {
    let scratch = tempfile::tempdir().unwrap();
    let bin = scratch.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    // The `git` of macOS with no developer tools.
    fakes::write_program(
        &bin.join("git"),
        "#!/bin/sh\necho 'xcrun: error: invalid active developer path' >&2\nexit 1\n",
    );
    let output = gluono(scratch.path())
        .env("PATH", &bin)
        .args(["init", "--yes"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        format!("{}\n", no_package_manager_text("git, git-lfs"))
    );
}

#[cfg(unix)]
#[test]
fn a_package_manager_that_installs_nothing_leaves_git_lfs_missing() {
    let scratch = tempfile::tempdir().unwrap();
    if !has_git() {
        return;
    }
    let shell: std::path::PathBuf = ["/bin/sh", "/usr/bin/sh"]
        .into_iter()
        .map(std::path::PathBuf::from)
        .find(|program| program.is_file())
        .unwrap();
    let path = path_with_git_alone(
        scratch.path(),
        &[
            ("apt-get", "#!/bin/sh\nexit 0\n"),
            ("brew", "#!/bin/sh\nexit 0\n"),
            ("sudo", "#!/bin/sh\nexec \"$@\"\n"),
        ],
    );
    std::os::unix::fs::symlink(shell, Path::new(&path).join("sh")).unwrap();
    let declined = run_with_input(gluono(scratch.path()).env("PATH", &path).arg("init"), "n\n");
    assert_eq!(declined.status.code(), Some(1), "{declined:?}");
    assert_eq!(
        stdout_lines(&declined),
        [
            "Git of this account does not use Gluono.",
            "Missing: git-lfs"
        ]
    );
    let output = gluono(scratch.path())
        .env("PATH", &path)
        .args(["init", "--yes"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "git-lfs is not installed or does not run. Install it, then run gluono init again.\n"
    );
    assert!(!scratch.path().join("gitconfig").exists());
}

#[cfg(unix)]
#[test]
fn a_program_path_that_is_no_unicode_is_refused() {
    use std::os::unix::ffi::OsStrExt;

    let scratch = tempfile::tempdir().unwrap();
    // macOS keeps no file name that is no UTF-8.
    if !has_git() || std::env::consts::OS != "linux" {
        return;
    }
    let directory = scratch
        .path()
        .join(std::ffi::OsStr::from_bytes(b"tools-\xff"));
    fs::create_dir_all(&directory).unwrap();
    let program = directory.join("gluono");
    fs::copy(env!("CARGO_BIN_EXE_gluono"), &program).unwrap();
    let output = output_of_copied_program(
        scratch_command(&program, scratch.path()).args(["--dev", "init", "--yes"]),
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.starts_with("git's configuration cannot name ")
            && stderr.ends_with(". Move Gluono to a path of Unicode characters.\n"),
        "{stderr}"
    );
    assert!(!scratch.path().join("dev").join("gitconfig").exists());
}
