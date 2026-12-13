# issue #69 — `duplicates`: find a file's copies, move the extras to the Trash

- **Issue:** [smapira/kaseifu#69](https://github.com/smapira/kaseifu/issues/69)
- **Date:** 2026-12-13
- **Owner decisions:** six, all made by the owner on 2026-12-13 and recorded in
  the issue. This plan repeats them and does not reopen any of them.
- **Status:** implemented in this worktree (not pushed, no pull request).

## 1. The six decisions, and what each one means in the code

| # | Owner decision | Where it lives |
|---|---|---|
| 1 | **Discovery is the Spotlight index *and* a walk, both by default.** `mdfind 'kMDItemFSSize == <size>'` with no `-onlyin` finds the indexed copies; `walkdir` covers what the index misses, with the home as the default root and `--root <DIR>` repeatable. `--index-only` turns the walk off and says so in the output. | `src/platform/macos/spotlight.rs::size_query` / `search_all_local`, `src/duplicates/scan.rs::walk_roots`, `src/duplicates/mod.rs::collect` |
| 2 | **Deletion means moving to the Trash**, through `NSFileManager.trashItemAtURL` in the existing Swift bridge. No unlink, no permanent delete anywhere. | `swift/kaseifu_fm_bridge.swift::kaseifu_trash_item`, `src/semantic/ffi.rs::trash_item`, `src/duplicates/trash.rs` |
| 3 | **The file named on the command line (the anchor) is always kept**: never moved, never deleted. | `src/duplicates/mod.rs::read_anchor`, `collect` (the anchor is removed from the candidate set) |
| 4 | **`--execute` is the only path that touches a file.** On a terminal it asks first; without a terminal it does nothing unless `--yes` is passed (the same shape as `uninstall --purge`). | `src/main.rs::handle_duplicates` / `duplicates_hold` |
| 5 | **Journal a `trash` row before the move, and let `undo` bring the file back** from the Trash to its original path. | `src/storage/history.rs::record_trash_pending` / `set_trash_destination` / `last_undoable_entry`, `src/operations/undo.rs` |
| 6 | **A zero-byte anchor is out of scope by default**; `--include-empty` includes it. | `src/duplicates/mod.rs::read_anchor` |

Contract as built:

```text
kaseifu duplicates <FILE> [--execute] [--index-only] [--root <DIR>] [--include-empty] [--yes] [--format <FORMAT>]
```

## 2. The rules the implementation keeps

- Only a **confirmed byte-identical** file is `identical`: size from the anchor,
  candidates by size, every candidate `stat`-ed again (the index can be stale),
  the anchor and every path with the same `dev` + `ino` dropped (reported as
  `linked`), then SHA-256 compared with the anchor's.
- A candidate whose size differs at `stat` time is **never reported and never
  acted on**.
- Before each move, size, modification time and SHA-256 are taken again; a file
  that changed since it was hashed is skipped with the reason and the run
  continues.
- Protected paths are reported as `protected` and never moved: the existing
  `is_protected_root_name` / `is_cache_or_temp` rules plus the Library trees,
  the Trash and index areas, and another user's home. The walk does not enter
  them and counts how many it passed.
- Symbolic links are never followed, in the walk or at a candidate (`skipped`).
  A file that cannot be read is `unreadable` and the run continues.
- Deterministic ordering: candidates are merged by canonical parent path and
  reported in path order, so two runs over one tree print the same lines.

## 3. Acceptance mapping (BDD → test)

| Given / When / Then (from the issue) | Test |
|---|---|
| Two files with the same bytes; `duplicates anchor` reports the copy as `identical`, `reclaimable_bytes` is the size, exit 0, nothing moves | `tests/v146_duplicates_test.rs::a_byte_identical_copy_is_found_and_nothing_moves` |
| A file with the same size and different bytes is not `identical` | `a_size_match_with_other_bytes_is_not_a_copy` |
| A hard link to the anchor is `linked` and not a candidate for deletion | `a_hard_link_is_the_same_file_not_a_copy` |
| The anchor is not in the index; the default home walk finds the copy | `two_sources_that_name_the_same_file_report_it_once`, `an_index_only_run_does_not_walk`, and the measurement below (index 0 hits, walk 1) |
| `--index-only` says "index only, the walk is off" | `src/duplicates/mod.rs::an_index_only_run_asks_the_index_and_does_not_walk`, renderer test `an_index_only_run_says_the_walk_did_not_run` |
| `--execute` on a terminal asks, then moves to the Trash, and `undo` restores | `execute_moves_a_copy_to_the_trash_and_undo_brings_it_back` (injected Trash), `the_bridge_moves_a_real_file_to_the_real_trash` (`#[ignore]`, real Trash), and the manual run below |
| Without a terminal and without `--yes`, nothing moves and the flag is named | `src/main.rs::duplicates_hold`, `DUPLICATES_NO_TERMINAL` |
| A file of the anchor's size under `~/Library` (and the other protected trees) is `protected`, and is neither read nor moved | `a_protected_copy_is_reported_and_never_moved`, `src/duplicates/scan.rs::the_protected_trees_are_named` |
| A file rewritten after hashing is skipped with the reason | `a_copy_rewritten_after_hashing_is_not_moved`, `src/duplicates/identity.rs::a_rewritten_file_fails_the_recheck_even_at_the_same_size` |
| A zero-byte anchor is out of scope, `--include-empty` includes it | `an_empty_anchor_needs_the_flag_and_then_finds_empty_copies`, `src/duplicates/mod.rs::an_empty_anchor_needs_the_flag` |
| A candidate that cannot be read is `unreadable` and the run continues | `a_candidate_that_cannot_be_read_is_a_failure_and_the_run_continues` |
| A symbolic link is never followed | `a_symbolic_link_is_never_followed`, `src/duplicates/scan.rs::the_walk_does_not_follow_a_symbolic_link` |
| The same tree always reports the same order | `copies_are_reported_in_path_order`, `src/duplicates/scan.rs::the_walk_is_deterministic` |
| Help stays ASCII and free of the forbidden words | `tests/v070_zero_config_p1_help_test.rs::every_help_output_avoids_internal_phases_types_and_pipeline_words` (its walk now includes `duplicates`) |
| The `--format json` sentence names `duplicates` | `tests/v070_zero_config_p1_help_test.rs::format_help_states_which_commands_support_json` |
| Completions still derive from `--help` | `tests/completion_test.rs` (passes unchanged) |
| Existing `undo` behaviour is byte-for-byte identical | the existing undo tests (`tests/v140_relative_path_undo_test.rs` and the `operations::undo` unit tests) pass unchanged |
| Exit codes 0 / 1 / 2 | `a_usage_error_exits_two_before_anything_is_read`, `a_run_with_a_refusing_trash_reports_every_reason` (exit 1 path), `duplicates_failure_summary` |

## 4. Measured numbers

Machine: Apple M1, 16 GiB, macOS 26.4.1 (build 25E253), Japanese locale,
`target/debug` build of this worktree, Swift bridge compiled (not the stub: the
SDK has the Foundation Models framework). Measured 2026-12-13 around 17:36-17:45
JST.

How: a 1,234,567-byte file was written to the home (`~/kaseifu-issue69-measure.bin`,
sha256 `996217a230f43c0c528f798f3f74a4e1022ba0ad16bfbc719a57f97b57a4f57b`), and
the command was run with `/usr/bin/time -p` and `--format json`, from `~`, with
`KASEIFU_NO_COMPLETION_UPDATE=1`, so the numbers are the default the owner gets
when they type the command with no flags:

```sh
cd ~ && /usr/bin/time -p kaseifu duplicates ~/kaseifu-issue69-measure.bin --format json
cd ~ && /usr/bin/time -p kaseifu duplicates ~/kaseifu-issue69-measure.bin --index-only --format json
```

| Run | real | user | sys | `index_hits` | `walk_hits` | `candidates` | `skipped_roots` | `walk_symlinks` | `walk_errors` |
|---|---|---|---|---|---|---|---|---|---|
| default (index + walk), first run | **218.42 s** | 8.68 s | 90.93 s | 0 | 1 | 0 | 409 | 11,113 | 4 |
| default (index + walk), second run on the same tree | **201.53 s** | 8.74 s | 91.23 s | 0 | 1 | 0 | 409 | 11,113 | 4 |
| `--index-only` | **2.33 s** | 0.12 s | 0.02 s | 0 | 0 | 0 | - | - | - |

For scale, the same tree counted with the shell:

```sh
cd ~ && /usr/bin/time -p sh -c 'find ~ -xdev -print | wc -l'
# 6364769 entries; real 212.83s, user 3.92s, sys 96.33s
# (find: /Users/bookair18/.Trash: Operation not permitted - it cannot read the Trash either)
```

What the numbers say:

- **The index did not know the file** even though it was written minutes earlier
  (`index_hits 0` on every run, `mdfind` included). That is the owner's measured
  fact reproduced on this Mac, and it is the reason the walk is the default rather
  than an option.
- **The walk dominates the time**: ~200 s for 6.36 million entries in this home,
  and the second run is only 8 % faster, so the cost is per-entry syscalls (11,113
  symbolic links passed, 409 protected trees pruned, 4 directories that could not
  be read) rather than page cache misses. `find` needs 212.83 s for the same
  traversal, which is the same order: the walk is a full pass and cannot be made
  cheap by caching. `--index-only` is 2.33 s, which is the price of the whole
  answer being incomplete.
- `walk_hits 1` / `candidates 0` is the anchor itself: the walk sees it and the
  report does not list a file as a copy of itself.
- A home directory of this size is the worst case. A `--root` on one folder is a
  second or two.

### The Trash

The real Trash was exercised twice.

1. **In the test suite**, `#[ignore]`d so CI never touches a user's Trash:

   ```sh
   cargo test --test v146_duplicates_test -- --ignored
   # running 1 test
   # test the_bridge_moves_a_real_file_to_the_real_trash ... ok
   # test result: ok. 1 passed; 0 failed; 0 ignored
   ```

   It writes a temporary file, moves it through `kaseifu_trash_item`, checks that
   the path the Trash answered exists and is inside a Trash, and removes that
   file again.

2. **End to end through the binary** on a temporary tree (`/tmp/dupdemo`), with a
   throwaway `HOME` so the journal was not the real one:

   ```sh
   HOME=/tmp/fakehome kaseifu duplicates dupdemo/anchor.pdf --root /tmp/dupdemo --execute --yes
   # identical: /tmp/dupdemo/sub/copy.pdf (20 bytes) -> moved to Trash: /Users/bookair18/.Trash/copy.pdf
   # trash: 1 moved to the Trash, 20 bytes; undo brings them back
   HOME=/tmp/fakehome kaseifu undo
   # restored: /tmp/dupdemo/sub/copy.pdf
   ```

   The journal held exactly two rows afterwards:

   ```text
   ('trash', '/tmp/dupdemo/sub/copy.pdf', '/Users/bookair18/.Trash/copy.pdf', 'success', '2026-12-13T08:35:57Z')
   ('undo',  '/Users/bookair18/.Trash/copy.pdf', '/tmp/dupdemo/sub/copy.pdf', 'success', NULL)
   ```

   That is the shape the journal was extended for: the `trash` row carries the
   original path as its source and the path the Trash chose as its destination,
   which is what `undo` reads.

## 5. What was deliberately not done

- No hand-written Trash in Rust. A build whose `build.rs` fell back to
  `src/semantic/ffi_stub.rs` refuses `--execute` with `STUB_REFUSAL` before it
  reads a file.
- No unlink and no permanent delete anywhere: `grep -rn 'remove_file\|remove_dir_all' src/duplicates`
  finds nothing.
- No schema change: `destination_path` already existed and is TEXT, so an empty
  value holds "not known yet".
- No change to `last_successful_move` or `successful_moves_in_batch`; `undo`
  gained one query (`last_undoable_entry`, `operation IN ('move','trash')`), so a
  journal with no `trash` row answers exactly what it answered before.
- No new crate: `sha2`, `walkdir` and `libc` were already dependencies.
- Not implemented, per the issue: look-alike files (perceptual hashes), deleting
  without a person, the `organize` collision hint, `watch` integration, network
  volumes, rebuilding the index, several anchors, restoring from anywhere but
  the Trash.

## 6. Open points for the owner

- `--yes` currently skips the question **even on a terminal**, like
  `uninstall --purge`. If the owner wants the question to be unskippable on a
  terminal, that is a one-line change in `duplicates_hold`.
- A candidate whose size matches and whose bytes differ is counted
  (`size_only_matches` in JSON) but not listed in the text report. Naming those
  files would be a second report; the issue asked not to call them copies.
- The walk over a large home directory takes minutes. Shortening that (a
  default `--root` narrower than the home, or a depth cap) is a product decision
  this issue did not make.
