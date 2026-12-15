//! v147 (issue #71): JSON Schema for every `--format json` document and
//! `kaseifu schema <command>`.
//!
//! The schemas under `schemas/cli-*.json` are the canonical source; the binary
//! embeds them with `include_str!`. The tests below check that the registry and
//! the files agree, that `kaseifu schema` prints them without writing anything,
//! and that the real binary's documents for the commands that can run without
//! a live service validate against them. Validation is the small structural
//! walk in `tests/support/schema.rs` (type, required, properties, items, enum,
//! oneOf, local $ref); the repository has no JSON Schema crate.

mod support;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Output, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::Value;
use support::schema::validate;

const DUMMY_KEY: &str = "test-key-not-a-secret-0123456789";

fn sandbox(tag: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("v147-schema-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("sandbox");
    root
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn schema_of(command: &str) -> Value {
    let document = kaseifu::schema::document_for(command).expect("schema document");
    serde_json::from_str(document.json).expect("schema is JSON")
}

/// The schema command's own document must validate against its schema.
fn assert_matches(command: &str, label: &str, value: &Value) {
    if let Err(error) = validate(value, &schema_of(command)) {
        panic!("{label} does not match the {command} schema: {error}\n{value}");
    }
}

fn json_stdout(output: &Output) -> Value {
    serde_json::from_str(stdout_of(output).trim()).unwrap_or_else(|error| {
        panic!(
            "stdout must be one JSON document ({error}): {}\nstderr: {}",
            stdout_of(output),
            stderr_of(output)
        )
    })
}

fn wait_for(mut command: ProcessCommand) -> Output {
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
                let output = child.wait_with_output().expect("collect output");
                panic!(
                    "kaseifu exceeded the deadline: {}\n{}",
                    stdout_of(&output),
                    stderr_of(&output)
                );
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    child.wait_with_output().expect("collect output")
}

/// Run the binary in an isolated HOME and working directory.
fn run(home: &Path, cwd: &Path, envs: &[(&str, &str)], args: &[&str]) -> Output {
    let mut command = ProcessCommand::new(env!("CARGO_BIN_EXE_kaseifu"));
    command
        .args(args)
        .current_dir(cwd)
        .env("HOME", home)
        .env("KASEIFU_KEY_SOURCE", "env")
        .env("KASEIFU_NO_COMPLETION_UPDATE", "1")
        .env("NO_COLOR", "1")
        .env_remove("JEV_API_KEY")
        .env_remove("JEV_API_URL")
        .env_remove("JEV_API_BASE_URL")
        .env_remove("JEV_MODEL")
        .env_remove("KASEIFU_DEBUG");
    for (key, value) in envs {
        command.env(key, value);
    }
    wait_for(command)
}

fn ok_json(home: &Path, cwd: &Path, envs: &[(&str, &str)], args: &[&str]) -> Value {
    let output = run(home, cwd, envs, args);
    assert!(
        output.status.success(),
        "{args:?} must exit 0: {}",
        stderr_of(&output)
    );
    json_stdout(&output)
}

// ---------------------------------------------------------------------------
// Registry and files
// ---------------------------------------------------------------------------

#[test]
fn v147_every_cli_schema_file_is_registered_and_embedded_verbatim() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("schemas");
    let mut files: Vec<String> = std::fs::read_dir(&dir)
        .expect("schemas directory")
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().to_string_lossy().to_string();
            (name.starts_with("cli-") && name.ends_with(".json")).then_some(name)
        })
        .collect();
    files.sort();

    let mut registered: Vec<String> = kaseifu::schema::SCHEMAS
        .iter()
        .map(|document| document.file.to_string())
        .collect();
    registered.sort();
    assert_eq!(
        registered, files,
        "every cli-*.json file has a registry entry"
    );

    for document in kaseifu::schema::SCHEMAS {
        let text = std::fs::read_to_string(dir.join(document.file)).expect("schema file");
        assert_eq!(
            document.json, text,
            "{} must be embedded byte for byte",
            document.file
        );
        let value: Value = serde_json::from_str(&text).expect("schema parses");
        assert_eq!(
            value["$schema"], "https://json-schema.org/draft/2020-12/schema",
            "{} names draft 2020-12",
            document.file
        );
        assert_eq!(
            value["$id"].as_str(),
            Some(document.file.trim_end_matches(".json")),
            "{} carries its own $id",
            document.file
        );
        assert!(value["title"].is_string(), "{} has a title", document.file);
    }

    let mut commands = kaseifu::schema::commands();
    commands.sort();
    assert_eq!(commands.len(), kaseifu::schema::SCHEMAS.len());
    assert!(commands.contains(&"cluster"));
    assert_eq!(
        kaseifu::schema::document_for("rename").map(|document| document.command),
        Some("label"),
        "rename is the alias of label"
    );
    assert!(kaseifu::schema::document_for("nope").is_none());
}

