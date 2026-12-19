# ポリシーの glob マッチングを Lean 4 で証明する（#73）

Last updated: 2026-12-19. Status: **実装済み（PoC）**。issue #73 の範囲
（`repo_policy::glob` の PoC）を実装した。

## 1. 目的と範囲

`.kaseifu.toml` の `match_glob` を解く `src/repo_policy/glob.rs` を対象に、
モデルと証明を `proofs/Glob.lean` に置く。Rust を直接読む橋（Anneal 等）
は使わず、共有ベクタ `proofs/glob-vectors.csv` で実装との一致を結ぶ。

- Lean 4 モデル: `Glob::compile` 相当の `compilePattern`、`matches` 相当の
  `matchAux`、トークンの仕様 `Token.Allows` と分割関係 `TokensMatch`。
- 証明:
  - `matches?_tokensMatch`: モデルが `some` を返したら、トークン列を仕様
    どおり分割してパス全体を覆える。
  - `matches?_isSome_iff`: その分割が存在する iff モデルがマッチする
    （燃料上限のないモデル）。
  - `matches?_captures_length`: 返るキャプチャ値の数 = 宣言した名前の数。
  - `matches?_captures_ok`: 返るキャプチャ値は空でなく `/` を含まない。
- ベクタ: 25 個の有効パターン × 35 パス（一致・不一致・キャプチャ）と
  15 個の拒否パターン。Rust 側は `tests/proof_glob_vectors_test.rs` が
  読み、Lean 側は `lean --run Glob.lean` が読む。片方だけ実装を変えると
  一致しない行ができる。

## 2. 実行と生成

```bash
cd proofs && ./check.sh       # lean Glob.lean + lean --run Glob.lean
cargo test --test proof_glob_vectors_test
cargo test --test proof_glob_vectors_test regenerate_glob_vectors -- --ignored
```

- `proofs/lean-toolchain` は `leanprover/lean4:v4.36.0` を固定（elan で
  入れる）。Lake / Mathlib / 追加 Cargo 依存は使わない。
- CI: `.github/workflows/rust-quality.yml` に別の `Proof (Lean)` ジョブを
  追加。既存の `quality` ジョブ（`scripts/quality_check.sh`）は Lean なしの
  まま。
- 製品バイナリ・リリース・既存の品質ゲートは Lean に依存しない。

## 3. 限界

- 証明は Lean のモデルについてのもの。Rust 実装との一致は共有ベクタが
  覆う範囲まで。
- `MAX_MATCH_STEPS = 200_000` の燃料切れはモデルに含めない（通常の入力
  は上限に達しない）。上限の扱いは Rust 実装側に残る。
- `Template` の展開、`.kaseifu.toml` の読み込み全体、ファイルシステム
  操作は対象外。
- `compilePattern` の受理・拒否はベクタで確認するが、コンパイル処理自体
  の定理はない（マッチ意味論の証明が主対象）。
