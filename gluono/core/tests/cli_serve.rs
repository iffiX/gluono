//! Drives `gluono serve` through the built program, against scratch roots
//! and ports the system picks.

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

use std::fs;
use std::net::TcpListener;
use std::path::Path;
use std::process::Output;

use fakes::{
    LFS_OLD, LfsScratch, ServeProcess, git, gluono, has_git, http_get, lfs_oid, machine_key,
    slash_path, unused_port,
};

#[test]
fn serve_answers_its_version_and_stops_on_its_signal() {
    let scratch = tempfile::tempdir().unwrap();
    let service = ServeProcess::start(scratch.path());
    let (status, body) = http_get(service.port(), "/api/version");
    assert_eq!(status, "HTTP/1.1 200 OK");
    let version: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(version["name"], "gluono");
    assert_eq!(version["version"], env!("CARGO_PKG_VERSION"));
    let (status, _) = http_get(service.port(), "/s/lab-nas/acct/repo/objects/batch");
    assert!(status.starts_with("HTTP/1.1 401"), "{status}");
    let exit = service.stop();
    let log = fs::read_to_string(scratch.path().join("dev/state/service.log")).unwrap();
    assert!(log.contains("GET /api/version 200"), "{log}");
    assert!(
        !log.contains(&machine_key(&scratch.path().join("dev"))),
        "{log}"
    );
    // A system without a `kill` program has its process killed.
    if let Some(exit) = exit {
        assert!(exit.success(), "{exit:?}");
        assert!(log.trim_end().ends_with(" stop"), "{log}");
    }
}

#[test]
fn a_second_serve_beside_a_running_one_stops_with_its_reason() {
    let scratch = tempfile::tempdir().unwrap();
    let service = ServeProcess::start(scratch.path());
    let port = service.port().to_string();
    let output = gluono(scratch.path())
        .env("GLUONO_DEV_SERVICE_PORT", &port)
        .args(["--dev", "serve"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.ends_with(&format!(
            "Gluono's service already runs on 127.0.0.1:{port}.\n"
        )),
        "{stderr}"
    );
    service.stop();
}

/// Runs `gluono --dev` in a scratch root with the port repositories name.
fn gluono_on(scratch: &Path, named_port: u16, arguments: &[&str]) -> Output {
    let output = gluono(scratch)
        .env("GLUONO_DEV_SERVICE_PORT", named_port.to_string())
        .arg("--dev")
        .args(arguments)
        .output()
        .unwrap();
    assert!(output.status.success(), "{arguments:?}: {output:?}");
    output
}

/// Returns the port `config.json` of a scratch root records.
fn recorded_port(scratch: &Path) -> Option<u64> {
    let text = fs::read_to_string(scratch.join("dev").join("config.json")).unwrap();
    let config: serde_json::Value = serde_json::from_str(&text).unwrap();
    config["service_port"].as_u64()
}

/// Returns Gluono's git configuration file of a scratch root.
fn gluono_gitconfig(scratch: &Path) -> String {
    fs::read_to_string(scratch.join("dev").join("gluono.gitconfig")).unwrap()
}

/// Sends a GET with a machine key, and returns the status.
fn get_with_key(port: u16, path: &str, key: &str) -> u16 {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .get(format!("http://127.0.0.1:{port}{path}"))
            .basic_auth("gluono", Some(key))
            .send()
            .await
            .unwrap()
            .status()
            .as_u16()
    })
}