// ---------------------------------------------------------------------------
// kaseifu schema <command>
// ---------------------------------------------------------------------------

#[test]
fn v147_schema_prints_the_embedded_schema_and_writes_nothing() {
    let root = sandbox("schema-command");
    let home = root.join("home");
    let work = root.join("work");
    let completions = root.join("completions");
    for dir in [&home, &work, &completions] {
        std::fs::create_dir_all(dir).expect("sandbox dir");
    }

    // Completion refresh is left ON on purpose: schema must not trigger it.
    let run_refresh = |args: &[&str]| {
        let mut command = ProcessCommand::new(env!("CARGO_BIN_EXE_kaseifu"));
        command
            .args(args)
            .current_dir(&work)
            .env("HOME", &home)
            .env("KASEIFU_COMPLETION_DIR", &completions)
            .env("KASEIFU_KEY_SOURCE", "env")
            .env_remove("KASEIFU_NO_COMPLETION_UPDATE")
            .env_remove("JEV_API_KEY")
            .env_remove("JEV_API_URL")
            .env_remove("JEV_MODEL");
        wait_for(command)
    };

    let expected = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("schemas/cli-cluster-run-v1.json"),
    )
    .expect("cluster schema file");
    let output = run_refresh(&["schema", "cluster"]);
    assert!(output.status.success(), "{}", stderr_of(&output));
    assert!(stderr_of(&output).is_empty(), "{}", stderr_of(&output));
    assert_eq!(
        output.stdout, expected,
        "schema cluster prints the file byte for byte"
    );
    serde_json::from_slice::<Value>(&output.stdout).expect("printed schema is JSON");

    // --format does not apply (the way skill show ignores it).
    for format in ["json", "rich", "auto"] {
        let formatted = run_refresh(&["--format", format, "schema", "cluster"]);
        assert!(formatted.status.success(), "{}", stderr_of(&formatted));
        assert_eq!(
            formatted.stdout, expected,
            "--format {format} must not wrap"
        );
    }
    let renamed = run_refresh(&["schema", "rename"]);
    assert!(renamed.status.success(), "{}", stderr_of(&renamed));
    assert_eq!(
        renamed.stdout,
        std::fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("schemas/cli-label-report-v1.json")
        )
        .expect("label schema file")
    );

    // Nothing was written anywhere the command could reach.
    assert!(
        !completions.join("_kaseifu").exists(),
        "schema must not refresh the completion script"
    );
    assert!(
        std::fs::read_dir(&home)
            .expect("home listing")
            .next()
            .is_none(),
        "schema must not write into HOME"
    );
    assert!(
        std::fs::read_dir(&work)
            .expect("work listing")
            .next()
            .is_none(),
        "schema must not write into the working directory"
    );

    // --help stays ASCII and exits 0.
    let help = run_refresh(&["schema", "--help"]);
    assert!(help.status.success(), "{}", stderr_of(&help));

    assert!(stdout_of(&help).is_ascii(), "schema --help must stay ASCII");
}

