#!/bin/sh
# Check the policy glob model and the shared vectors.
#
# Run from anywhere; it enters proofs/ first. Lean is not a build dependency
# of kaseifu — the binary, the Rust test suite and the release build never
# need it — so this is a separate check from scripts/quality_check.sh.
#
# Install the toolchain once with elan; proofs/lean-toolchain pins the
# version.
set -eu
cd "$(dirname "$0")"

LEAN=${LEAN:-lean}
if ! command -v "$LEAN" >/dev/null 2>&1; then
  echo "lean not found: install elan (https://lean-lang.org/lean4) or set LEAN" >&2
  exit 1
fi

"$LEAN" Glob.lean
"$LEAN" --run Glob.lean
