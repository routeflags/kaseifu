# Kaseifu — Semantic File Organizer

![Kaseifu hero](assets/hero.png)

## Introduction

`kaseifu` is a macOS-first semantic file organizer written in Rust. It answers
one question:

> Where does this file belong?

It reads what the Mac already knows — the filesystem, extended attributes and
the Spotlight index — discovers destination folders that already exist, asks a
semantic classifier (Jev) which one fits, and moves the file only when asked.
Every move is journaled and can be undone; [Safety](#safety) says what leaves
the machine.

## Key features

| Feature | What it does |
|---|---|
| Context from the Mac | Filesystem metadata, directory topology, Spotlight attributes, extended attributes and extracted text |
| Candidate discovery | Spotlight queries scoped to your home directory or the roots you name; candidates are folders that already exist |
| Semantic choice | Jev picks one of the discovered folders and reports a confidence; below the threshold kaseifu asks instead of moving |
| Dry run, journaled | `classify` never moves and `organize` moves only with `--execute`; every move is recorded in SQLite and reversible with `undo` |
| Repository policy | An opt-in `.kaseifu.toml` can file files by path or content without a model call |
| Bulk and automatic | `cluster` files a flat folder in one pass; `watch` organizes changes as they arrive |

## Quick Start

Install, then run one command:

```bash
cargo install kaseifu
kaseifu classify ~/Desktop/example.pdf
```

Or with Homebrew (builds from source):

```bash
brew tap routeflags/tap
brew trust --formula routeflags/tap/kaseifu
brew install kaseifu
```

Homebrew treats a non-official tap as untrusted, so the `brew trust` line is
what lets it load the formula; `brew install routeflags/tap/kaseifu` in one step
works too. Both methods install two binaries: `kaseifu` and `kaseifu-bench`.

`classify` decides where the file belongs and moves nothing. When no API key is
configured yet and stdin is a terminal, kaseifu asks for it with hidden input
and stores it where `KASEIFU_KEY_SOURCE` keeps keys (the macOS Keychain by
default, `.env` in `env` mode). Without a terminal a missing key fails
immediately and names the commands that need no key (`kaseifu inspect`,
`kaseifu doctor`).

```bash
kaseifu                                            # a bare run prints a short guide and does nothing else
kaseifu doctor                                     # check configuration, API key, Spotlight, journal, completions
kaseifu setup                                      # the setup wizard does the same configuration up front
kaseifu organize ~/Desktop/example.pdf --execute   # move a file (without --execute it is a dry run)
```

Building from source instead of installing from crates.io:

```bash
git clone https://github.com/smapira/kaseifu.git
cd kaseifu
cargo install --path .
```

A source build needs Xcode 26 or later, because `build.rs` compiles the Swift
bridge and its macro plugin ships inside Xcode; see
[Installation](documents/guides/installation.md) for the full prerequisite list.

Prerequisites, upgrades and uninstall are in [Installation](documents/guides/installation.md).

## How it works

kaseifu observes a file, discovers candidate destinations from the directory
structure and Spotlight index, asks Jev which one fits, and — when the answer is
confident enough — moves the file.

```text
File
 ↓
Context Builder          (metadata, xattr, Spotlight)
 ↓
Normalize                (filter noise, unify representations)
 ↓
Candidate Discovery      (directory topology, Spotlight search, similar files)
 ↓
Jev                      (semantic classification over validated candidates)
 ↓
Policy Engine            (auto-move vs. review vs. refuse)
 ↓
Transactional Move       (atomic rename + SQLite journal)
 ↓
Undo                     (restore from journal)
```

Spotlight indexing is asynchronous, so a file that was just created, copied or
moved may not appear in `mdfind` yet: about 4 s measured on an idle machine.
Discovery builds its query from the file's own body when the body yields words
(`.txt` and `.md`, UTF-8, up to 1 MiB) and from the file name and metadata
otherwise. When candidate names carry little signal, a bounded rerank compares
up to 100 plain-text candidate bodies to order them. The rule, the scoring and
the scope are in [Discovery](documents/reference/discovery.md); the modules and
data flow are in [Architecture](documents/reference/architecture.md).

Today's supported target is image files: `.jpg`, `.jpeg`, `.png`, `.heic`, `.heif`, `.hif`, `.tif`, `.tiff` and `.webp`. Each of them is observed like any other file, and images additionally get capture time, camera and (when allowed) location handling. Everything else is classified by name and Spotlight metadata only. The one exception is the candidate search: a plain-text or Markdown target also searches the words of its own body, and when candidate names carry little signal it reads up to 100 plain-text candidate bodies to rerank them; both are candidate-search steps and change no classification input.

Video files (MP4, MOV, and other video containers) are not classified yet:
their capture time and GPS are neither read nor sent to Jev. The `label` command
does rename videos.

## Commands

| Command | What it does |
|---|---|
| `inspect` | Show what kaseifu observes in a file (read-only) |
| `classify` | Decide where a file belongs; moves nothing |
| `organize`, `move` | Decide and, with `--execute`, move one file or folder; or move files into a directory with no decision and no classifier |
| `cluster` | File a directory's flat files into the folders they belong in |
| `upload` | Send files or folders to Amazon S3 (dry run by default; the local copy stays) |
| `duplicates` | Find a file's copies across local volumes and, with `--execute`, move the extras to the Trash |
| `label` | Propose a content-based name (dry run by default) |
| `watch` | Watch directories and organize changed files automatically |
| `undo` | Restore files moved by earlier runs, newest first |
| `setup`, `auth`, `config`, `doctor` | First-time setup, API key, user settings, environment diagnosis |
| `completions`, `skill`, `uninstall` | Shell completions, the agent skill file, and removal of what kaseifu installed (dry run by default) |
| `schema` | Print the JSON Schema for one command's `--format json` document |

Options, defaults, exit codes and JSON output for every command are in the
[CLI reference](documents/reference/cli.md).

## Documentation

Start here, then follow the task you have:

AI agents: read the [Kaseifu agent skill](.github/skills/kaseifu/SKILL.md) before advising on or invoking file operations. It describes the operating rules; follow [AGENTS.md](AGENTS.md) for repository work. Outside this repository, `kaseifu skill show` prints the same file from the binary.

| If you want to | Read |
|---|---|
| Install, upgrade or remove kaseifu | [Installation](documents/guides/installation.md) |
| Classify, organize, group, label, watch, upload, find duplicates or undo | [Usage](documents/guides/usage.md) |
| Set the API key, configure roots or write a repository policy | [Configuration](documents/guides/configuration.md) |
| Fix a missing candidate, an auth error or a build error | [Troubleshooting](documents/guides/troubleshooting.md) |
| Look up an option, default or JSON field | [CLI reference](documents/reference/cli.md) |
| Understand discovery, the modules and the data flow | [Discovery](documents/reference/discovery.md) and [Architecture](documents/reference/architecture.md) |
| Know what is sent, moved or written | [Safety](documents/reference/safety.md) |
| Reproduce or read the TREC evaluation | [Benchmark](documents/reference/benchmark.md) |
| Measure a body-query rule change without the TREC guest | [Benchmark](documents/reference/benchmark.md#the-labelled-corpus-that-is-not-trec), `tests/fixtures/quality-corpus`, `scripts/quality_baseline.sh` |
| Build, test or contribute | [Development](documents/reference/development.md) and [AGENTS.md](AGENTS.md) |
| Read the design record and the decisions | [Design](documents/design/README.md) and [plans](documents/plans/) |

## Safety

- **Dry run by default.** Nothing moves unless you pass `--execute`.
- **kaseifu never deletes a file.** `duplicates --execute` moves a confirmed copy to the Trash, and `undo` can bring it back; no command has an unlink, and the anchor you name with `duplicates` is never moved.
- **Validated candidates only.** Jev chooses from directories the local app discovered — it cannot invent destinations.
- **Journaled moves.** Every executed move is recorded in a SQLite database, and `undo` reverses it.
- **Collision detection.** If a file already exists at the destination, the move is refused and flagged for review.
- **Bounded upload.** Jev receives the target's own text and the candidate names, never candidate bodies, never full paths.
- **File bytes leave the machine only on `kaseifu upload --execute`.** The dry run sends nothing and reads no credential; the local file is never moved or deleted, and `undo` does not delete an uploaded object.
- **Model attribution.** File meaning and attributes come from Apple's on-device model and the Jev classifier; kaseifu validates only the shape of their answers.

The full rule set, including what `--execute` may touch and what is written to
disk, is in [Safety](documents/reference/safety.md).

## Benchmark

`kaseifu-bench` is a separate research binary. It measures related-document
ranking on a TREC Robust04-derived document-to-document ground truth: for a
query document, did a system put a document that shares a judged-relevant topic
first? The judgements are NIST's public set, so kaseifu cannot tune the ground
truth, and a scoring change cannot move it.

The comparison below is condition A (one flat directory, `DOCNO` file names) of
the frozen 100-input pilot: seed 42, candidate depth `K = 100`.

**The environments differ.** The BM25, TF-IDF, Spotlight and Random bars come
from the earlier macOS guest VM pilot; the Kaseifu Discovery bar is the
2026-12-20 host diagnostic on a complete condition-A index, measured with the
content-aware rerank in place. The guest pilot's condition-A Spotlight index was
incomplete, which affects Spotlight and Kaseifu Discovery but not BM25, TF-IDF
or Random. They are shown together for orientation, not as a single controlled
comparison.

![Hit@1 chart for the TREC Robust04-derived D2D pilot: BM25 44%, TF-IDF 40%, Spotlight 16%, Kaseifu Discovery 41%, and Random 0%. The BM25, TF-IDF, Spotlight and Random bars come from the earlier macOS guest VM pilot; the Kaseifu Discovery bar is the 2026-12-20 host diagnostic on a complete condition-A index. The guest pilot's condition-A Spotlight index was incomplete, which affects Spotlight and Kaseifu Discovery but not BM25, TF-IDF or Random; the environments differ and this is not one controlled comparison.](assets/trec-pilot-hit1-overview.svg)

| Method | Hit@1 | Information source |
|---|---:|---|
| BM25 | 0.44 | Input and corpus body text |
| TF-IDF | 0.40 | Input and corpus body text (cosine similarity) |
| Spotlight | 0.16 | Body terms against the Spotlight index |
| Kaseifu Discovery | 0.41 | Target body terms (product rule) plus a bounded BM25 rerank over plain-text candidate bodies when candidate names are weak, over Spotlight candidates |
| Random | 0.00 | One seeded draw; no text |

- **Read the information source column, not just the order.** BM25 and TF-IDF
  read every corpus body, Spotlight queries its own full-text index, and Discovery
  uses terms from the target body plus, when candidate names are weak, up to 100
  plain-text candidate bodies. These are end-to-end pipeline results, not
  retrieval quality under equal information. The environments also differ: the
  Kaseifu Discovery bar is a host diagnostic and the other bars are the earlier
  guest pilot, whose condition-A Spotlight index was incomplete. That index
  affects Spotlight and Kaseifu Discovery only; BM25, TF-IDF and Random do not
  use Spotlight.
- **The product default** (body terms with a file-name fallback, no flag) found
  a known positive first on 41 of 100 condition-A inputs in the 2026-12-20 host
  diagnostic, with candidates for 96 and none for 4. The earlier guest pilot
  measured 14 of 100 with candidates for 25; B, C and D were not rerun with the
  content rerank, so no numbers for them are claimed here. The before/after
  diagnostic (Hit@1 0.25 to 0.41, Recall@100 unchanged at 0.66, mean latency
  2.04 s to 4.66 s) is in the
  [rerank plan](documents/plans/dev/20261220-kaseifu-benchmark-content-rerank.md).
- **This measures Discovery, not destination accuracy.** It is a 100-input
  pilot, not full-population performance, and unjudged documents are not
  counted as negative.
- **Non-ASCII coverage is not evaluated here.** TREC Robust04 is English-only. The
  tokenizer retains Unicode alphanumeric runs but does not segment scripts
  without spaces; this benchmark provides no evidence of query quality for text
  whose word boundaries are not marked by spaces. See
  [Discovery](documents/reference/discovery.md). The labelled corpus below does
  cover Japanese, Han-only, Thai, Russian and Arabic, but 24 documents detect a
  regression rather than estimate coverage.
- **Condition A's Spotlight index is incomplete in the guest pilot** (6,426
  orphaned path entries), so those guest Spotlight and Kaseifu Discovery
  candidate sets are a lower bound; B, C and D are complete. The 2026-12-20
  host diagnostic used a complete condition-A index.

The other three conditions, the Candidate Hit@K and latency charts, the
same-candidate comparison that freezes the Spotlight top-20, and the full
experimental record (including Jev and the name-and-metadata ablation) are in
[Benchmark](documents/reference/benchmark.md) and the [aggregate report](documents/plans/dev/20261128-trec-pilot-condition-a-results.md).
The guest setup and run steps are in
[benchmark-environment.md](documents/benchmark-environment.md).

### A labelled corpus you can run

TREC needs the guest and a qrels that cannot be redistributed, so that answer is
never available on a laptop. `tests/fixtures/quality-corpus` holds a small public
one instead: 24 synthetic documents in eight topics, a dev and a test split that
share no topic, and a three-rule policy matrix. `bash scripts/quality_baseline.sh
--split dev` (or `test`) measures it on an isolated indexed volume, prints the
numbers with their denominators, and keeps a number only when two consecutive
evaluations agree.

That is the gate a body-query rule change has to pass. On 2026-12-12 it read: dev
10 of 10 inputs, test 4 of 6, policy 10 of 10, format topics (PDF, DOCX, HTML,
Shift_JIS) 4 of 4. The record is
[the quality measurement plan](documents/plans/dev/20261212e-issue66-quality-measurement.md).

## Development

The project is a Rust workspace with a Swift bridge, built and tested on macOS.
All six phases are implemented; the stage table, the module map and the build
commands are in [Development](documents/reference/development.md). Every quality
check runs from one script, locally and in CI:

```bash
bash scripts/quality_check.sh
```

It runs `cargo fmt --check`, `cargo clippy --all-targets --all-features -D
warnings`, `cargo test --all-targets --all-features`, the complexity report and a
coverage summary. The gate fails on a new or worsened function at cyclomatic
complexity 16 or above and reports everything else; the pinned tool versions and
the contribution flow are in [Development](documents/reference/development.md)
and [AGENTS.md](AGENTS.md). The policy glob model in `proofs/` has a separate
Lean 4 check (`./proofs/check.sh`, needs elan) against shared vectors; it is
not part of `scripts/quality_check.sh` or the release build.

## License

MIT

---

*Hero artwork: [aahub.org](https://aahub.org)*
