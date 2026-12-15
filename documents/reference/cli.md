[Back to the README](../../README.md) · [Reference index](README.md) — the command line reference: global options, output modes, exit codes, and one page per command.

# Command line reference

Every option below was read from the binary's own `--help` (kaseifu 0.17.0 in
this worktree); nothing here is an option that was planned but not shipped.
Commands are **implemented** unless a page says otherwise.

## Globals

These flags are accepted by every subcommand.

| Flag | Value | Default | Meaning |
|---|---|---|---|
| `--format <FORMAT>` | `auto`, `rich`, `json` | `auto` | Output mode. See below. |
| `--jev-endpoint <URL>` | URL | (none) | Jev endpoint for this run; highest priority, above environment, `.env` and the user TOML. |
| `--jev-model <ALIAS>` | string | (none) | Jev model alias for this run; same priority. |
| `-h`, `--help` | | | Help for the binary or the subcommand; exits 0. |
| `-V`, `--version` | | | Version; exits 0. |

`kaseifu` with no subcommand prints a short guide, does no work and exits 0.

## Output modes

| Mode | On a terminal | Piped |
|---|---|---|
| `auto` (default) | Rich panel, coloured | The command's plain form: text lines, except `inspect` and `classify`, which print JSON |
| `rich` | Rich panel | Rich panel (colours off when stdout is not a terminal) |
| `json` | JSON | JSON |

Two consequences matter for scripts:

- `--format json` is the only way to get JSON from `organize`, `move`,
  `cluster`, `upload`, `duplicates`, `undo`, `doctor`, `config`, `auth`,
  `setup`, `uninstall`, `completions --install`, `skill install`, `skill check`,
  `policy add` and `policy list`; piped `auto` gives their text form. `skill
  show` prints the embedded file itself and `schema <command>` prints the schema
  file itself, so `--format` does not apply to either of them.
- `inspect`, `classify` and the hidden `discover` print JSON whenever the rich
  view is off, so `kaseifu inspect FILE | jq .` needs no flag.

JSON goes to stdout and diagnostics to stderr, so a pipe into a JSON parser
never sees warning text. One invocation prints one JSON value, with three
exceptions: `watch --format json` prints one object per line for as long as it
runs, `organize --select --format json` prints the candidate list instead of
prompting, and `skill install --scan --format json` prints one document for the
whole walk.

## JSON documents and their envelopes