#[test]
fn v147_schema_refuses_a_missing_or_unknown_command_with_exit_two_and_a_list() {
    let root = sandbox("schema-usage");
    let home = root.join("home");
    let work = root.join("work");
    std::fs::create_dir_all(&home).expect("home");
    std::fs::create_dir_all(&work).expect("work");

    let listed = kaseifu::schema::commands().join(", ");
    for args in [vec!["schema"], vec!["schema", "nope"]] {
        let output = run(&home, &work, &[], &args);
        assert_eq!(output.status.code(), Some(2), "{args:?} is a usage error");
        assert!(output.stdout.is_empty(), "{args:?} prints no schema");
        let stderr = stderr_of(&output);
        assert!(
            stderr.contains(&listed),
            "{args:?} lists the commands:\n{stderr}"
        );
        if args.len() == 2 {
            assert!(stderr.contains("unknown schema command: nope"), "{stderr}");
        } else {
            assert!(stderr.contains("missing command"), "{stderr}");
        }
    }
}

// ---------------------------------------------------------------------------
// Documents printed by commands that need no terminal or live service
// ---------------------------------------------------------------------------

#[test]
fn v147_offline_command_documents_match_their_schemas() {
    let root = sandbox("offline");
    let home = root.join("home");
    let work = root.join("work");
    let completions = root.join("completions");
    let repo = root.join("repo");
    let repo_inbox = repo.join("inbox");
    let destination = root.join("destination");
    let source_dir = root.join("sources");
    for dir in [
        &home,
        &work,
        &completions,
        &repo,
        &repo_inbox,
        &destination,
        &source_dir,
    ] {
        std::fs::create_dir_all(dir).expect("sandbox dir");
    }
    let note = work.join("note.txt");
    std::fs::write(&note, "hello from the schema test").expect("note file");
    let first = source_dir.join("first.txt");
    let second = source_dir.join("second.txt");
    std::fs::write(&first, "one").expect("first");
    std::fs::write(&second, "two").expect("second");

    // inspect: the FileContext document.
    let inspected = ok_json(
        &home,
        &work,
        &[],
        &["inspect", note.to_str().unwrap(), "--format", "json"],
    );
    assert_matches("inspect", "inspect", &inspected);

    // no subcommand: the usage guidance.
    let usage = ok_json(&home, &work, &[], &["--format", "json"]);
    assert_matches("usage", "usage guidance", &usage);

    // config show and config set.
    let shown = ok_json(&home, &work, &[], &["config", "show", "--format", "json"]);
    assert_matches("config", "config show", &shown);
    let updated = ok_json(
        &home,
        &work,
        &[],
        &[
            "config",
            "set",
            "jev.model",
            "jev-latest",
            "--format",
            "json",
        ],
    );
    assert_matches("config", "config set", &updated);

    // auth status, set-key and remove-key in the env mode (no Keychain call).
    for args in [
        vec!["auth", "status", "--format", "json"],
        vec!["auth", "set-key", "--format", "json"],
        vec!["auth", "remove-key", "--format", "json"],
    ] {
        let value = ok_json(&home, &work, &[], &args);
        assert_matches("auth", &format!("{args:?}"), &value);
    }

    // doctor.
    let doctor = ok_json(&home, &work, &[], &["doctor", "--format", "json"]);
    assert_matches("doctor", "doctor", &doctor);

    // uninstall (a dry-run plan).
    let uninstall = ok_json(&home, &work, &[], &["uninstall", "--format", "json"]);
    assert_matches("uninstall", "uninstall", &uninstall);

    // completions --install.
    let installed = ok_json(
        &home,
        &work,
        &[],
        &[
            "completions",
            "zsh",
            "--install",
            "--dir",
            completions.to_str().unwrap(),
            "--format",
            "json",
        ],
    );
    assert_matches("completions", "completions --install", &installed);

    // skill install (preview and write), check and scan.
    let install_preview = ok_json(
        &home,
        &work,
        &[],
        &[
            "skill",
            "install",
            "--to",
            repo.to_str().unwrap(),
            "--format",
            "json",
        ],
    );
    assert_matches("skill", "skill install preview", &install_preview);
    let install_write = ok_json(
        &home,
        &work,
        &[],
        &[
            "skill",
            "install",
            "--to",
            repo.to_str().unwrap(),
            "--write",
            "--format",
            "json",
        ],
    );
    assert_matches("skill", "skill install write", &install_write);
    let skill_path = repo.join(".github/skills/kaseifu/SKILL.md");
    let checked = ok_json(
        &home,
        &work,
        &[],
        &[
            "skill",
            "check",
            "--path",
            skill_path.to_str().unwrap(),
            "--format",
            "json",
        ],
    );
    assert_matches("skill", "skill check", &checked);
    let scanned = ok_json(
        &home,
        &work,
        &[],
        &[
            "skill",
            "install",
            "--scan",
            repo.to_str().unwrap(),
            "--format",
            "json",
        ],
    );
    assert_matches("skill", "skill install --scan", &scanned);

    // policy add (preview and write) and list.
    let policy_file = repo.join(".kaseifu.toml");
    let add_preview = ok_json(
        &home,
        &work,
        &[],
        &[
            "policy",
            "add",
            "--glob",
            "*.md",
            "--destination",
            "inbox/",
            "--name",
            "notes",
            "--file",
            policy_file.to_str().unwrap(),
            "--format",
            "json",
        ],
    );
    assert_matches("policy", "policy add preview", &add_preview);
    let add_write = ok_json(
        &home,
        &work,
        &[],
        &[
            "policy",
            "add",
            "--glob",
            "*.md",
            "--destination",
            "inbox/",
            "--name",
            "notes",
            "--file",
            policy_file.to_str().unwrap(),
            "--write",
            "--format",
            "json",
        ],
    );
    assert_matches("policy", "policy add write", &add_write);
    let listed = ok_json(
        &home,
        &work,
        &[],
        &[
            "policy",
            "list",
            "--file",
            policy_file.to_str().unwrap(),
            "--format",
            "json",
        ],
    );
    assert_matches("policy", "policy list", &listed);

    // move: one path and several paths (dry runs).
    let one = ok_json(
        &home,
        &work,
        &[],
        &[
            "move",
            note.to_str().unwrap(),
            "--to",
            destination.to_str().unwrap(),
            "--format",
            "json",
        ],
    );
    assert_matches("move", "move one path", &one);
    let many = ok_json(
        &home,
        &work,
        &[],
        &[
            "move",
            first.to_str().unwrap(),
            second.to_str().unwrap(),
            "--to",
            destination.to_str().unwrap(),
            "--format",
            "json",
        ],
    );
    assert_matches("move", "move several paths", &many);

    // undo against an empty journal.
    let undone = ok_json(&home, &work, &[], &["undo", "--format", "json"]);
    assert_matches("undo", "undo", &undone);

    // upload: a dry run (no credential is read).
    let uploaded = ok_json(
        &home,
        &work,
        &[],
        &[
            "upload",
            note.to_str().unwrap(),
            "--to",
            "s3://bucket-name/backup",
            "--format",
            "json",
        ],
    );
    assert_matches("upload", "upload", &uploaded);

    // duplicates: the index is a fake `mdfind` that answers nothing.
    let fake_bin = root.join("bin");
    std::fs::create_dir_all(&fake_bin).expect("fake bin");
    let mdfind = fake_bin.join("mdfind");
    std::fs::write(&mdfind, "#!/bin/sh\nexit 0\n").expect("fake mdfind");
    std::fs::set_permissions(&mdfind, std::fs::Permissions::from_mode(0o755))
        .expect("fake mdfind executable");
    let path = format!(
        "{}:{}",
        fake_bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let anchor = work.join("anchor.bin");
    std::fs::write(&anchor, b"anchor bytes that are not shared").expect("anchor");
    let duplicated = ok_json(
        &home,
        &work,
        &[("PATH", &path)],
        &["duplicates", anchor.to_str().unwrap(), "--format", "json"],
    );
    assert_matches("duplicates", "duplicates", &duplicated);

    // label: the guidance and the management documents.
    let guidance = ok_json(&home, &work, &[], &["label", "--format", "json"]);
    assert_matches("label", "label guidance", &guidance);
    let patterns = ok_json(
        &home,
        &work,
        &[],
        &["label", "--patterns", "--format", "json"],
    );
    assert_matches("label", "label patterns", &patterns);
    let saved = ok_json(
        &home,
        &work,
        &[],
        &[
            "label",
            "--save-preset",
            "probe",
            "--template",
            "{title}",
            "--format",
            "json",
        ],
    );
    assert_matches("label", "label save preset", &saved);
    let default = ok_json(
        &home,
        &work,
        &[],
        &["label", "--show-default", "--format", "json"],
    );
    assert_matches("label", "label default", &default);
    let deleted = ok_json(
        &home,
        &work,
        &[],
        &["label", "--delete-preset", "probe", "--format", "json"],
    );
    assert_matches("label", "label delete preset", &deleted);

    // setup: without a terminal the intro document is printed before the
    // prompt fails; the document must still be the schema's intro shape.
    let setup = run(&home, &work, &[], &["setup", "--format", "json"]);
    assert!(!setup.status.success(), "setup needs a terminal for input");
    let intro = json_stdout(&setup);
    assert_matches("setup", "setup intro", &intro);
}

// ---------------------------------------------------------------------------
// classify / organize with a local Jev mock
// ---------------------------------------------------------------------------

struct MockJev {
    endpoint: String,
    _handle: JoinHandle<()>,
}

impl MockJev {
    fn start(choice: &str, probabilities: &str) -> Self {
        let body = format!(
            r#"{{"model":"jev-latest","answers":{{"destination":{{"type":"choice","choice":"{choice}","probabilities":{probabilities}}}}}}}"#
        );
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind mock server");
        let address = listener.local_addr().expect("mock address");
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let _ = read_http_request(&mut stream);
                write_http_response(&mut stream, 200, &body);
            }
        });
        Self {
            endpoint: format!("http://{address}"),
            _handle: handle,
        }
    }
}

