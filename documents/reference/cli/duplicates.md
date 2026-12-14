[Back to the README](../../../README.md) · [Reference index](../README.md) · [CLI index](../cli.md) — `kaseifu duplicates`: find a file's copies across local volumes and move the extras to the Trash.

# kaseifu duplicates

Status: **implemented** (`src/main.rs::handle_duplicates`, `src/duplicates/`,
`src/presentation/renderers/duplicates.rs`; issue #69).

```bash
kaseifu duplicates <FILE> [--walk] [--execute] [--root <DIR>] [--include-empty] [--yes]
```

One file is named and stays where it is. Everything else kaseifu reads is a
candidate, and only a file whose bytes match the anchor is a copy. The report is
the default; `--execute` is the only path that moves anything, and the only move
it makes is to the Trash.

Discovery has two sources, and they are separate. The **Spotlight index is the
default** and the only source a plain run reads, because it answers in seconds.
The **walk of the disk is `--walk`**, and it is what finds a copy the index has
not taken in yet.

## Arguments

| Argument | Required | Meaning |
|---|---|---|
| `<FILE>` | yes | The one file to compare against. It is never moved. |

## Options

| Option | Value | Default | Meaning |
|---|---|---|---|
| `--execute` | flag | off | Move the identical copies to the Trash. Conflicts with `--dry-run`. |
| `--dry-run` | flag | (the default) | Say so explicitly. |
| `--walk` | flag | off | Also walk the disk for a copy the Spotlight index has not seen. Slow: a home directory took 218 s in measurement, against 2.33 s for the index alone. |
| `--root <DIR>` | directory, repeatable | the home directory | Where the walk looks. Naming a root turns the walk on by itself. Repeat it for another volume or a folder outside the home. |
| `--include-empty` | flag | off | Allow a zero-byte anchor. |
| `--yes` | flag | off | Move without asking when there is no terminal. |
| `--format <FORMAT>` | `auto`, `rich`, `json` | `auto` | Output mode. JSON requires `--format json`. |

## Examples

```bash
kaseifu duplicates ~/Downloads/report.pdf                  # report, index only
kaseifu duplicates ~/Downloads/report.pdf --walk           # index and a walk of the home
kaseifu duplicates ~/Downloads/report.pdf --root /Volumes/Archive
kaseifu duplicates ~/Downloads/report.pdf --walk --root /Volumes/Archive
kaseifu duplicates ~/Downloads/report.pdf --execute        # asks first, then moves to the Trash
kaseifu duplicates ~/Downloads/report.pdf --execute --yes  # no question (for a script)
kaseifu undo                                               # brings a trashed copy back
```

`--root DIR` alone walks only DIR. `--walk` alone walks the home directory.
`--walk --root DIR` is the walk over DIR.

## Where the copies come from

Two sources, and they are separate: the index is the default, the walk is an
option.

| Source | When it runs | What it does | What it costs |
|---|---|---|---|
| Spotlight index | always (the default and the only source of a plain run) | One `mdfind 'kMDItemFSSize == <size>'` with **no** `-onlyin`, so every indexed local volume answers. | **2.33 s** measured. It only knows what the index has seen. |
| Walk | only with `--walk` or `--root` | `walkdir` over the home directory, or over each `--root`. Skips protected trees without entering them. | **218 s** measured for a home directory holding 11,113 symbolic links (see the plan for issue #69). A second run on the same tree is bounded by the filesystem cache. |

Measured on this Mac (2026-12-13): a file written in the home was still not
returned by a size query **after 60 seconds**. The default therefore answers
from the index alone, and it can **miss a copy that the index has not taken in
with yet**; the output says so, and `--walk` is the flag that searches the disk
anyway. When the walk is off and no candidate came back at all, the report adds
one line saying the index knows no other file of this size and naming `--walk`.
The two answers are merged by path, so a copy both sources found is reported
once.

## What each candidate is

| State | Meaning | Movable |
|---|---|---|
| `identical` | The size and the SHA-256 match the anchor. | Yes, with `--execute`. |
| `protected` | A file of the anchor's size in a tree kaseifu never takes a file out of: the macOS Library trees, system trees, caches and temporary areas, the Trash and index areas, another user's home folder. It is neither read nor moved, so the report names the tree, not a confirmed copy. | No. |
| `linked` | The same file as the anchor under another name (same `dev` + `ino`). A hard link stores no second copy, so there is nothing to reclaim. | No. |
| `unreadable` | The size matched and the bytes could not be read. | No, and it makes the run exit 1. |
| `skipped` | A symbolic link. A link is never followed. | No. |

A file whose size matches but whose bytes differ is **not** a copy and is not
listed: the size only narrows the candidates. A candidate whose size differs at
`stat` time is dropped before it is read, because the index can be stale.

## What `--execute` does

1. Before each file, a `trash` row is written to the journal.
2. The file's size, modification time and SHA-256 are taken again. If any of them
   changed since the file was hashed, that one file is skipped with the reason
   and the run continues (a file rewritten between hashing and moving is never
   moved).
3. `NSFileManager.trashItemAtURL` moves the file. The Trash picks the volume's own
   Trash folder and de-collides a name that is already there, so the resulting
   path is only known afterwards; it is stored in the row that was already there.
4. `kaseifu undo` moves the file from that path back to where it was. It refuses
   when something occupies the original path again.

On a terminal `--execute` asks one question first. Without a terminal it moves
nothing unless `--yes` is passed, the same shape as `uninstall --purge`.

A build without the Swift bridge (no Swift toolchain, or an SDK without the
Foundation Models framework) has no Trash at all. `--execute` refuses before it
reads a file, with that reason; the report still runs. There is deliberately no
hand-written Trash as a fallback.

## Output

Text, in this order (this sample is a run with `--walk --root /tmp/dupdoc`, so
both sources answered):

```text
anchor: /private/tmp/dupdoc/anchor.pdf
size: 20 bytes
sha256: 79b88b9d1a6b6bca9051da8918ebc21ee82ac6fb998e974a4427a79e16cf01d3
sources: index, walk
roots: /tmp/dupdoc
index_hits: 88
walk_hits: 3
candidates: 90
linked: /tmp/dupdoc/hardlink.pdf (20 bytes): the same file as the anchor (same device and inode)
identical: /tmp/dupdoc/sub/copy.pdf (20 bytes)
reclaimable_bytes: 20
result: 1 identical copy, 20 bytes reclaimable, 1 linked
mode: report (nothing is moved; pass --execute to move the identical copies to the Trash)
```

With `--walk` the walk's `roots:` line follows the `sources:` line. On a plain
run the `sources:` line says the walk is off and names the flag, and no `roots:`
line appears:

```text
sources: index only (the walk is off: pass --walk to also search the disk)
```

A plain run that found no candidate at all adds one line, because "nothing was
found" is not the same as "the disk is clean":

```text
note: the Spotlight index knows no other file of this size; pass --walk to also search the disk
```

A bounded run states what it did not enter (`skipped trees:`, `skipped
symlinks:`, `unreadable folders in the walk:`, `index error:`, `index
truncated:`) only when the count is not zero. After `--execute` each moved copy
adds ` -> moved to Trash: <path>`, a refused one adds ` -> not moved: <reason>`,
and a `trash:` line counts what moved.

JSON (`--format json`) is one `duplicates` document. Keys are add-only:

| Key | Content |
|---|---|
| `anchor.path`, `anchor.size`, `anchor.sha256` | The file that was compared against. |
| `sources.index`, `sources.walk` | Which sources ran. `sources.walk` is `false` unless the walk ran (`--walk`, or a named `--root`). |
| `sources.index_hits`, `sources.walk_hits`, `sources.candidates` | Paths each source answered, and the distinct paths after merging. |
| `sources.roots`, `sources.skipped_roots`, `sources.walk_symlinks`, `sources.walk_errors` | What the walk covered and what it passed over. |
| `sources.index_error`, `sources.index_truncated` | Why the index could not be asked, and whether the answer was cut at the cap. |
| `copies[]` | One entry per copy: `path`, `state`, `size`, `reason`, `action`, `trash_path`, `error`. |
| `identical`, `protected`, `linked`, `unreadable`, `skipped` | Counts per state. |
| `size_only_matches` | Candidates whose size matched and whose bytes did not (not copies). |
| `note` | The walk-off sentence as text, or `null` when there is nothing to say (the walk ran, a candidate came back, or the index could not be asked). |
| `reclaimable_bytes` | The bytes the identical copies hold together. |
| `executed`, `trashed`, `failed`, `failures` | What the run did, and how many problems it met. |

## Exit codes

| Code | When |
|---|---|
| 0 | The report ran (copies found or not), or every move succeeded. A `protected`, `linked` or `skipped` copy is not a failure. |
| 1 | Something failed: an unreadable candidate, a refused Trash move, a file that changed after it was hashed, an index that could not be asked, or `--execute` without `--yes` and without a terminal. |
| 2 | Usage error: an unknown flag, a missing `<FILE>`, a path that does not exist, a folder, a symbolic link, or a zero-byte anchor without `--include-empty`. |

## What it never does

- It never moves or deletes the anchor.
- It never deletes: the only removal is the Trash, and `undo` reverses it.
- It never moves a `protected`, `linked`, `skipped` or `unreadable` path.
- It never follows a symbolic link, in the walk or at a candidate.
- It never overwrites: `undo` refuses when the original path is taken again.
- It never touches a file another command would not touch, and no other
  command's behaviour changes.

Out of scope, on purpose: look-alike files (perceptual hashes, re-encoded
photos), an unattended path that deletes without a person, network volumes,
rebuilding the index, several anchors in one run, and restoring from anything
other than the Trash.