#[test]
fn two_roots_take_their_own_ports_and_keep_them() {
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let named = unused_port();
    let spare = [unused_port(), unused_port()];
    for root in [first.path(), second.path()] {
        gluono_on(root, named, &["install", "--yes"]);
    }
    let installed = gluono_gitconfig(first.path());
    assert!(!installed.contains("insteadOf = http://"), "{installed}");
    let first_service = ServeProcess::start_on(first.path(), named, &spare);
    assert_eq!(first_service.port(), named);
    let second_service = ServeProcess::start_on(second.path(), named, &spare);
    assert_eq!(second_service.port(), spare[0]);
    assert_eq!(recorded_port(first.path()), None);
    assert_eq!(recorded_port(second.path()), Some(u64::from(spare[0])));
    assert_eq!(gluono_gitconfig(first.path()), installed);
    let moved = gluono_gitconfig(second.path());
    assert!(
        moved.contains(&format!(
            "[url \"http://127.0.0.1:{}/\"]\n\tinsteadOf = http://127.0.0.1:{named}/\n",
            spare[0]
        )),
        "{moved}"
    );
    assert!(
        moved.contains(&format!("[credential \"http://127.0.0.1:{}\"]", spare[0])),
        "{moved}"
    );
    assert!(!moved.contains(&format!("[credential \"http://127.0.0.1:{named}\"]")));
    let first_key = machine_key(&first.path().join("dev"));
    let second_key = machine_key(&second.path().join("dev"));
    assert_eq!(get_with_key(named, "/api/state", &first_key), 200);
    assert_eq!(get_with_key(spare[0], "/api/state", &second_key), 200);
    assert_eq!(get_with_key(named, "/api/state", &second_key), 403);
    assert_eq!(get_with_key(spare[0], "/api/state", &first_key), 403);
    let log = fs::read_to_string(second.path().join("dev/state/service.log")).unwrap();
    assert!(
        log.contains(&format!(
            "Z port 127.0.0.1:{named} is taken, moved to 127.0.0.1:{}\n",
            spare[0]
        )),
        "{log}"
    );
    first_service.stop();
    second_service.stop();
    let second_again = ServeProcess::start_on(second.path(), named, &spare);
    assert_eq!(second_again.port(), spare[0], "a recorded port is kept");
    let first_again = ServeProcess::start_on(first.path(), named, &spare);
    assert_eq!(first_again.port(), named);
    assert_eq!(gluono_gitconfig(first.path()), installed);
    assert_eq!(gluono_gitconfig(second.path()), moved);
    first_again.stop();
    second_again.stop();
}

