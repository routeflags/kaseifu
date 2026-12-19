# Policy glob proofs (Lean 4)

Lean model, proofs and shared vectors for `src/repo_policy/glob.rs`.
Lean is not a dependency of the product build, the Rust test suite or
`scripts/quality_check.sh`.

```bash
cd proofs && ./check.sh
```

- `Glob.lean` — the Lean model and proofs (`matches?_isSome_iff`,
  `matches?_tokensMatch`, `matches?_captures_length`, `matches?_captures_ok`).
- `glob-vectors.csv` — vectors shared by Lean (`lean --run Glob.lean`) and
  `tests/proof_glob_vectors_test.rs`.
- `lean-toolchain` — pins Lean 4.36.0 for elan.

Regenerate the vectors after an intentional Rust change:

```bash
cargo test --test proof_glob_vectors_test regenerate_glob_vectors -- --ignored
```

The proved properties and limits (the model is tied to Rust by the shared
vectors; the `MAX_MATCH_STEPS` budget is not modeled) are recorded in
`documents/plans/dev/20261219-lean-glob-proof.md`.