fn read_http_request(stream: &mut TcpStream) -> String {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut data = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        if let Some(header_end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            let headers = String::from_utf8_lossy(&data[..header_end]).to_string();
            let content_length = headers
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())?
                })
                .unwrap_or(0);
            if data.len() >= header_end + 4 + content_length {
                break;
            }
        }
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => data.extend_from_slice(&buffer[..read]),
        }
    }
    String::from_utf8_lossy(&data).into_owned()
}

fn write_http_response(stream: &mut TcpStream, code: u16, body: &str) {
    let response = format!(
        "HTTP/1.1 {code} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

#[test]
fn v147_classify_and_organize_documents_match_their_schemas() {
    let root = sandbox("jev");
    let home = root.join("home");
    let repo = root.join("repo");
    let inbox = repo.join("inbox");
    let alpha = repo.join("dest-alpha");
    let beta = repo.join("dest-beta");
    let fake_bin = root.join("bin");
    for dir in [&home, &repo, &inbox, &alpha, &beta, &fake_bin] {
        std::fs::create_dir_all(dir).expect("sandbox dir");
    }
    let target = inbox.join("vacation-note-2026.txt");
    std::fs::write(&target, "hello from the schema test").expect("target");
    std::fs::write(alpha.join("vacation-note-copy.txt"), "a").expect("alpha evidence");
    std::fs::write(beta.join("vacation-note-draft.txt"), "b").expect("beta evidence");

    let mut script = String::from("#!/bin/sh\n");
    for hit in [
        alpha.join("vacation-note-copy.txt"),
        beta.join("vacation-note-draft.txt"),
    ] {
        script.push_str(&format!("printf '%s\\n' '{}'\n", hit.display()));
    }
    let mdfind = fake_bin.join("mdfind");
    std::fs::write(&mdfind, script).expect("fake mdfind");
    std::fs::set_permissions(&mdfind, std::fs::Permissions::from_mode(0o755))
        .expect("fake mdfind executable");
    let path = format!(
        "{}:{}",
        fake_bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let server = MockJev::start("D1", r#"{"D1":0.90,"D2":0.05,"NONE":0.05}"#);
    let envs = [
        ("PATH", path.as_str()),
        ("JEV_API_URL", server.endpoint.as_str()),
        ("JEV_API_KEY", DUMMY_KEY),
    ];

    let classify = ok_json(
        &home,
        &repo,
        &envs,
        &["classify", target.to_str().unwrap(), "--format", "json"],
    );
    assert_matches("classify", "classify", &classify);
    let explained = ok_json(
        &home,
        &repo,
        &envs,
        &[
            "classify",
            target.to_str().unwrap(),
            "--keywords",
            "invoice",
            "--explain",
            "--format",
            "json",
        ],
    );
    assert_matches("classify", "classify --keywords --explain", &explained);

    let organized = ok_json(
        &home,
        &repo,
        &envs,
        &["organize", target.to_str().unwrap(), "--format", "json"],
    );
    assert_matches("organize", "organize", &organized);
    let organized_explained = ok_json(
        &home,
        &repo,
        &envs,
        &[
            "organize",
            target.to_str().unwrap(),
            "--keywords",
            "invoice",
            "--explain",
            "--format",
            "json",
        ],
    );
    assert_matches(
        "organize",
        "organize --keywords --explain",
        &organized_explained,
    );

    let selected = ok_json(
        &home,
        &repo,
        &envs,
        &[
            "organize",
            target.to_str().unwrap(),
            "--select",
            "--format",
            "json",
        ],
    );
    assert_matches("organize", "organize --select", &selected);

    let to = ok_json(
        &home,
        &repo,
        &envs,
        &[
            "organize",
            target.to_str().unwrap(),
            "--to",
            alpha.to_str().unwrap(),
            "--format",
            "json",
        ],
    );
    assert_matches("organize", "organize --to", &to);

    // A repository rule decides without Jev and adds the `rule` object.
    let rule_repo = root.join("rule-repo");
    let rule_inbox = rule_repo.join("inbox");
    std::fs::create_dir_all(&rule_inbox).expect("rule repo");
    std::fs::write(
        rule_repo.join(".kaseifu.toml"),
        "[[rule]]\nname = \"notes\"\nmatch_glob = \"*.md\"\ndestination = \"inbox/\"\nreason = \"loose notes belong in the inbox\"\n",
    )
    .expect("policy");
    let rule_note = rule_repo.join("note.md");
    std::fs::write(&rule_note, "# note\n").expect("rule note");
    let ruled = ok_json(
        &home,
        &rule_repo,
        &envs,
        &["organize", rule_note.to_str().unwrap(), "--format", "json"],
    );
    assert_matches("organize", "organize (repository rule)", &ruled);
    assert!(
        ruled.get("rule").is_some(),
        "the rule object is in the report"
    );
}

// ---------------------------------------------------------------------------
// Documents built by the writers without a live run
// ---------------------------------------------------------------------------

#[test]
fn v147_organize_outcome_and_explanation_variants_match_the_schema() {
    use kaseifu::classifier::keywords::KeywordDelivery;
    use kaseifu::models::decision::{DecisionAction, JevDecision};
    use kaseifu::operations::organize::{OrganizeOutcome, OrganizeReport};
    use kaseifu::operations::plan::PlanError;
    use kaseifu::policy::decision::Thresholds;
    use kaseifu::presentation::renderers::organize as organize_view;
    use kaseifu::repo_policy::RuleMatch;

    let destination = PathBuf::from("/tmp/kaseifu-schema/dest/file.txt");
    let outcomes = [
        OrganizeOutcome::WouldMove {
            destination: destination.clone(),
        },
        OrganizeOutcome::Moved {
            operation_id: "op-1".to_string(),
            destination: destination.clone(),
        },
        OrganizeOutcome::Refused,
        OrganizeOutcome::Unplanable(PlanError::Collision(destination.clone())),
        OrganizeOutcome::MoveFailed("disk full".to_string()),
    ];
    for outcome in outcomes {
        let report = OrganizeReport {
            decision: JevDecision {
                destination_id: Some("D1".to_string()),
                confidence: 0.9,
                margin: 0.85,
                action: DecisionAction::MoveTo("D1".to_string()),
            },
            policy: DecisionAction::AutoMove("D1".to_string()),
            candidate_path: Some(PathBuf::from("/tmp/kaseifu-schema/dest")),
            candidates: Vec::new(),
            target_indexed: Some(true),
            outcome,
            rule: None,
            keywords: KeywordDelivery::default(),
        };
        let document = organize_view::json_report(
            &report,
            Path::new("/tmp/kaseifu-schema/file.txt"),
            false,
            None,
        );
        assert_matches("organize", "organize outcome", &document);
    }

    let report = OrganizeReport {
        decision: JevDecision::default(),
        policy: DecisionAction::None,
        candidate_path: None,
        candidates: Vec::new(),
        target_indexed: None,
        outcome: OrganizeOutcome::WouldMove {
            destination: destination.clone(),
        },
        rule: Some(RuleMatch {
            rule: "notes".to_string(),
            match_glob: "*.md".to_string(),
            reason: None,
            destination: PathBuf::from("/tmp/kaseifu-schema/inbox"),
            workspace: PathBuf::from("/tmp/kaseifu-schema"),
        }),
        keywords: KeywordDelivery {
            provided: vec!["invoice".to_string()],
            sent: Vec::new(),
        },
    };
    let ruled = organize_view::json_report(
        &report,
        Path::new("/tmp/kaseifu-schema/note.md"),
        true,
        None,
    );
    assert_matches("organize", "organize rule report", &ruled);

    let explainable = OrganizeReport {
        rule: None,
        decision: JevDecision {
            destination_id: Some("D1".to_string()),
            confidence: 0.9,
            margin: 0.85,
            action: DecisionAction::MoveTo("D1".to_string()),
        },
        policy: DecisionAction::AutoMove("D1".to_string()),
        ..report
    };
    let explanation = organize_view::explanation_for(&explainable, Thresholds::default());
    let explained = organize_view::json_report(
        &explainable,
        Path::new("/tmp/kaseifu-schema/note.md"),
        false,
        Some(&explanation),
    );
    assert_matches("organize", "organize explanation", &explained);
}

#[test]
fn v147_watch_json_lines_match_the_schema() {
    use kaseifu::presentation::renderers::generic;

    let start: Value = serde_json::from_str(&generic::watch_start_json(
        &["/tmp/watched".to_string()],
        &["/tmp/scope".to_string()],
        true,
    ))
    .expect("watch start JSON");
    assert_matches("watch", "watch start line", &start);

    for (event, detail) in [
        ("ignored", Some("temporary")),
        ("detected", None),
        ("moved", Some("/tmp/x -> /tmp/y")),
        ("would-move", Some("/tmp/x -> /tmp/y")),
        ("refused", Some("policy: ...")),
        ("unplanable", Some("collision")),
        ("failed", Some("boom")),
    ] {
        let line: Value = serde_json::from_str(&generic::watch_event_json(event, "/tmp/x", detail))
            .expect("watch event JSON");
        assert_matches("watch", &format!("watch {event} line"), &line);
    }
}
