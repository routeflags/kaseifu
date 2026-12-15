[Back to the README](../../../README.md) · [Reference index](../README.md) · [CLI index](../cli.md) — `kaseifu schema`: print the JSON Schema for one command's `--format json` document.

# kaseifu schema

Status: **implemented** (`src/main.rs::handle_schema`, `src/schema.rs`, `schemas/cli-*.json`).

```bash
kaseifu schema <command>
```

Prints the JSON Schema (draft 2020-12) of the document a command prints with
`--format json`. The schema files live in `schemas/` as
`cli-<command>-<what>-v1.json` and are embedded in the binary with
`include_str!` (the same way the agent skill is embedded), so `schema` reads no
file at run time and writes nothing.

## Arguments

| Argument | Required | Meaning |
|---|---|---|
| `<command>` | yes | The command whose JSON document schema to print. `rename` is accepted as the alias of `label`. |

## Options

`schema` takes no option of its own. `--format` does not apply: the schema JSON
is the whole output, the way `skill show` prints the embedded file whatever
`--format` says.

## Examples

```bash
kaseifu schema cluster                       # print cli-cluster-run-v1.json
kaseifu schema cluster | jq -r '.required'
kaseifu schema cluster > schema.json         # nothing is written by kaseifu itself
kaseifu schema nope                          # exit 2, lists the commands
```

## Documents and schemas

| Command | Document printed with `--format json` | Schema file |
|---|---|---|
| `inspect` | the file-context document, no wrapper | `cli-inspect-file-context-v1.json` |
| `classify` | the decision object, no wrapper | `cli-classify-decision-v1.json` |
| `organize` | the report object; `--select` an array of candidates; `--to` a `{"organize_to": {...}}` object | `cli-organize-run-v1.json` |
| `move` | `{"move": {...}}` | `cli-move-run-v1.json` |
| `cluster` | `{"cluster": {...}}` | `cli-cluster-run-v1.json` |
| `upload` | `{"upload": {...}}` | `cli-upload-run-v1.json` |
| `duplicates` | `{"duplicates": {...}}` | `cli-duplicates-run-v1.json` |
| `undo` | `{"undo": {...}}` | `cli-undo-run-v1.json` |
| `watch` | one `{"watch": {...}}` object per line (JSON Lines) | `cli-watch-line-v1.json` |
| `label` (alias `rename`) | `{"rename": {...}}` (report, batch or management document) | `cli-label-report-v1.json` |
| `setup` | the settings summary object, no wrapper | `cli-setup-report-v1.json` |
| `auth` | the status or result object, no wrapper | `cli-auth-report-v1.json` |
| `config` | the settings object or `{"updated": ...}`, no wrapper | `cli-config-report-v1.json` |
| `doctor` | the report object, no wrapper | `cli-doctor-report-v1.json` |
| `uninstall` | the plan/report object, no wrapper | `cli-uninstall-report-v1.json` |
| `completions --install` | the install result object, no wrapper | `cli-completions-install-v1.json` |
| `discover` (hidden) | an array of candidates, no wrapper | `cli-discover-candidates-v1.json` |
| `policy` | `{"policy": {...}}` (`add` or `list`) | `cli-policy-report-v1.json` |
| `skill` | `{"skill": {...}}` (`install`, `--scan` or `check`) | `cli-skill-report-v1.json` |
| no subcommand | the guidance object printed by `kaseifu --format json` | `cli-usage-guidance-v1.json` (`schema usage`) |

A command that prints more than one shape describes them with `oneOf` in one
schema: `organize` separates its report, its `--select` array and its
`{"organize_to": ...}` object; `policy` separates `add` and `list` on
`policy.action`; `skill` separates `install`, `--scan` and `check` on
`skill.action` (plus the row shape of `--scan`); `auth`, `config` and `setup`
separate their documents by their required keys; `label` separates the report,
the batch and the management documents on `rename.status`; `watch` separates the
start line from the event lines.

The envelope is not unified (issue #71 decision 4): `cluster`, `duplicates`,
`upload`, `move`, `undo`, `label`, `policy` and `skill` keep their wrapper,
`inspect`, `classify`, `config`, `auth`, `doctor`, `uninstall` and
`completions --install` are flat, and `watch` is one object per line. Every
existing key keeps its name, type and meaning; new keys are additive and show
up as optional properties.

## Exit codes

| Code | When |
|---|---|
| 0 | The schema was printed. |
| 2 | The command is missing or has no schema. Nothing is printed on stdout; stderr lists the commands that have one. |

## Constraints

- Read-only in the strict sense: `schema` writes nothing, skips the completion
  refresh, and reads no journal, key or network.
- `--format` does not apply.
- The schemas are the files in `schemas/`; the test suite keeps the embedded
  strings byte-identical to them and validates the documents the binary prints
  for the commands it can run offline.