#[test]
fn a_second_serve_of_one_root_is_refused_by_the_lock_with_its_port_free() {
    let scratch = tempfile::tempdir().unwrap();
    let state = scratch.path().join("dev").join("state");
    fs::create_dir_all(&state).unwrap();
    let lock = fs::File::create(state.join("service.lock")).unwrap();
    lock.try_lock().unwrap();
    let port = unused_port();
    let output = gluono(scratch.path())
        .env("GLUONO_DEV_SERVICE_PORT", port.to_string())
        .args(["--dev", "serve"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.ends_with(&format!(
            "Gluono's service already runs on 127.0.0.1:{port}.\n"
        )),
        "{stderr}"
    );
    assert!(TcpListener::bind(("127.0.0.1", port)).is_ok());
    drop(lock);
}

#[test]
fn every_port_held_stops_the_service_with_the_ports_tried() {
    let scratch = tempfile::tempdir().unwrap();
    let named = TcpListener::bind("127.0.0.1:0").unwrap();
    let spare = TcpListener::bind("127.0.0.1:0").unwrap();
    let ports = [
        named.local_addr().unwrap().port(),
        spare.local_addr().unwrap().port(),
    ];
    let output = gluono(scratch.path())
        .env("GLUONO_DEV_SERVICE_PORT", ports[0].to_string())
        .env("GLUONO_DEV_SERVICE_SPARE_PORTS", ports[1].to_string())
        .args(["--dev", "serve"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.ends_with(&format!(
            "Other programs listen on 127.0.0.1:{}, {}. Stop one, then run gluono serve again.\n",
            ports[0], ports[1]
        )),
        "{stderr}"
    );
    assert_eq!(recorded_port(scratch.path()), None);
}

/// Returns whether git-lfs runs.
fn has_git_lfs() -> bool {
    has_git()
        && std::process::Command::new("git")
            .args(["lfs", "version"])
            .output()
            .is_ok_and(|output| output.status.success())
}

#[test]
fn a_push_through_a_moved_service_sends_the_holder_of_the_named_port_nothing() {
    if !has_git_lfs() {
        // Each runner of CI has git-lfs, and the case runs on each system.
        assert!(std::env::var_os("CI").is_none(), "git-lfs is missing");
        return;
    }
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let dev = root.join("dev");
    fs::create_dir_all(&dev).unwrap();
    let global = dev.join("gitconfig");
    fs::write(
        &global,
        "[user]\n\tname = Lab User\n\temail = user@lab.invalid\n[init]\n\tdefaultBranch = main\n",
    )
    .unwrap();
    let holder = TcpListener::bind("127.0.0.1:0").unwrap();
    holder.set_nonblocking(true).unwrap();
    let named = holder.local_addr().unwrap().port();
    let spare = unused_port();
    let nas = root.join("nas");
    fs::create_dir_all(&nas).unwrap();
    gluono_on(root, named, &["install", "--yes"]);
    gluono_on(
        root,
        named,
        &[
            "storage",
            "add",
            "--yes",
            "--kind",
            "directory",
            "--path",
            nas.to_str().unwrap(),
            "--name",
            "lab-nas",
        ],
    );
    let mut service = ServeProcess::start_on(root, named, &[spare]);
    assert_eq!(service.port(), spare);
    let run_git = |folder: &Path, arguments: &[&str]| {
        let output = git(root, &global)
            .env("GLUONO_DEV_SERVICE_PORT", named.to_string())
            .current_dir(folder)
            .args(arguments)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {arguments:?}: {output:?}");
        output
    };
    let remote = root.join("remote.git");
    fs::create_dir_all(&remote).unwrap();
    run_git(&remote, &["init", "-q", "--bare"]);
    let work = root.join("work");
    fs::create_dir_all(&work).unwrap();
    run_git(&work, &["init", "-q"]);
    fs::write(
        work.join(".lfsconfig"),
        format!("[lfs]\n\turl = http://127.0.0.1:{named}/s/lab-nas/acct/repo\n"),
    )
    .unwrap();
    fs::write(
        work.join(".gitattributes"),
        "*.bin filter=lfs diff=lfs merge=lfs -text\n",
    )
    .unwrap();
    let contents: String = (0..20_000).map(|n| format!("{:x}", n * 7919)).collect();
    fs::write(work.join("data.bin"), &contents).unwrap();
    run_git(&work, &["add", "-A"]);
    run_git(&work, &["commit", "-q", "-m", "one"]);
    let remote_address = format!("file:///{}", slash_path(&remote).trim_start_matches('/'));
    run_git(&work, &["push", "-q", &remote_address, "main"]);
    let oid = lfs_oid(&contents);
    let stored = nas
        .join("acct")
        .join("repo")
        .join(&oid[0..2])
        .join(&oid[2..4])
        .join(&oid);
    assert_eq!(fs::read_to_string(&stored).unwrap(), contents);
    let clone = root.join("clone");
    run_git(
        root,
        &["clone", "-q", &remote_address, clone.to_str().unwrap()],
    );
    assert_eq!(
        lfs_oid(&fs::read_to_string(clone.join("data.bin")).unwrap()),
        oid
    );
    let reached = holder.accept();
    assert!(
        matches!(&reached, Err(error) if error.kind() == std::io::ErrorKind::WouldBlock),
        "the holder of the named port got {reached:?}"
    );
    service.wait_for_line(" POST /s/lab-nas/acct/repo/objects/batch 200 ");
    let key = machine_key(&dev);
    service.stop();
    let log = fs::read_to_string(dev.join("state").join("service.log")).unwrap();
    assert!(log.contains(&format!("start 127.0.0.1:{spare} ")), "{log}");
    assert!(!log.contains(&key), "{log}");
}

#[test]
fn the_service_takes_back_at_its_start_what_a_local_branch_never_pushed_uses() {
    let Some(mut scratch) = LfsScratch::with_storage() else {
        return;
    };
    let holder = TcpListener::bind("127.0.0.1:0").unwrap();
    holder.set_nonblocking(true).unwrap();
    let named = holder.local_addr().unwrap().port();
    let spare = unused_port();
    scratch.new_remote("acme/atlas");
    let work = scratch.new_clone("work", "acme/atlas", "acme/atlas");
    fs::write(
        work.join(".lfsconfig"),
        format!("[lfs]\n\turl = http://127.0.0.1:{named}/s/lab-nas/acme/atlas\n"),
    )
    .unwrap();
    scratch.put_file(&work, "data.bin", "V0");
    scratch.commit(&work, "V0");
    scratch.put_file(&work, "data.bin", "V1");
    let kept = scratch.commit(&work, "V1");
    scratch.git(&work, &["branch", "kept", &kept]);
    scratch.put_file(&work, "data.bin", "V2");
    scratch.commit(&work, "V2");
    scratch.git(&work, &["push", "-q", "origin", "main"]);
    scratch.store("acme/atlas", "V2", LFS_OLD);
    let trash = scratch.storage.join("_gluono/trash/acme/atlas");
    fs::create_dir_all(&trash).unwrap();
    for name in ["V0", "V1"] {
        fs::write(trash.join(scratch.oid(name)), &scratch.contents[name]).unwrap();
    }
    scratch.record_folders(&[("acme/atlas", &work)]);
    let mut service = ServeProcess::start_on(scratch.path(), named, &[spare]);
    let purge = service.wait_for_line(" purge lab-nas ");
    let taken = format!("take back lab-nas acme/atlas {}", &scratch.oid("V1")[..8]);
    service.stop();
    drop(holder);
    let log =
        fs::read_to_string(scratch.path().join("dev").join("state").join("service.log")).unwrap();
    assert!(log.contains(&taken), "{log}");
    assert!(!log.contains(&scratch.oid("V0")[..8]), "{log}");
    assert!(purge.ends_with("deleted 0 kept 1"), "{purge}");
    assert_eq!(scratch.names_under("_gluono/trash/acme/atlas/"), ["V0"]);
    assert_eq!(scratch.names_under("acme/atlas/"), ["V1", "V2"]);
}
