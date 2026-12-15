//! v147 (issue #71): run-level totals on `cluster --format json`.
//!
//! The document already had `groups[].file_count` and `groups[].bytes` but no
//! totals at the top. `files`, `bytes`, `group_count` and
//! `created_directories` are additive: every existing key keeps its name, type
//! and meaning.

mod support;

use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;
use support::schema::validate;

fn sandbox(tag: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("v147-cluster-totals-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("home")).expect("sandbox");
    root
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn run(home: &Path, args: &[&str]) -> Output {
    let mut command = ProcessCommand::new(env!("CARGO_BIN_EXE_kaseifu"));
    command
        .args(args)
        .env("HOME", home)
        .env("KASEIFU_KEY_SOURCE", "env")
        .env("KASEIFU_NO_COMPLETION_UPDATE", "1")
        .env("NO_COLOR", "1")
        .env_remove("JEV_API_KEY")
        .env_remove("JEV_API_URL")
        .env_remove("JEV_API_BASE_URL")
        .env_remove("JEV_MODEL");
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("kaseifu spawns");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match child.try_wait().expect("try_wait") {
            Some(_) => break,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                panic!("kaseifu exceeded the deadline");
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    child.wait_with_output().expect("collect output")
}

fn json_of(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "kaseifu must exit 0: {}",
        stderr_of(output)
    );
    serde_json::from_str(stdout_of(output).trim()).expect("stdout is JSON")
}

fn schema() -> Value {
    serde_json::from_str(
        kaseifu::schema::document_for("cluster")
            .expect("cluster schema")
            .json,
    )
    .expect("schema is JSON")
}

/// Two files with the same fixed modification date (so one date group).
fn dated_files(dir: &Path) {
    std::fs::create_dir_all(dir).expect("dir");
    let fixed = std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    for (name, bytes) in [("a.txt", b"aaa".as_slice()), ("b.txt", b"bbbbb".as_slice())] {
        let path = dir.join(name);
        std::fs::write(&path, bytes).expect("file");
        let file = std::fs::File::options()
            .write(true)
            .open(&path)
            .expect("open");
        file.set_times(std::fs::FileTimes::new().set_modified(fixed))
            .expect("set mtime");
    }
}

#[test]
fn v147_cluster_dry_run_reports_the_run_level_totals() {
    let root = sandbox("dry-run");
    let home = root.join("home");
    let dir = root.join("dir");
    dated_files(&dir);

    let output = run(
        &home,
        &[
            "cluster",
            dir.to_str().unwrap(),
            "--by-date",
            "--in-place",
            "--format",
            "json",
        ],
    );
    let json = json_of(&output);
    if let Err(error) = validate(&json, &schema()) {
        panic!("cluster document does not match its schema: {error}\n{json}");
    }
    let cluster = &json["cluster"];
    assert_eq!(cluster["executed"], false);
    assert_eq!(cluster["files"], 2);
    assert_eq!(cluster["bytes"], 8);
    assert_eq!(cluster["group_count"], 1);
    assert_eq!(cluster["created_directories"], 1);
    assert_eq!(cluster["groups"][0]["file_count"], 2);
    assert_eq!(cluster["groups"][0]["bytes"], 8);
    assert!(cluster["batch_id"].is_null());
    assert!(
        cluster["groups"][0]["create_directories"]
            .as_array()
            .expect("create_directories")
            .len()
            == 1
    );
    let planned = cluster["groups"][0]["create_directories"][0]
        .as_str()
        .expect("planned directory");
    assert!(!Path::new(planned).exists(), "a dry run creates nothing");
}

#[test]
fn v147_cluster_execute_reports_the_directories_it_created() {
    let root = sandbox("execute");
    let home = root.join("home");
    let dir = root.join("dir");
    dated_files(&dir);

    let output = run(
        &home,
        &[
            "cluster",
            dir.to_str().unwrap(),
            "--by-date",
            "--in-place",
            "--execute",
            "--format",
            "json",
        ],
    );
    let json = json_of(&output);
    if let Err(error) = validate(&json, &schema()) {
        panic!("cluster document does not match its schema: {error}\n{json}");
    }
    let cluster = &json["cluster"];
    assert_eq!(cluster["executed"], true);
    assert_eq!(cluster["files"], 2);
    assert_eq!(cluster["bytes"], 8);
    assert_eq!(cluster["group_count"], 1);
    assert_eq!(cluster["created_directories"], 1);
    assert!(cluster["batch_id"].is_string());
    let date = cluster["groups"][0]["date"]
        .as_str()
        .expect("the date folder name");
    assert!(dir.join(date).join("a.txt").is_file(), "{date}");
    assert!(dir.join(date).join("b.txt").is_file(), "{date}");
}

#[test]
fn v147_cluster_filing_into_an_existing_folder_creates_no_directory() {
    let root = sandbox("existing");
    let home = root.join("home");
    let dir = root.join("dir");
    let base = root.join("base");
    dated_files(&dir);
    std::fs::create_dir_all(&base).expect("base");

    let output = run(
        &home,
        &[
            "cluster",
            dir.to_str().unwrap(),
            "--to",
            base.to_str().unwrap(),
            "--format",
            "json",
        ],
    );
    let json = json_of(&output);
    if let Err(error) = validate(&json, &schema()) {
        panic!("cluster document does not match its schema: {error}\n{json}");
    }
    let cluster = &json["cluster"];
    assert_eq!(cluster["executed"], false);
    assert_eq!(cluster["files"], 2);
    assert_eq!(cluster["bytes"], 8);
    assert_eq!(cluster["group_count"], 1);
    assert_eq!(cluster["created_directories"], 0);
}
