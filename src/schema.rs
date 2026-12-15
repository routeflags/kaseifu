//! JSON Schema documents for the CLI's `--format json` output (issue #71).
//!
//! Every document a command prints with `--format json` has a schema in
//! `schemas/cli-<command>-<what>-v1.json`. The files are embedded here with
//! `include_str!` (the same way the agent skill is embedded), so
//! `kaseifu schema <command>` prints a schema from the binary and never reads
//! a file at run time. The files in `schemas/` stay the canonical source: a
//! test keeps the embedded strings and the files byte-identical.

/// One embedded schema document and the command name that serves it.
pub struct SchemaDocument {
    /// The name `kaseifu schema <command>` accepts (`usage` is the
    /// no-subcommand guidance, which has no command name of its own).
    pub command: &'static str,
    /// The file under `schemas/` this document comes from.
    pub file: &'static str,
    /// The schema JSON, byte for byte what the file holds.
    pub json: &'static str,
}

/// Every schema the binary carries, in command order.
pub const SCHEMAS: &[SchemaDocument] = &[
    SchemaDocument {
        command: "auth",
        file: "cli-auth-report-v1.json",
        json: include_str!("../schemas/cli-auth-report-v1.json"),
    },
    SchemaDocument {
        command: "classify",
        file: "cli-classify-decision-v1.json",
        json: include_str!("../schemas/cli-classify-decision-v1.json"),
    },
    SchemaDocument {
        command: "cluster",
        file: "cli-cluster-run-v1.json",
        json: include_str!("../schemas/cli-cluster-run-v1.json"),
    },
    SchemaDocument {
        command: "completions",
        file: "cli-completions-install-v1.json",
        json: include_str!("../schemas/cli-completions-install-v1.json"),
    },
    SchemaDocument {
        command: "config",
        file: "cli-config-report-v1.json",
        json: include_str!("../schemas/cli-config-report-v1.json"),
    },
    SchemaDocument {
        command: "discover",
        file: "cli-discover-candidates-v1.json",
        json: include_str!("../schemas/cli-discover-candidates-v1.json"),
    },
    SchemaDocument {
        command: "doctor",
        file: "cli-doctor-report-v1.json",
        json: include_str!("../schemas/cli-doctor-report-v1.json"),
    },
    SchemaDocument {
        command: "duplicates",
        file: "cli-duplicates-run-v1.json",
        json: include_str!("../schemas/cli-duplicates-run-v1.json"),
    },
    SchemaDocument {
        command: "inspect",
        file: "cli-inspect-file-context-v1.json",
        json: include_str!("../schemas/cli-inspect-file-context-v1.json"),
    },
    SchemaDocument {
        command: "label",
        file: "cli-label-report-v1.json",
        json: include_str!("../schemas/cli-label-report-v1.json"),
    },
    SchemaDocument {
        command: "move",
        file: "cli-move-run-v1.json",
        json: include_str!("../schemas/cli-move-run-v1.json"),
    },
    SchemaDocument {
        command: "organize",
        file: "cli-organize-run-v1.json",
        json: include_str!("../schemas/cli-organize-run-v1.json"),
    },
    SchemaDocument {
        command: "policy",
        file: "cli-policy-report-v1.json",
        json: include_str!("../schemas/cli-policy-report-v1.json"),
    },
    SchemaDocument {
        command: "setup",
        file: "cli-setup-report-v1.json",
        json: include_str!("../schemas/cli-setup-report-v1.json"),
    },
    SchemaDocument {
        command: "skill",
        file: "cli-skill-report-v1.json",
        json: include_str!("../schemas/cli-skill-report-v1.json"),
    },
    SchemaDocument {
        command: "undo",
        file: "cli-undo-run-v1.json",
        json: include_str!("../schemas/cli-undo-run-v1.json"),
    },
    SchemaDocument {
        command: "uninstall",
        file: "cli-uninstall-report-v1.json",
        json: include_str!("../schemas/cli-uninstall-report-v1.json"),
    },
    SchemaDocument {
        command: "upload",
        file: "cli-upload-run-v1.json",
        json: include_str!("../schemas/cli-upload-run-v1.json"),
    },
    SchemaDocument {
        command: "usage",
        file: "cli-usage-guidance-v1.json",
        json: include_str!("../schemas/cli-usage-guidance-v1.json"),
    },
    SchemaDocument {
        command: "watch",
        file: "cli-watch-line-v1.json",
        json: include_str!("../schemas/cli-watch-line-v1.json"),
    },
];

/// The schema for one command name.
///
/// `rename` is the hidden alias of `label`, so it answers with the same
/// schema without a second entry in the listing.
pub fn document_for(command: &str) -> Option<&'static SchemaDocument> {
    let canonical = if command == "rename" {
        "label"
    } else {
        command
    };
    SCHEMAS
        .iter()
        .find(|document| document.command == canonical)
}

/// The command names that have a schema, in the order listed by
/// `kaseifu schema` when it refuses a request.
pub fn commands() -> Vec<&'static str> {
    SCHEMAS.iter().map(|document| document.command).collect()
}