A command keeps its own envelope (issue #71 decision 4); the envelope was not
unified, because every `--format json` key is add-only. Each schema in
`schemas/cli-*.json` shows the envelope, and `kaseifu schema <command>` prints
it (`[cli/schema.md](cli/schema.md)`).

| Command | What one invocation prints | Schema |
|---|---|---|
| `inspect` | the FileContext document itself (no wrapper) | `cli-inspect-file-context-v1.json` |
| `classify` | the decision object itself | `cli-classify-decision-v1.json` |
| `organize` | the report object; `--select --format json` an array of candidates; `--to` a `{"organize_to": {...}}` object | `cli-organize-run-v1.json` |
| `move` | `{"move": {...}}` | `cli-move-run-v1.json` |
| `cluster` | `{"cluster": {...}}` | `cli-cluster-run-v1.json` |
| `upload` | `{"upload": {...}}` | `cli-upload-run-v1.json` |
| `duplicates` | `{"duplicates": {...}}` | `cli-duplicates-run-v1.json` |
| `undo` | `{"undo": {...}}` | `cli-undo-run-v1.json` |
| `watch` | one `{"watch": {...}}` object per line (JSON Lines) | `cli-watch-line-v1.json` |
| `label` (alias `rename`) | `{"rename": {...}}` | `cli-label-report-v1.json` |
| `setup` | the settings summary object itself | `cli-setup-report-v1.json` |
| `auth` | the status or result object itself | `cli-auth-report-v1.json` |
| `config` | the settings object or `{"updated": ...}` | `cli-config-report-v1.json` |
| `doctor` | the report object itself | `cli-doctor-report-v1.json` |
| `uninstall` | the plan/report object itself | `cli-uninstall-report-v1.json` |
| `completions --install` | the install result object itself | `cli-completions-install-v1.json` |
| `discover` (hidden) | an array of candidates | `cli-discover-candidates-v1.json` |
| `policy` | `{"policy": {...}}` | `cli-policy-report-v1.json` |
| `skill` | `{"skill": {...}}` | `cli-skill-report-v1.json` |
| no subcommand (`kaseifu --format json`) | the guidance object itself | `cli-usage-guidance-v1.json` (`schema usage`) |

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Success, and every verdict a read-only command reports: REVIEW, LEAVE, "nothing to undo", "not configured". |
| 1 | The command failed: an error before it could report, a batch that left files behind, a `--to` refusal, a stale `skill` copy. |
| 2 | Usage error from the argument parser: unknown subcommand or flag, missing required argument, conflicting flags. `duplicates` also exits 2 for an anchor that cannot be compared at all: a missing path, a folder, a symbolic link, or a zero-byte file without `--include-empty`. |
| 3 | `skill check` only: no file at the path at all (see [cli/skill.md](cli/skill.md)). |

A REVIEW verdict is not a failure: `organize` and `classify` exit 0 after
reporting one. The per-command pages name the exceptions, where a verdict is
reported in the output but the exit code stays 0.

## Commands

| Command | What it does | Page |
|---|---|---|
| `inspect` | Print the observation report for one file (read-only). | [cli/inspect.md](cli/inspect.md) |
| `classify` | Run the decision pipeline without moving anything. | [cli/classify.md](cli/classify.md) |
| `organize` | Decide where a file belongs, then dry-run or move it. | [cli/organize.md](cli/organize.md) |
| `move` | Move files or folders into a directory you name. No decision. | [cli/move.md](cli/move.md) |
| `cluster` | File one directory's flat files into the folders they belong in. | [cli/cluster.md](cli/cluster.md) |
| `upload` | Send files or folders to Amazon S3, leaving the local copy in place. | [cli/upload.md](cli/upload.md) |
| `duplicates` | Find a file's copies and, with `--execute`, move the extras to the Trash. | [cli/duplicates.md](cli/duplicates.md) |
| `undo` | Reverse journaled moves, newest first, or one batch. | [cli/undo.md](cli/undo.md) |
| `watch` | Organize files that appear in watched directories. | [cli/watch.md](cli/watch.md) |
| `label` | Propose and apply a content-based name (alias: `rename`). | [cli/label.md](cli/label.md) |
| `setup` | Interactive first-time configuration. | [cli/setup.md](cli/setup.md) |
| `auth` | Manage the stored API key (`set-key`, `status`, `remove-key`). | [cli/auth.md](cli/auth.md) |
| `config` | Show or change one setting (`show`, `set`). | [cli/config.md](cli/config.md) |
| `doctor` | One-page diagnosis of configuration and environment. | [cli/doctor.md](cli/doctor.md) |
| `uninstall` | Remove what kaseifu installed (dry run by default). | [cli/uninstall.md](cli/uninstall.md) |
| `completions` | Print or install a shell completion script. | [cli/completions.md](cli/completions.md) |
| `skill` | Print, place or check the embedded agent skill file. | [cli/skill.md](cli/skill.md) |
| `policy` | Append a rule to `.kaseifu.toml`, or list its rules. | [cli/policy.md](cli/policy.md) |
| `schema` | Print the JSON Schema for one command's `--format json` document. | [cli/schema.md](cli/schema.md) |
| `discover` | Hidden diagnostic: list candidate destinations for one file. | [cli/discover.md](cli/discover.md) |

The hidden `discover` and the alias `rename` are the only commands that do not
appear in `kaseifu --help`; both still parse and run.

## Removed commands

| Spelling | State | What happens now |
|---|---|---|
| `kaseifu scan <dir>` | **removed** (issue #49) | Unknown subcommand: usage on stderr, exit 2, nothing printed on stdout. |

`scan` printed a target banner and, with `--format json`, one document whose
status said the directory scan was not implemented. `watch` is the command that
monitors a directory; `kaseifu skill install --scan DIR` is a different,
implemented flag that stays. Scripts that called `kaseifu scan` must be changed.

## The other binary

`kaseifu-bench` is a separate research binary, not part of the user workflow.
It is built with `cargo build --release --bin kaseifu-bench`, documents itself
with `kaseifu-bench --help` and `<command> --help`, and is described in
[benchmark.md](benchmark.md) and [../benchmark-environment.md](../benchmark-environment.md).
Nothing in `kaseifu` calls it.
