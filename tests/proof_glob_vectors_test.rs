//! Shared vectors for the Lean model in `proofs/Glob.lean`.
//!
//! Both this test and `lean --run proofs/Glob.lean` read
//! `proofs/glob-vectors.csv`. Each row is
//! `kind,pattern,path,matched,captures` (no header):
//!
//! - `match`: `pattern` compiles; `matched` is `1` or `0`; `captures` is
//!   `name=value` pairs joined by `|` in declaration order.
//! - `reject`: `Glob::compile` refuses `pattern`; the remaining fields are
//!   empty.
//!
//! Regenerate the file with:
//!
//! `cargo test --test proof_glob_vectors_test regenerate_glob_vectors -- --ignored`

use std::fs;
use std::path::PathBuf;

use kaseifu::repo_policy::{Captures, Glob};

const VECTORS_PATH: &str = "proofs/glob-vectors.csv";

/// Patterns that must compile. They cover every token in the documented
/// grammar and the capture-name validation boundaries.
const VALID_PATTERNS: &[&str] = &[
    "brief.md",
    "content/brief.md",
    "content/*",
    "content/**",
    "content/?rief.md",
    "content/*/*.md",
    "content/*/**",
    "content/**/brief.md",
    "content/**/**",
    "**/brief.md",
    "**/",
    "**",
    "*",
    "*/*",
    "a?c",
    "a*b*c",
    "x{a}y",
    "content/{project}/*.md",
    "content/{project}/**",
    "content/{a}/{b}.md",
    "{a}/{b}",
    "{a}-{b}",
    "**/{a}/**",
    "{_x}/{a-b}/{x_1}",
    "{abcdefghijklmnopqrstuvwxyzABCDEF}",
];

/// Patterns that must be refused, and the reason they are refused.
const INVALID_PATTERNS: &[&str] = &[
    "",
    "/",
    "/abs",
    "content/{project",
    "content/{a}/{a}",
    "{a}/{a}",
    "content/{1bad}",
    "content/}",
    "content/{}",
    "content/{a b}",
    "content/{a.b}",
    "content/{a/b}",
    "content/{a}{b",
    "content/}{a}",
    "{abcdefghijklmnopqrstuvwxyzABCDEFG}",
];

/// Paths are ASCII and contain no comma, quote or newline, so the vector
/// file stays a plain `kind,pattern,path,matched,captures` line list.
const PATHS: &[&str] = &[
    "brief.md",
    "a/brief.md",
    "a/b/brief.md",
    "content",
    "content/",
    "content/brief.md",
    "content/brief.md.bak",
    "content/project/brief.md",
    "content/project/sub/brief.md",
    "content/hearing/brief.md",
    "content/hearing/notes/brief.md",
    "content/a.md",
    "content/a/b.md",
    "content/a/b/c.md",
    "content//brief.md",
    "content/v2/brief-1.md",
    "docs/brief.md",
    "a/c",
    "abc",
    "ac",
    "x/y",
    "x/y/z",
    "x/y/x/y",
    "xhearingy",
    "xy",
    "xay",
    "foo-bar",
    "foo-bar/baz",
    "foo-bar/baz.md",
    "one-two-three",
    "brief.md/extra",
    "content/.md",
    "a//b",
    "v2/brief-1.md",
    "content/a*b.md",
];

fn rendered_captures(glob: &Glob, captures: &Captures) -> String {
    glob.capture_names()
        .iter()
        .map(|name| {
            let value = captures.get(name).unwrap_or("");
            format!("{name}={value}")
        })
        .collect::<Vec<_>>()
        .join("|")
}

fn generated_rows() -> Vec<String> {
    let mut rows = Vec::new();
    for pattern in VALID_PATTERNS {
        let glob = Glob::compile(pattern)
            .unwrap_or_else(|error| panic!("valid pattern {pattern:?}: {error}"));
        for path in PATHS {
            let result = glob.matches(path);
            let matched = if result.is_some() { "1" } else { "0" };
            let captures = match &result {
                Some(captures) => rendered_captures(&glob, captures),
                None => String::new(),
            };
            rows.push(format!("match,{pattern},{path},{matched},{captures}"));
        }
    }
    for pattern in INVALID_PATTERNS {
        assert!(
            Glob::compile(pattern).is_err(),
            "expected invalid pattern {pattern:?} to be refused"
        );
        rows.push(format!("reject,{pattern},,,"));
    }
    rows
}

fn vectors_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(VECTORS_PATH)
}

#[test]
fn glob_vectors_match_the_rust_implementation() {
    let content = fs::read_to_string(vectors_path()).expect("read proofs/glob-vectors.csv");
    let mut checked = 0;
    for line in content.lines().filter(|line| !line.is_empty()) {
        let fields: Vec<&str> = line.split(',').collect();
        assert_eq!(fields.len(), 5, "unparsable vector line: {line:?}");
        let [kind, pattern, path, matched, captures] = fields[..] else {
            unreachable!()
        };
        match kind {
            "match" => {
                let glob = Glob::compile(pattern)
                    .unwrap_or_else(|error| panic!("vector pattern {pattern:?}: {error}"));
                let result = glob.matches(path);
                let got_matched = if result.is_some() { "1" } else { "0" };
                assert_eq!(
                    matched, got_matched,
                    "match field differs for pattern {pattern:?} path {path:?}"
                );
                let got_captures = match &result {
                    Some(captures) => rendered_captures(&glob, captures),
                    None => String::new(),
                };
                assert_eq!(
                    captures, got_captures,
                    "captures differ for pattern {pattern:?} path {path:?}"
                );
            }
            "reject" => {
                assert!(
                    Glob::compile(pattern).is_err(),
                    "expected vector pattern {pattern:?} to be refused"
                );
                assert!(
                    path.is_empty() && matched.is_empty() && captures.is_empty(),
                    "reject row has unexpected trailing fields: {line:?}"
                );
            }
            other => panic!("unknown vector kind {other:?} in {line:?}"),
        }
        checked += 1;
    }
    assert!(checked > 0, "no vectors found in {VECTORS_PATH}");
}

#[test]
#[ignore = "regenerates proofs/glob-vectors.csv"]
fn regenerate_glob_vectors() {
    let rows = generated_rows();
    let mut content = rows.join("\n");
    content.push('\n');
    fs::write(vectors_path(), content).expect("write proofs/glob-vectors.csv");
}
