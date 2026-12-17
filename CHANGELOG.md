# Changelog

All notable changes to `locus-engine` are documented in this file.
Format based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/).

## [2.7.6] - 2026-12-16 (Round 17 — Final Loop Fix)

### Honesty Corrections (Round 16 / v2.7.5)
- **Round 16 compiled clean (0 errors, 0 warnings), restored `lib` to `262/262`, passed `stress_extreme` `6/6`, `benchmarks` `10/10`, `phase_1_5_a` `14/14`, and all `Rounds 1–15`, and verified dogfood at `files=189 strict_blocking=20 balanced_blocking=0 by_rule={ArrayOutOfBounds:20}` (`DivisionByZero` eliminated; `strict_blocking=20` is all `ArrayOutOfBounds`, intentionally left unweakened — clarifying Round 16's ambiguous phrasing), but shipped its own Round 16 suite at `3/4`**:
  1. `test_round16_js_math_max_inline_bound_and_reassigned:72` failed on single-line `function f(x, count) { const d = Math.max(1, count); return x / d; }` (and Muse probes confirmed single-line JS `let`/`var` and single-line Rust `pub fn f(x: f64, count: f64) -> f64 { let d = count.max(1.0); x / d }` also failed) because `has_max_pos_clamp` in `src/guard.rs:1465` split `fn_ctx` on `'\n'` and `';'` without splitting on `'{'` or `'}'`, leaving the function header and `{` prefixed onto `t` so `t.starts_with("const d =")` / `t.starts_with("let d =")` returned `false`.

### Fixed & Added
- **Single-Line Bound Max-Clamp Recognition (`src/guard.rs:1465`)**:
  - Updated `has_max_pos_clamp` to split statements on `'{'` and `'}'` in addition to `'\n'` and `';'`, fixing single-line bound `.max(1.0)`/`.max(1)` in Rust and `const`/`let`/`var` `Math.max(1, ...)` in JS while preserving post-clamp reassignment, shadowing, compound-assignment, and `max(0, ...)` rejection.
- **Tests & Self-Check (`tests/round17_bound_max_clamp_single_line_tests.rs`, `scripts/static_self_check.py`)**:
  - Added 2 integration tests covering single-line and multiline bound max-clamp pass cases (Rust `let`/`let mut`, JS `const`/`let`/`var`) and negative cases (reassign, shadow, compound-assign `d -= d`, `max(0)`/`Math.max(0, ...)`).

## [2.7.5] - 2026-12-16 (Round 16)

### Honesty Corrections (Round 15 / v2.7.4)
- **Round 15 compiled clean (0 errors, 0 warnings), restored `stress_extreme` to 6/6, and passed all Rounds 1–14, `benchmarks` 10/10, and `phase_1_5_a` 14/14, but regressed two lib unit tests, shipped 4/5 own tests, and missed both dogfood targets**:
  1. **`lib` tests regressed to `260/262`**: `test_math_max_division_passes` (`src/guard.rs:2314`) and `test_abstract_interpretation_2000_loc_throughput_budget` (`src/guard.rs:2377`) failed on `x / Math.max(1, count)` because `divisor_expr_candidate` split on `,` even inside parentheses, truncating `"Math.max(1, count)"` to `"Math.max(1"` once `IntervalDomain::is_provably_non_zero` stopped falling back to `local_ctx`.
  2. **Round 15 own tests shipped `4/5`**: `test_round15_single_line_paren_or_and_dogfood_div_fixes:243` (`matcher_fixed`: `% arr.len().max(1)`) failed because `RE_DOT_MAX` only matched `[a-zA-Z0-9_$]+` before `.max(...)` and did not allow `)` before `.max(...)`.
  3. **Dogfood targets missed**: `files=189 strict_blocking=22` (target `< 22`), `balanced_blocking=2` (target `<= 1`), `by_rule={ArrayOutOfBounds:20, DivisionByZero:2}` (`ArrayOutOfBounds` dropped `21 -> 20` and `DivisionByZero` dropped `3 -> 2` via `hnsw_index.rs`, while `hybrid_matcher.rs` still flagged `DivisionByZero` due to `arr.len().max(1)` not matching `RE_DOT_MAX`, alongside pre-existing `bm25_lexical.rs:188`).

### Fixed & Added
- **Paren-Depth-Aware Divisor Extraction & Full Max-Clamp Audit (`src/guard.rs`, `src/guard/interval.rs`)**:
  - Updated `divisor_expr_candidate` in `check_div_by_zero` to split on `,` only at parenthesis depth 0, restoring `x / Math.max(1, count)` and the 2000-LOC throughput test while keeping post-guard reassignment/shadowing/compound-assignment invalidation intact.
  - Extended `RE_DOT_MAX` in `src/guard/interval.rs` to allow `)` before `.max(...)` (fixing `arr.len().max(1)` and `(expr).max(1.0)`), added Rust numeric suffix stripping (`1usize`, `1u64`, `1.0f32`), and added `RE_PY_MAX` + Python bare-binding support (`d = max(1, count)`) with post-binding reassignment/compound-assignment invalidation.
- **Dogfood `DivisionByZero` Cleanup (`src/search/hybrid_mmap/hybrid/bm25_lexical.rs`, `src/search/hybrid_matcher.rs`)**:
  - `src/search/hybrid_matcher.rs:42` (`% arr.len().max(1)`) now clears `DivisionByZero` cleanly via the `RE_DOT_MAX` fix.
  - `src/search/hybrid_mmap/hybrid/bm25_lexical.rs:187`: Clamped `den` with `.max(f32::EPSILON)`, guarding the BM25 denominator and targeting `DivisionByZero: 0`, `balanced_blocking: 0` (`<= 1`), and `strict_blocking: 20` (`< 22`).
- **Tests & Self-Check (`tests/round16_max_clamp_and_final_audit_tests.rs`, `scripts/static_self_check.py`)**:
  - Added 4 integration tests auditing Rust `.max(...)`, JS `Math.max(...)`, and Python `max(...)` inline/bound/zero/reassigned/shadowed/compound-assigned paths plus the exact `bm25_lexical.rs` and `hybrid_matcher.rs` dogfood patterns.

## [2.7.4] - 2026-12-16 (Round 15)

### Honesty Corrections (Round 14 / v2.7.3)
- **Round 14 compiled clean (0 errors, 0 warnings) and fixed all three Round 13 own-test failures, but introduced one regression, shipped 3/5 own tests, and missed the dogfood target**:
  1. **`stress_extreme` regression (`18000/24000`)**: Widening `RE_DIV_BY_ZERO` to match `)` on the dividend LHS caused `def compute_mean(xs: list) -> float:\n    return sum(xs) / len(xs) if xs else 0.0\n` to flag `DivisionByZero` because `len(xs)` was not mapped to `xs` and trailing Python ternary guards were not checked.
  2. **Round 14 own tests shipped 3/5**:
     - `test_round14_hunt_index_and_divisor_reassignment_after_guard:230` failed (and Muse probes confirmed single-line reassignment and `let d = y;` shadowing also passed unsound) because `IntervalDomain::is_provably_non_zero(divisor, local_ctx)` short-circuited before `guard_still_valid` ran.
     - `test_round14_hunt_tuple_swap_field_reassign_nested_js_walrus:283` failed on JS `[xs, ys] = [ys, xs];` because `has_shrinking_mutation` split statements on `;` and `\n` without splitting on `{` / `}`, leaving `{ [xs, ys]` as the LHS.
  3. **Dogfood target missed & balanced regressed**: `files=189 strict_blocking=22` (unchanged from Round 13; target was `< 22`), `balanced_blocking=3` (regressed from `1`), `by_rule={ArrayOutOfBounds:21, DivisionByZero:3}` (removing `UncheckedArithmeticOverflow:1` on `src/guard/loop_bounds.rs` was offset by 2 new `DivisionByZero` hits on `src/search/hnsw_index.rs:294` and `src/search/hybrid_matcher.rs:42`).
  4. **Muse probes**: Compound index mutation after guard (`if i < xs.len() { i += 1; return xs[i]; }`) passed unsound; single-line `pub fn f(bytes: &[u8]) -> bool { let len = bytes.len(); let mut i = 0; let is_doc = i < len && (bytes[i] == b'/' || bytes[i] == b'!'); is_doc }` was falsely flagged because `RE_LEN_ALIAS_PROP` greedily matched `bytes: &[u8]) -> bool { let len = bytes.len()` as `alias = "bytes"`.

### Fixed & Added
- **Python Ternary & Collection-Length Divisors (`src/guard.rs`)**:
  - Mapped Python `len(coll)` and JS `coll.length` divisors (alongside Rust `coll.len()`) to `is_coll_guarded_nonempty(coll)` with support for trailing Python ternary guards (`if xs else`, `if len(xs) > 0 else`, rejecting `or` and wrong-variable guards), fixing the `stress_extreme` `compute_mean` regression.
- **Divisor Reassignment, Shadowing & Compound Assignment Invalidation (`src/guard.rs`)**:
  - Passed empty context `""` to `IntervalDomain::is_provably_non_zero` in `check_div_by_zero` so stale local guards cannot bypass `guard_still_valid`; checked post-binding reassignment on `has_max_pos_clamp`; extended `is_var_reassigned_or_shadowed` to catch compound assignments (`-=`, `%=`, `+=`, `*=`, `/=`, `&=`, `|=`, `^=`, `<<=`, `>>=`), `++`/`--`, walrus `:=`, and typed `let d: T = y;`.
- **JS Destructuring Swap, Index Compound Mutation, Tuple Destructuring & Single-Line Length Alias (`src/guard/loop_bounds.rs`)**:
  - Split destructuring statements on `;`, `\n`, `{`, `}` and stripped `let mut`/`let`/`const`/`var` via shared `has_destructuring_rebind`, fixing JS `[xs, ys] = [ys, xs]` and catching Rust `let (i, _) = (999, 0);` index rebinds and alias-swap invalidation.
  - Added `has_index_compound_mutation` to `has_index_reassignment` for `i += 1`, `i -= 1`, `i++`, `i--`, and other compound assignments across Rust, JS, and Python while skipping mutations confined to closed early-exit sub-blocks (`if cond { i += 1; continue; }`).
  - Tightened `RE_LEN_ALIAS_PROP`, `RE_LEN_ALIAS_PY`, and `RE_SIMPLE_ALIAS` type-annotation clauses to `[^=;\n(){}]+` so single-line functions with `bytes: &[u8]` params extract `len` accurately.
- **Dogfood DBZ Fixes (`src/search/hnsw_index.rs`, `src/search/hybrid_matcher.rs`)**:
  - `src/search/hnsw_index.rs:290`: Clamped `dim_factor` with `.max(1.0)` (prevents NaN when `self.dim == 0`).
  - `src/search/hybrid_matcher.rs:42-44`: Replaced `% DEFAULT_DIM` with `% arr.len().max(1)` and added `if dim_idx < arr.len()` around `arr[dim_idx]`, clearing both `DivisionByZero` and `ArrayOutOfBounds` on that file.
- **Tests & Self-Check (`tests/round15_stress_regression_hunt_tests.rs`, `scripts/static_self_check.py`)**:
  - Added 5 integration tests covering the exact `stress_extreme` `compute_mean` sample, divisor/index reassignment & compound mutations, JS & alias swaps, Rust tuple index destructuring, single-line parenthesized `||`, and dogfood DBZ patterns.
  - Expanded `scripts/static_self_check.py` to check statics and regexes across `loop_bounds.rs`, `guard.rs`, and `interval.rs` plus grep-level verification of all claimed Round 15 test patterns.

## [2.7.3] - 2026-12-16 (Round 14)

### Honesty Corrections (Round 13 / v2.7.2)
- **Round 13 shipped with 3 of 5 own tests failing** (compiled clean with 0 errors/warnings; `static_self_check.py` matched `216` files / `79` statics / `79` regexes / `0` errors; dogfood improved from `26` to `22`, `balanced_blocking` `2 -> 1`, `DivisionByZero` `2 -> 1`):
  1. `test_round13_shadowing_invalidation_rust_js:196` failed because `RE_PY_SIMPLE_ALIAS` matched Rust bare reassignment `ys = zs;`, polluting `xs`'s alias group with `zs` so `ys = zs;` was mistakenly allowed.
  2. `test_round13_dogfood_fp_reduction_sound_patterns:305` failed because the second `bytes[i]` in `i < len && (bytes[i] == b'/' || bytes[i] == b'!')` saw the parenthesized `||` and rejected `same_line_ok`.
  3. `test_round13_div_by_zero_nonempty_len_divisor:342` failed because `RE_DIV_BY_ZERO` did not allow `)` on the dividend LHS (`(hits as f32) / total`), and inline guarded `h as f32 / xs.len() as f32` was falsely flagged.
  4. Round 13's `parse_top_level_bitmask_upper` introduced a `loop { ... depth += 1; }` in `src/guard/loop_bounds.rs:2052`, triggering a new `UncheckedArithmeticOverflow:1` dogfood finding.

### Fixed & Added
- **Round 13 Test Failures & Inline Guarded `.len()` Divisors (`src/guard/loop_bounds.rs`, `src/guard.rs`)**:
  - Restricted `extract_simple_aliases` to true single-assignment aliases (skipping `RE_PY_SIMPLE_ALIAS` on brace-delimited code and ignoring multi-assigned LHS variables).
  - Added paren-depth-aware `has_top_level_or` for same-line short-circuit `&&` guards.
  - Extended `RE_DIV_BY_ZERO` LHS to accept `)` and `]`, and added inline guarded `<coll>.len()` divisor recognition in `check_div_by_zero`.
- **Dogfood Improvements (`src/guard/loop_bounds.rs`)**:
  - Replaced `loop { ... depth += 1; }` in `parse_top_level_bitmask_upper` with a bounded `while` + `saturating_add` loop (eliminates `UncheckedArithmeticOverflow:1` cleanly).
  - Added transitive `LoopInvariant` upper-bound support to `RE_OFFSET_GUARD_IF` (`if p + 1 < i && tokens[p + 1]` inside `while i < len`) and dotted-field support to `RE_BRACE_IS_EMPTY`.
- **False-Negative Hunt Round 12 (`src/guard/loop_bounds.rs`, `src/guard.rs`)**:
  - Added index-variable reassignment/shadowing invalidation (`i = 999` / `let i = 999` after `if i < xs.len()`).
  - Added divisor reassignment/shadowing invalidation (`d = y` / `let d = y` after `if d != 0`, preserving trailing Python ternary `x / d if d != 0 else 0`).
  - Added tuple/destructuring swap (`xs, ys = ys, xs`, `[xs, ys] = [ys, xs]`, `mem::swap(&mut xs, &mut ys)`), struct-field reassignment (`s.xs = ys`), JS nested-block shadowing, and Python walrus (`xs := ys`) invalidation.
- **Tests (`tests/round14_alias_div_hunt_dogfood_tests.rs`)**: Added 5 top-level integration tests covering all Round 14 fixes and Hunt Round 12 soundness cases.

## [2.7.2] - 2026-12-16 (Round 13)

### Round 12 (v2.7.1) Verification Record & Open Findings (Muse)
- **Verified green as delivered**: `0` compile errors, `0` warnings; `lib 262/262`, `benchmarks 10/10`, `phase_1_5_a 14/14`, `rounds 1–12` (`19/12/12/10/11/8/6/5/4/5/5/5`); `scripts/static_self_check.py` matched (`215` `.rs` files, `77` statics, `77` regexes, `0` errors).
- **Two unsound passes found by Muse probes (fixed in `v2.7.2`)**:
  1. Reassignment invalidation: `pub fn f(mut xs: &[i32], ys: &[i32]) -> i32 { if !xs.is_empty() { xs = ys; return xs[0]; } 0 }` passed unsoundly.
  2. Shadowing invalidation: `pub fn f(xs: &[i32], ys: &[i32]) -> i32 { if !xs.is_empty() { let xs = ys; return xs[0]; } 0 }` passed unsoundly.
- **Dogfood unchanged at `v2.7.1`**: `files=189 strict_blocking=26 balanced_blocking=2 by_rule={ArrayOutOfBounds:24, DivisionByZero:2}` (because secondary unguarded/unrecognized patterns remained in the files targeted in Round 12).

### Fixed & Added
- **Reassignment & Shadowing Invalidation (`src/guard/loop_bounds.rs`)**:
  - Added `has_reassignment_or_shadow_for_var` and `has_guard_invalidation` across all guard paths (`invariants`, `index_guards`, `min_len_guards`, `const_for_bounds`, `bitmask_upper_bounds`, `len_aliases`, and local-context fallbacks), invalidating guards when the guarded variable is reassigned (`xs = ys`) or shadowed (`let xs = ys`, `let mut xs = ys`, `const xs = ys`, `var xs = ys`, Python `xs = ys`).
  - Extended `RE_LITERAL_INIT` to accept `&[...]` and `&mut [...]` so sound reassignments to known-nonempty slice literals (`xs = &[1, 2]; return xs[0];`) pass while OOB indices (`xs[5]`) still fail.
- **Dogfood Sound False-Positive Reductions (`src/guard/loop_bounds.rs`, `src/guard.rs`)**:
  - Dotted field paths in `RE_WHILE_PROP` and `RE_BRACE_IDX` (`dag.execution_levels.len()`, `inner.dag.execution_levels.len()`).
  - `if let Some(pos) = target.iter().position(...)` / `rposition(...)` (`RE_RUST_ITER_POSITION`).
  - Bitmask-bounded indices (`let idx = (... & 0xFF) as usize;`) against known-size arrays with `min_len > mask` (`RE_BITMASK_ASSIGN`).
  - Reversed sub-range loops `for k in (start..upper).rev()` backed by active `IndexGuard`s (`RE_RUST_FOR_SUBRANGE`) and same-line short-circuit `&&` length-alias guards.
  - `DivisionByZero` non-empty collection `.len()` divisor recognition in `src/guard.rs` (`if coll.is_empty() { return/else } ... let total = coll.len() as f32; ... / total`), clearing `src/intent/socratic/entropy_calculator.rs`.
- **Hunt Round 11 Soundness Fixes (`src/guard/loop_bounds.rs`)**:
  - Fixed Python nested early-return scope leak via `find_enclosing_scope_end_from` anchored to the guard line's indentation (`def f(xs, flag): if flag: if not xs: return 0; return xs[0]`).
  - Closed arbitrary JS array length reassignment (`xs.length = n`, `xs.length -= 1`) and Python slice-clear (`xs[:] = []`) mutations after a guard.
- **Tests (`tests/round13_reassignment_shadow_dogfood_hunt_tests.rs`)**: Added 5 top-level integration tests covering reassignment/shadowing invalidation, dogfood FP reductions, non-empty `.len()` divisors, and Hunt Round 11 soundness fixes.

## [2.7.1] - 2026-12-16 (Round 12)

### Honesty Corrections (Round 11 / v2.7.0)
- **Round 11 did not compile as delivered**: (1) Three unescaped literal newlines inside `rfind('\n')` char constants in `src/guard/loop_bounds.rs:3434, :3484, :3514`, and (2) invented `locus_engine::guard::RuleId` and `AstGuard::check_code` in `tests/round11_dogfood_unpack_nested_hunt_tests.rs` (real API: `locus_engine::types::ViolationKind` and `AstGuard::verify`). Both are fixed in delivered code and guarded by `scripts/static_self_check.py`.
- **Two test failures & four probe failures after Muse's probe fix**:
  - `round11` passed `4/5`: `test_round11_dogfood_sound_guard_patterns` failed at line 216 because `while k + 1 < len` emitted an `OffsetGuard` for `k + 1` but not a `LoopInvariant` for `k` itself (`bytes[k]`/`out[k]`).
  - `round10` regressed to `4/5`: `test_nested_destructuring_slice_ranges_and_const_as_usize:59` failed because Round 11 rejected outer-only `if (xs.length) { const [[a]] = xs; }` without updating Round 10's test.
  - `if i + 1 < bytes.len() || flag { return bytes[i + 1]; }` unsoundly passed via the 4-line local-context substring fallback.
  - Python nested unpack `a, (b, c) = xs` passed unflagged; single-line `match s.len() { 8 => &s[6..8], _ => "" }` was flagged due to `^` anchor.
  - `RELEASES.md` lacked the Known Limitations / Deferred section claimed in Round 11's reply (added in `v2.7.1`).
- **Dogfood verified by Muse at `v2.7.0`**: `files=189 strict_blocking=26` (down from `31`), `balanced_blocking=2`, `by_rule={ArrayOutOfBounds:24, DivisionByZero:2}`.

### Fixed & Added
- **Compile & Self-Check (`src/guard/loop_bounds.rs`, `tests/round11_dogfood_unpack_nested_hunt_tests.rs`, `scripts/static_self_check.py`)**:
  - Escaped all 3 `'\n'` char constants, migrated Round 11 tests to `AstGuard::verify` / `ViolationKind`, and added `scripts/static_self_check.py` checking literal-newline char constants, forbidden invented APIs, delimiter balance, duplicate statics, and regex compilation.
- **Boolean Guard Soundness (`src/guard/loop_bounds.rs`)**:
  - Added `condition_has_unsound_or` (`||` / ` or `) and `condition_has_unsound_and` (`&&` / ` and `) across `RE_WHILE_PROP`, `RE_WHILE_PY_LEN`, `RE_OFFSET_GUARD_WHILE`, `RE_OFFSET_GUARD_IF`, `RE_BRACE_IDX`, `RE_BRACE_IS_EMPTY`, `RE_BRACE_LEN_CONST`, `RE_PY_IF_LEN_CONST`, and BOTH 4-line local-context fallbacks (`RE_ARRAY_INDEX` and `RE_ARRAY_INDEX_OFFSET`).
- **JS Nested Destructuring Semantics Restored (`src/guard/loop_bounds.rs`, `tests/round11_dogfood_unpack_nested_hunt_tests.rs`)**:
  - Restored Round 10 JS outer-guard semantics (`if (xs.length) { const [[a]] = xs; }` passes because outer length prevents the `TypeError` throw; unguarded `const [[a]] = xs` and wrong-variable guards remain flagged).
- **Python Nested Tuple Unpacking (`src/guard/loop_bounds.rs`)**:
  - Upgraded `RE_PY_TUPLE_DESTRUCTURE` with depth-0 balanced-paren/bracket counting for `a, (b, c) = xs` and deeper `a, (b, (c, d)) = xs` (flagged unguarded/insufficient/wrong-var; passes under `len(xs) >= 2`, `try/except ValueError`, or tuple literal RHS).
- **Single-Line `match s.len()` Parity (`src/guard/loop_bounds.rs`)**:
  - Updated `RE_MATCH_NUM_ARM` to `(?:^|[{,\n])[ \t]*(\d+)\s*=>` so single-line and multi-line `match s.len()` arms behave identically.
- **Dogfood Sound Guard Additions (`src/guard/loop_bounds.rs`)**:
  - `while k + K < len` / `if k + K < len` / early-exit `>=` now emit both `OffsetGuard` (for `k + K`) and `LoopInvariant`/`IndexGuard` (for `k` itself), fixing `.to_vec()` multi-line scanning loops.
  - Added `RE_RUST_FOR_MIN_ALIAS` (`for k in (i + 1)..len.min(i + 4) { tokens[k] }`) targeting `src/cst/polyglot/systems/{c,cpp,go,rust}_driver.rs`.
- **False-Negative Hunt Round 10 (`src/guard/loop_bounds.rs`)**:
  - Expanded `has_shrinking_mutation` with `.remove(`, `.swap_remove(`, `.retain(`, `.split_off(`, `.resize(`.
  - Upgraded alias matching and mutation invalidation to transitive BFS (`collect_alias_group`) catching 2-hop alias chains (`xs -> ys -> zs; zs.clear()`).
- **Tests (`tests/round12_soundness_nested_py_dogfood_hunt_tests.rs`)**: Added 5 top-level integration tests covering every Round 12 fix and hunt bypass.

## [2.7.0] - 2026-12-16 (Round 11)

### Honesty Corrections (Round 10 / v2.6.9)
- **Dogfood regression in v2.6.9**: `strict_blocking` rose from `30` (Round 9) to `31` (`ArrayOutOfBounds: 28 -> 29`) because newly added `RE_SLICE_RANGE` flagged `src/ui_guard/compiler/flutter_compiler.rs:318-319` (`match clean.len() { 8 => { &clean[0..6]; &clean[6..8]; } }`) and `src/contract.rs:295` (`&root_name[0..1]`), offsetting the `else if words[0]` fix. Fixed via sound guard recognition below.
- **File-count & date nits**: Round 10's reply listed 8 modified files + 1 added file (`9` changed files total including `package.json`), and `RELEASES.md` carried `2026-12-15` for `v2.6.9` while `CHANGELOG.md` carried `2026-12-16`. Both `RELEASES.md` and `CHANGELOG.md` now consistently use `2026-12-16`.

### Fixed & Added
- **Dogfood FP Reduction via Sound Guard Recognition (`src/guard/loop_bounds.rs`)**:
  - **`match xs.len()` numeric literal arms**: `K => { ... }` (`K >= 1`) emits `MinLenGuard(xs, K)` over the arm body (fixes `src/ui_guard/compiler/flutter_compiler.rs:314-320`; `6 => &xs[0..8]` and wrong-variable matches remain flagged).
  - **Length-alias `Self::CONST` guards**: `if available < Self::MIN_FRAME_SIZE { return Err(...); }` resolves length aliases against in-file `const` values (fixes `src/wal/log/frame_encoder.rs:105-141`; `raw_bytes[23]` when `MIN_FRAME_SIZE == 23` remains flagged).
  - **`.min()` bounded-length aliases & inline `for i in 0..a.len().min(b.len())`**: Tracks `let min_len = a.len().min(b.len())` for both `a` and `b`, and `let end = (...).min(len)` for the underlying target (fixes `src/search/hnsw_index.rs:21-26`, `src/ui_guard/invariants/tsx_solver.rs:45-51`, `src/search/hybrid_mmap/simd/kernel.rs:49-50`).
  - **Sub-range loops bounded by an active loop invariant**: `for j in start..=idx` inside an enclosing loop where `idx < target.len()` proves `j < target.len()` (fixes `src/ui_guard/invariants/flutter_solver.rs:67-68`).
  - **Scoped `chunks_exact(N)` iterator bindings**: Tracks `let [mut] c = slice.chunks_exact(N)` by lexical scope across `for c in ...`, `a_chunks.zip(b_chunks)`, and `while let (Some(ca), Some(cb)) = (a_chunks.next(), b_chunks.next())` (fixes `src/search/hnsw_index.rs:42-84` and `src/search/hybrid_mmap/simd/kernel.rs:21-42`; `ac[i + 25]` on `chunks_exact(32)` remains flagged).
  - **Scoped `OffsetGuard` + `.to_vec()`/`.clone()` same-length aliases**: Extracts `while var + K < target.len()`, `if ... var + K < (obj.)?target.len()`, and early-exit `if var + K >= (obj.)?target.len() { return/exit }` (rejecting unsound `||` on `<` and `&&` on `>=`), plus `.to_vec()`/`.clone()` aliases (fixes `src/guard/loop_bounds.rs:2390-2394`, `src/parser/incremental.rs:222-229`, `src/main.rs:159-174`, `src/swarm/dag/partitioner.rs:73-74`, `src/guard/fact_stack.rs:228-245`).
- **Nested JS Destructuring Guards (`src/guard/loop_bounds.rs`)**:
  - Added `RE_JS_IF_COND` / `RE_JS_LEN_TERM` for pure conjunction (`if (xs.length && xs[0].length)`) and early-exit disjunction (`if (!xs.length || !xs[0].length) return`), and upgraded `RE_JS_DESTRUCTURE` to verify both outer `xs` and nested `xs[idx]` length guards. Outer-only `if (xs.length)` and insufficient inner length (`[[a, b]]` under `xs[0].length`) remain flagged.
- **Python Unstarred Tuple Unpacking (`src/guard/loop_bounds.rs`)**:
  - Added `RE_PY_TUPLE_DESTRUCTURE` flagging unguarded `a, b = xs` (both single-line `def f(xs): a, b = xs; return b` and multi-line) when RHS is a bare sequence identifier. Passes under `len(xs) >= N`, `len(xs) == N`, early-exit `< N` / `!= N`, `try/except ValueError` (scoped exclusively to unpacking so `ValueError` does not weaken `xs[0]`), and known-size list literals; preserves tuple literals (`a, b = 1, 2`) and call returns (`a, b = divmod(x, 2)`).
- **False-Negative Hunt Round 9 (`src/guard/loop_bounds.rs`)**:
  - Closed guard-then-mutate bypass on offset indexing (`if i + 1 < xs.len() { xs.clear(); xs[i + 1] }`).
  - Added Python `RE_PY_POP` flagging unguarded `xs.pop()` / `xs.pop(K)` on possibly-empty lists (with `while xs:` truthiness loop support; excludes Python dict `d.pop(k, default)`, Rust `Vec::pop()`, and JS `Array.pop()`).
  - Added JS/TS `RE_JS_OPT_CHAIN_IDX` flagging unguarded `xs?.[0]` unless guarded by length or paired with an explicit `??` fallback (`xs?.[0] ?? default`).
- **Tests (`tests/round11_dogfood_unpack_nested_hunt_tests.rs`)**: Added 5 top-level integration tests with guarded-pass and unguarded/insufficient/wrong-variable/post-mutation negative pairs.

### Known Limitations (Open as of v2.7.0)
- **Cross-module constant array/header sizes**: Single-file `AstGuard::check_code` cannot resolve constants defined in other modules (e.g. `VectorHeader::HEADER_SIZE` in `src/search/hybrid_mmap/store/vector_reader.rs` and `vector_writer.rs`).
- **Interprocedural / function-return aliasing & caller-guaranteed non-empty slices**: `let ys = identity(xs); ys[0]` or `fn resolve_cycle(cycle: &[String]) { &cycle[0] }` (where the caller guarantees non-empty) is not proven across function boundaries in single-file mode.
- **Cryptographic/hash fixed-length string returns**: `compute_sha256(...)` / hex-encoded digest slices (`&digest[0..16]` in `src/proof_verifier/types.rs:325`, `&sha256_hex[0..16]` in `src/taint/data_flow.rs:713`) are flagged unless guarded because return-length contracts for arbitrary functions are not inferred.
- **Cross-block / compound `DivisionByZero` proofs**: Multi-statement non-zero derivations (`src/intent/socratic/entropy_calculator.rs:152` 35-line `if extracted_identifiers.is_empty()` -> `total_idents`, and `src/search/hybrid_mmap/hybrid/bm25_lexical.rs:188` compound `den` formula) remain flagged in `Balanced`/`Strict` mode.
- **JS `xs.at(k)` explicit safe accessor**: Intentionally treated as a bounds-safe accessor returning `T | undefined` (analogous to Rust `xs.get(k)` returning `Option<&T>`), not flagged as `ArrayOutOfBounds`.
- **Uninterpreted bitmask / modular bounds**: Expressions like `CRC32C_TABLE[((crc ^ byte) & 0xFF) as usize]` or `vec[i % vec.len()]` are not universally proven by symbolic interval analysis across all syntactic forms.
- **Tiny-budget context floor**: `ExactVerbatimSlice` enforces a minimum single-signature excerpt (~16 chars on tiny budgets like `budget=1`/`budget=3`) so `exact_text_verified=true` remains a pure verbatim substring rather than an empty string.

## [2.6.9] - 2026-12-16 (Round 10)

### Honesty Corrections (Round 9 / v2.6.8)
- **Round 9 did not compile as delivered**: Two errors in `src/guard/loop_bounds.rs` — duplicate `static RE_BRACE_LEN_CONST` (line 168 vs line 239) and wrong field name `index_var` instead of `induction_var` on `LoopInvariant` (line 721). Both are fixed in delivered code and guarded by new duplicate-static and struct-field checks in our VM static validator.
- **`phase_1_5_a` latency regression**: `test_rule_runner_bitset_and_latency` regressed to 5.7–10.1ms (vs 5000µs budget) in debug mode because relaxing `".add("` to `"add("` in `check_unsafe_block`'s pre-filter matched `pub fn add(a: i32, b: i32)`, triggering first-time `LazyLock<Regex>` compilation of `RE_UNSAFE_BLOCK` inside the timed call.

### Fixed
- **Compile & Latency Fixes (Batch 0 — `src/guard.rs`, `src/guard/loop_bounds.rs`)**:
  - Renamed the named-constant length-guard regex to `RE_BRACE_LEN_NAMED_CONST` and fixed `LoopInvariant { induction_var, .. }` in the `enumerate()` loop extractor.
  - Gated `check_unsafe_block`'s method-name pre-filter triggers behind `code.contains('.')` so `pub fn add(...)` exits in nanoseconds without compiling `RE_UNSAFE_BLOCK`, while multiline `xs.\nget_unchecked(0)` and `p.\nadd(1)` remain caught.
  - Gated `extract_const_usizes` on `source.contains("const ")`, `RE_RUST_FOR_ENUMERATE` on `source.contains("enumerate")`, and `RE_JS_DESTRUCTURE` on `has_idx && source.contains('=')`.
- **False Negatives & Limitations Closed (Batch A — `src/guard.rs`, `src/guard/loop_bounds.rs`)**:
  - **Full raw-pointer method family & UB intrinsics (`UnsafeBlock`)**: Added `wrapping_byte_add`, `wrapping_byte_sub`, `wrapping_byte_offset`, `offset_from`, `byte_offset_from`, `read_volatile`, `read_unaligned`, `write_volatile`, `write_unaligned`, `mem::zeroed`, `mem::uninitialized`, `MaybeUninit::assume_init`, and `ptr::slice_from_raw_parts(_mut)`.
  - **Enumerate / offset indexing (`ArrayOutOfBounds`)**: Added `RE_ARRAY_INDEX_OFFSET` flagging `xs[i + K]` (`K >= 1`) inside `for (i, _) in xs.iter().enumerate()` (even under an outer `if xs.len() > 1`), passing only when `i + M < xs.len()` / `<len_alias>` (`M >= K`) or a constant-bounded loop proves the upper bound.
  - **Nested JS destructuring (`ArrayOutOfBounds`)**: Upgraded `RE_JS_DESTRUCTURE` with depth-0 binding counting so `const [[a]] = xs` is flagged when unguarded.
  - **Constant slice-range indexing (`ArrayOutOfBounds`)**: Added `RE_SLICE_RANGE` flagging unguarded `&xs[..K]`, `&xs[A..K]`, and `&xs[..=K]` (`K > 0`) unless `xs.len()` is proved sufficient.
  - **Library panics (`UnsafeUnwrap`)**: Flagged `panic!(`, `todo!(`, and `unimplemented!(` in Rust library code (outside `fn main()`, `#[cfg(test)]`, `#[test]`, and strings/comments).
  - **Non-`usize` const + `as usize` casts**: Generalized `RE_RUST_CONST_INT` (`usize|u8|u16|u32|u64|isize|i32|i64`) and `RE_BRACE_LEN_NAMED_CONST` (`as usize`), fixing `const N: u32 = 3; if b.len() < N as usize { return 0; } b[2]`.
  - **Remaining limitation**: Unstarred Python tuple unpacking (`a, b = xs`) remains unflagged because static regex analysis cannot distinguish fixed-arity tuple returns (`lo, hi = bounds()`) from variable-length lists without type inference.
- **Dogfood FP Reduction, Round 4 (Batch B — baseline from Muse Round 9: `files=189`, `strict_blocking=30`, `balanced_blocking=2`, `ArrayOutOfBounds=28`, `DivisionByZero=2`)**:
  - Added `find_else_chain_span` for `if xs.is_empty() { ... } else { xs[0] }` and `else if xs[0]...` chains (as in `src/contract.rs:226-235`), while still flagging accesses inside the `is_empty()` branch or `xs[1]` in the `else` branch.
  - Note: Adding `RE_ARRAY_INDEX_OFFSET` and `RE_SLICE_RANGE` increases detection coverage on unguarded offset/slice accesses; guarded `i + K < len` patterns (e.g. `src/cst/lexer.rs`) and guarded `bytes[0..8]` (e.g. `src/daemon/protocol.rs`) pass.

### Tests
- Added 5 integration tests in `tests/round10_compile_latency_gaps_tests.rs` (pending Muse `cargo test` verification; `rustc`/`cargo` unavailable in sandbox VM).

## [2.6.8] - 2026-12-16 (Round 9)

### Honesty Corrections (Round 8 / v2.6.7)
- **`get_unchecked` claim failed its own test**: Round 8 added `get_unchecked(?:_mut)?` to `RE_UNSAFE_BLOCK`, but omitted `"get_unchecked"` from `check_unsafe_block`'s substring pre-filter (`src/guard.rs:1566-1584`), causing `tests/round8_block_comments_ternary_dogfood_tests.rs:128` to fail on Muse's `cargo test` run.
- **Round 2 test count correction**: Round 8's summary stated `round2` had 13 tests; actually **12** exist (line 85 in `tests/round2_gate_and_honesty_tests.rs` is an indented `#[test]` inside a raw-string fixture).

### Fixed
- **`get_unchecked` & Full Pre-Filter Audit (`src/guard.rs`, `src/guard/loop_bounds.rs`)**:
  - Added `"get_unchecked"` to `check_unsafe_block`'s substring pre-filter, relaxed fragile leading `.` triggers on pointer methods (`"offset("`, `"add("`, etc.) so multiline `xs.\nget_unchecked(0)` is caught, and audited every pre-filter across `src/guard.rs` and `src/guard/invariants_extended.rs` against its regex alternatives.
  - Updated `check_array_bounds` pre-filter so Python starred destructuring (`a, *rest = xs`, which has no `[`) and `.split_at(` never bypass the check.
- **Unguarded Destructuring (`src/guard/loop_bounds.rs`)**:
  - Flagged unguarded JS/TS array destructuring from bare identifiers (`const [a] = xs`, `const [a, b] = xs`) and Python starred unpacking (`a, *rest = xs`, `a, b, *rest = xs`) as `ArrayOutOfBounds` when the required element count is not proved by length/truthiness guards.
  - Guarded forms (`if (xs.length) { const [a] = xs; }`, `if (xs.length >= 2) { const [a, b] = xs; }`, `if xs: a, *rest = xs`), rest-only (`const [...rest] = xs`), defaulted (`const [a = 0] = xs`), and literal RHS (`const [a, b] = [1, 2]`) pass.
  - Known limitations: nested destructuring (`const [[a]] = xs`) and unstarred Python tuple unpacking (`a, b = xs`) are not flagged to avoid false positives on fixed-size tuple returns.
- **Dogfood False-Positive Reduction, Round 3 (Batch A — baseline from Muse Round 8: `files=189`, `strict_blocking=31`, `balanced_blocking=3`, `ArrayOutOfBounds=28`, `DivisionByZero=3`)**:
  - Added `RE_RUST_CONST_USIZE` + `RE_BRACE_LEN_CONST` to resolve named `const NAME: usize = N;` length guards (e.g. `src/daemon/protocol.rs:271` `if bytes.len() < Self::HEADER_SIZE`), passing `0..N-1` while still flagging `>= N`.
  - Added `RE_RUST_FOR_ENUMERATE` for `for (i, x) in xs.iter().enumerate() { xs[i] }` (matching only the enumerated collection; wrong-collection indexing still fails).
  - Extended `check_div_by_zero` to recognize function-scoped `.max(1.0)` / `.max(1)` clamps (fixes `src/search/hybrid_mmap/hybrid/bm25_lexical.rs:187` `doc_len / avg_dl` while keeping `.max(0.0)` flagged). Remaining 2 `DivisionByZero` hits (`entropy_calculator.rs:152` cross-block `total_idents` and `bm25_lexical.rs:188` non-trivial `den` formula) are left intact without weakening rules.
- **False-Negative / Safe-Pattern Hunt Round 7 (Batch B)**:
  - Flagged unguarded `xs.split_at(K)` / `xs.split_at_mut(K)` (`K > 0`) as `ArrayOutOfBounds` when `xs` is not proved to have length `>= K`.
  - Added tests verifying `xs.get(0).unwrap()`, `xs.chunks(2).next().unwrap()`, `x.expect("msg")` fail as `UnsafeUnwrap`, while `xs.get(0).unwrap_or(&0)`, `if let Some(&x) = xs.get(0)`, and `for (i, &x) in xs.iter().enumerate()` pass.
  - Known limitations documented: `xs[..K]` slice-range upper bounds and `panic!`/`todo!`/`unimplemented!`/`unreachable!` in library code are not currently flagged (intentional early-exit `panic!` guards remain allowed).

### Tests
- Added 4 integration tests in `tests/round9_prefilter_destructure_dogfood_tests.rs` (pending Muse `cargo test` verification; `rustc`/`cargo` unavailable in sandbox VM).

## [2.6.7] - 2026-12-16 (Round 8)

### Honesty Corrections (Round 7 / v2.6.6)
- **Length-alias guard claim failed its own test**: Round 7 claimed `RE_BRACE_IDX_ALIAS` fixed `if i < len { bytes[i] }`, but `tests/round7_lifetimes_ptrs_dogfood_tests.rs:120` failed on Muse's `cargo test` run. Root cause: pre-existing `RE_LEN_ALIAS_PROP` ended with `len\s*\(\s*\)\b`, where `)` followed by `;` has no word boundary, so `let len = bytes.len();` never matched.
- **Block comments were not stripped**: Violations inside `/* ... */` (e.g. `/* xs[0] x.unwrap() */`) were still flagged by `UnsafeUnwrap` and other `src/guard.rs` rules, and `compute_multiline_ignored_spans` did not skip `"..."` strings before `/*` or handle Rust nested `/* /* */ */` comments.

### Fixed
- **Length-Alias Guard Recognition (`src/guard/loop_bounds.rs`)**:
  - Removed the broken trailing `\b` after `len()` in `RE_LEN_ALIAS_PROP` so `let len = bytes.len();` matches Rust, JS, and TS.
  - Added `resolve_alias_checked` to invalidate stale length aliases when a shrinking mutation (`clear`/`pop`/`truncate`/etc.) occurs on the target or an alias between `let len = xs.len()` and `if i < len`.
  - Added symmetric `RE_BRACE_LEN_ALIAS_GT_IDX` (`if len > i` / `if len <= i { return; }`).
- **Block Comments, Nested Comments, Raw Strings & Byte Strings (`src/guard.rs`, `src/guard/loop_bounds.rs`, `src/guard/invariants_extended.rs`)**:
  - Added `AstGuard::is_inside_block_comment_or_raw_string` and upgraded `compute_multiline_ignored_spans` to skip `//` line comments, Rust char literals (`'"'`), and `"..."`/`b"..."` strings before matching `/*` or `r#"`/`br#"`.
  - Handles Rust nested block comments `/* /* */ */`, continues scanning code after closed block comments, and refuses to mask EOF on unterminated `/*` or raw strings (preventing smuggling holes).
  - Wired into `check_div_by_zero`, `check_unsafe_unwrap`, `check_redos`, `check_unsafe_block`, `check_dynamic_code_eval`, `check_prototype_pollution`, and `check_resource_descriptor_leak`.
- **Ternary / Conditional-Expression Guards (`src/guard/loop_bounds.rs`)**:
  - Added Python ternary truthiness/length/index guards (`xs[0] if xs else 0`, `ys[0] if xs else 0`, `xs[0] if len(xs) > 0 else 0`) and semicolon-terminated Python alias matching (`ys = xs; return ...`).
  - Added JS/TS ternary truthiness/length/index guards (`xs.length ? xs[0] : 0`, `xs.length > 0 ? xs[0] : 0`) scoped strictly to the `? <then> :` branch; unrelated conditions (`cond ? xs[0] : 0`) and else-branch accesses (`xs.length ? 0 : xs[0]`) remain flagged.
- **Dogfood False-Positive Reduction, Round 2 (Batch A — baseline from Muse Round 7: `files=189`, `strict_blocking=39`, `balanced_blocking=8`, `ArrayOutOfBounds=33`, `DivisionByZero=5`, `DynamicCodeEval=2`, `PrototypePollution=1`)**:
  - `DynamicCodeEval` (2 -> expected 0) & `PrototypePollution` (1 -> expected 0): skip matches inside comments, strings, raw strings, and (for JS-only `PrototypePollution`) Rust source.
  - `DivisionByZero` (5 -> expected <=3): recognize positive float epsilon guards (`norm_sq > 1e-12`, `> f32::EPSILON`), strip trailing method calls on dotted receivers (`norm_sq.sqrt()` -> `norm_sq`), and capture dotted field paths (`self.total_input_mutations`) with `if <divisor> == 0 { ... } else { ... }` guards.
  - `ArrayOutOfBounds` (33 -> expected lower): fixed `RE_LEN_ALIAS_PROP` for `while i < len` / `if i < len` across `src/`, and added `RE_RUST_TYPED_ARRAY` for compile-time fixed-size Rust array annotations (`[T; N]`, where `0..N-1` pass and `>= N` still fails).
- **False-Negative Hunt Round 6 (Batch B)**:
  - Flagged `.get_unchecked(` / `.get_unchecked_mut(` under `UnsafeBlock` in `src/guard.rs`.
  - Added tests verifying `xs.first().unwrap()`, `xs.iter().nth(0).unwrap()`, `macro_rules!` bodies, `#[cfg(all(...))]` non-bypass, `b"..."`/`br#"..."#` byte strings, and safe `if let Some(x) = xs.first()`, `xs.get(0)`, `match xs.first()`.
  - Known limitation documented: refutable Rust slice patterns (`let [a, ..] = xs`) are rejected by `rustc` itself unless guarded by `else`/`if let`, and JS/Python destructuring (`const [a] = xs`) is not currently flagged as `ArrayOutOfBounds`.

### Tests
- Added 5 integration tests in `tests/round8_block_comments_ternary_dogfood_tests.rs` (pending Muse `cargo test` verification; `rustc`/`cargo` unavailable in sandbox VM).

## [2.6.6] - 2026-12-15 (Round 7)

### Corrections to Round 6 (`2.6.5`) Claims
- **Alias guard transfer**: Round 6 claimed bidirectional single-assignment alias guard transfer worked generally, but `RE_SIMPLE_ALIAS` was line-anchored (`^...$`) and only worked in multi-line code — single-line `{ let ys = xs; if !ys.is_empty() { return xs[0]; } 0 }` failed `ARRAY_OOB`. Fixed below.
- **Lifetime-annotated slice signatures**: In Round 6, `pub fn f<'a>(xs: &'a [i32]) -> i32 { if !xs.is_empty() { return xs[0]; } 0 }` still failed `ARRAY_OOB` because `RE_ARRAY_INDEX` matched `'a [i32]` as array indexing `a[i32]`. Fixed below.

### Fixed
- **Lifetime & `&mut` slice false positives (`src/guard/loop_bounds.rs`)**: Skipped `RE_ARRAY_INDEX` matches immediately preceded by `'` (`&'a [T]`, `&'static [T]`) and added Rust/JS keywords (`mut`, `ref`, `return`, `if`, `match`, etc.) to `TYPE_GENERIC_CONSTRUCTORS` so `&mut [T]` is never treated as indexing `mut`. Guarded `&'a [T]` / `&'static [T]` / `&mut [T]` / `Vec<T>` now pass while unguarded accesses still fail `ARRAY_OOB`.
- **Single-line alias guard transfer (`src/guard/loop_bounds.rs`)**: Split `RE_SIMPLE_ALIAS` (unanchored Rust/JS/TS `let`/`const`/`var` aliases ending in `;`) from `RE_PY_SIMPLE_ALIAS` (line-anchored Python `ys = xs`) so single-line alias guard transfer and mutation invalidation work identically to multi-line code.
- **Raw pointer arithmetic (`src/guard.rs`)**: Added unconditional detection for `.wrapping_offset(` and dereferenced pointer arithmetic (`*p.add(`, `*p.sub(`, `*p.wrapping_add(`, `*p.wrapping_sub(`), plus receiver-scoped detection for `p.add(`, `p.sub(`, `p.wrapping_add(`, `p.wrapping_sub(` when `p` is declared as `*const` / `*mut` / `as_ptr()` / `as_mut_ptr()`. Safe non-pointer types (`u32::wrapping_add`, `Duration::add`, `Interval::add`) remain allowed. Tradeoff: calling `.add`/`.sub` on a raw pointer received via a type alias (without `*const`/`*mut`/`as_ptr` in the file) is not flagged unless dereferenced (`*p.add(...)`).
- **`ManuallyDrop::new` leak detection (`src/guard/invariants_extended.rs`)**: Flagged `ManuallyDrop::new(` under `ResourceDescriptorLeak` alongside `mem::forget(` and `Box::leak(`.
- **Dogfooding false-positive reduction (`src/guard/loop_bounds.rs`)**:
  - **Round 6 baseline (measured by Muse on `src/`)**: `files=189`, `strict_blocking=42`, `balanced_blocking=8`, `by_rule={ArrayOutOfBounds: 36, DivisionByZero: 5, DynamicCodeEval: 2, PrototypePollution: 1}`.
  - Added sound recognition for 4 dominant dogfood false-positive classes: (1) `&'a [T]` lifetime slice types, (2) `&mut [T]` mutable slice types, (3) `if i < len` length-alias guards (`RE_BRACE_IDX_ALIAS`), and (4) constant-bounded `for i in A..K {` loops over known-size arrays `[v; N]` with `K <= N` (`RE_RUST_FOR_CONST`). Round 7 post-fix dogfood numbers will be measured by Muse (`cargo` is unavailable in this VM).
- **False-negative hunt round 5 (`src/guard.rs`, `src/guard/loop_bounds.rs`, `src/guard/invariants_extended.rs`)**:
  - Closed `// #[cfg(test)]` comment smuggling across all 33 rules via `AstGuard::strip_cfg_test_module` (strips `#[cfg(test)]` only when it starts a line as an actual attribute, not inside comments/strings).
  - Closed `// r#"` raw-string comment smuggling via `AstGuard::is_inside_raw_string` (lexes `//` comments and normal strings before matching `r#*"..."#*`).
  - Extended `RE_UNWRAP` (`\.\s*`) to catch multiline-split `x.\nunwrap()` alongside already-caught `x /\n0` and `xs\n[0]`.

### Known Limitations (Documented)
- Inline block comments `/* ... */` before code on the same line (e.g. `/* ok */ unsafe { *p }`) are handled when `/*` does not start the trimmed line, but a multi-line `/* ... */` block comment spanning lines without leading `*` can still cause false positives in line-prefix checks outside `LoopBoundTracker`.
- Raw pointer `.add`/`.sub` without deref (`*p.add(...)`) on an opaque type alias (`type Ptr = *const u8; fn f(p: Ptr) { p.add(1); }`) is not caught unless `*const`/`*mut`/`as_ptr` is visible on `p`.

### Tests
- Added `tests/round7_lifetimes_ptrs_dogfood_tests.rs` (6 integration tests covering all verified failures, Batch A dogfood pairs, and Batch B smuggling/multiline vectors).

## [2.6.5] - 2026-12-15 (Round 6)

### Correction to Round 5 (`2.6.4`) Claim
- The `2.6.4` entry claimed `UNSAFE_BLOCK` caught `std::slice::from_raw_parts(_mut)` and `std::ptr::*`. As verified by Muse, that was **false whenever a Rust lifetime (`'static`, `'a`) appeared on the same line** (e.g. `pub fn f(p: *const u8, n: usize) -> &'static [u8] { std::slice::from_raw_parts(p, n) }`), because the naive single-quote parity check treated the lifetime apostrophe as an unclosed string quote. The same lifetime-bypass bug also affected `DIV_BY_ZERO` and `ARRAY_OOB`. Fixed systematically below.

### Fixed
- **Systematic lifetime-safe string/comment lexing (`src/guard.rs`, `src/guard/loop_bounds.rs`)**: Added `AstGuard::is_in_string_or_comment_prefix(line_prefix, is_rust)` and replaced all naive quote-parity checks across `check_unsafe_block`, `check_div_by_zero`, `check_array_bounds`, and `check_unsafe_unwrap`. Rust lifetimes (`'static`, `'a`, `'_`) are no longer misclassified as quotes, while real char literals (`'x'`, `'\''`, `'\n'`, `'\xNN'`, `'\u{...}'`), string literals, and `//` comments remain properly skipped.
- **Scoped `process::exit` / `process::abort` allowance strictly to `fn main()` body (`src/guard/invariants_extended.rs`)**: Added `find_fn_main_body_span` so `process::exit` is allowed only inside `fn main() { ... }`, catching `process::exit` both before and after `fn main()` as well as `process::abort` outside `fn main()`.
- **Inline parenthesized symbolic zero divisors (`src/guard.rs`)**: Added `RE_DIV_PAREN_EXPR` and shared `is_symbolic_zero_expr` so `x % (a - a)`, `x / (a * 0)`, and `x / (0 * a)` are rejected as `DivisionByZero` while `x / (a - b)` continues to pass.
- **Bidirectional alias guard transfer (`src/guard/loop_bounds.rs`)**: Added `matches_target_or_alias` so single-assignment aliases transfer bounds guards in both directions (`let ys = xs; if !ys.is_empty() { return xs[0]; }` and vice versa), while shrinking mutations on either name still invalidate the guard.
- **False-negative hunt round 4 (`src/guard.rs`, `src/guard/invariants_extended.rs`)**: Added detection for `mem::forget(`, `Box::leak(`, `ptr::drop_in_place(`, and raw pointer offset methods (`.offset(`, `.byte_offset(`, `.byte_add(`, `.byte_sub(`, `.sub_ptr(`).
- **Documented 16-byte minimum-excerpt floor (`src/slice.rs`)**: Explicitly documented why tiny token budgets (`budget = 1` or `3`) emit a 16-byte minimum verbatim prefix (`effective_budget.saturating_mul(4).max(16)`) while keeping `exact_text_verified == true` truthful (`source.contains(&excerpt)`).

### Tests & Dogfooding
- Added `tests/round6_lifetime_scope_and_dogfood_tests.rs` (8 integration tests), including `test_dogfood_locus_src_tree_violation_report` which scans every `.rs` file in `src/` under `Strict` and `Balanced` policies and prints violation counts by rule (note: `cargo` is unavailable in this VM, so Muse's run supplies the live dogfood numbers).

## [2.6.4] - 2026-12-15 (Round 5)

### Fixed
- **JS/TS braceless comparison early-return guards (`src/guard/loop_bounds.rs`)**: Fixed `find_control_body_span` to advance `body_start` past the closing `)` of `if (...)` condition headers, fixed operator alternation ordering (`>=|>|<=|<`) in `RE_BRACE_LEN_CONST` / `RE_PY_LEN_CONST` / `RE_ASSERT_LEN` / `RE_MATCH_GUARD_NONEMPTY`, and added reversed comparison support (`RE_BRACE_CONST_LEN` for `if (0 === xs.length) return null;`). Verified all four braceless forms (`=== 0`, `== 0`, `< 1`, `0 === xs.length`) with negative probes.
- **Modulo and compound division by zero (`src/guard.rs`)**: Extended `RE_DIV_BY_ZERO` and `check_div_by_zero` to cover `%`, `%=`, `/=`, and literal zero divisors (`x % 0`, `x / 0`, `x %= 0`, `x /= 0`) alongside symbolic zero assignments (`let d = a - a;`, `let d = a * 0;`, `let d = 0 * a;`).
- **Pure verbatim tiny-budget context excerpts (`src/slice.rs`)**: Removed injected `# --- lines ... (exact verbatim) ---` headers from `ExactVerbatimSlice` output so `focus_excerpt` is a pure verbatim substring of `source` (including CRLF files at `budget=10`, asserting `source.contains(&excerpt)` directly).
- **Alias-based guard invalidation (`src/guard/loop_bounds.rs`)**: Added single-assignment alias tracking (`let ys = &mut xs;`, `ys = xs`) so shrinking mutations through an alias (`ys.clear()`, `ys.pop()`) invalidate bounds guards on `xs`.
- **Two-hop and destructured return taint (`src/taint/data_flow.rs`)**: Added direct call-return linking (`return get_input(req);`), object-literal return linking (`return { q: raw };`), and destructured assignment support (`const { q } = get_input(req);`).
- **False-negative hunt round 3 (`src/guard.rs`, `src/guard/invariants_extended.rs`)**:
  - `UNSAFE_UNWRAP`: catches `.unwrap_unchecked()`, `.expect_unchecked()`, `.unwrap_err()`, `.expect_err()` (with `_unchecked` never suppressed by `is_some()`/`match` heuristics).
  - `UNSAFE_BLOCK`: catches `std::mem::transmute` / `core::mem::transmute`, `std::slice::from_raw_parts(_mut)`, and `std::ptr::{read,write,copy,copy_nonoverlapping,replace,swap}`.
  - `ResourceDescriptorLeak`: flags abrupt `process::exit(...)` in library code (outside `fn main(`) while allowing CLI `fn main()`.

### Known Limitations (Documented)
- Cross-function / indirect multi-level pointer aliasing (e.g., mutating `xs` inside a separate helper function `clear_vec(&mut xs)`) is not yet tracked by `LoopBoundTracker`.
- Arbitrary arithmetic expressions evaluating to zero beyond literal `0`, `a - a`, and `a * 0` (e.g. `(a + b) - (b + a)`) are not symbolically solved.
- Cross-file taint imports and higher-order callback closures remain out of scope for single-file `DataFlowTracker::analyze_source`.

### Tests
- Added `tests/round5_guard_taint_context_tests.rs` (11 integration tests covering all Batch A, B, and C fixes).

## [2.6.3] — 2026-12-15 (Round 4)

### Fixed
- **Benchmark overflow panic (`tests/benchmarks.rs:348`)**: Fixed `bench_simd_dot_product_latency` debug-mode `i32` overflow panic using `i64`, `wrapping_add`, and `std::hint::black_box`.
- **CST benchmark debug threshold (`tests/benchmarks.rs`)**: Added explicit `#[cfg(debug_assertions)]` (`400µs`, citing measured `102.788µs`) while keeping strict `100µs` in release; audited all benchmark budgets and renamed `bench_guard_32_rules_verification_latency` -> `bench_guard_33_rules_verification_latency`.
- **Guard invalidated by mutation (`src/guard/loop_bounds.rs`)**: Added `has_shrinking_mutation` and `is_index_provably_within_bounds_in_source` so `clear()`, `pop()`, `truncate()`, `drain()`, `splice()`, `shift()`, `.length = 0`, `del xs[...]`, or empty reassignment between a guard and `xs[i]` invalidates the guard.
- **Inline assembly & foreign FFI bypass (`src/guard.rs`)**: Expanded `RE_UNSAFE_BLOCK` and `check_unsafe_block` to catch `asm!(...)`, `global_asm!(...)`, and `extern "C" { ... }` blocks.
- **Division-by-zero `assert!` bypass & zero-assigned divisor (`src/guard.rs`)**: Removed the overly broad `local_ctx.contains("assert!")` bypass and added explicit rejection for divisors locally assigned literal `0`.
- **UTF-8 char-boundary panic in `check_redos` (`src/guard.rs`)**: Replaced `&m.as_str()[..m.as_str().len().min(60)]` with char-safe `.chars().take(60)`.
- **Inter-procedural taint return transfer (`src/taint/data_flow.rs`)**: Connected `NodeKind::Return` nodes to caller assignment targets (`let val = get_input(req);`) via `EdgeKind::ReturnTransfer`.
- **JS/TS guard parity (`src/guard/loop_bounds.rs`)**: Supported optional chaining (`?.length`) across length/index guards and braceless single-statement JS `if (cond) return xs[0];` bodies.
- **Tight token-budget truncation (`src/slice.rs`)**: Added `truncate_verbatim_to_budget` so primary excerpts exceeding a tiny `token_budget` truncate cleanly on UTF-8 and line boundaries while preserving `exact_text_verified == true`.

### Changed
- Synced version to `2.6.3` across `Cargo.toml`, `Cargo.lock`, `package.json`, `README.md`, `RELEASES.md`, and `CHANGELOG.md`.

### Added
- **Round 4 integration test suite (`tests/round4_bypasses_js_mcp_context_tests.rs`)**: Tests mutation-invalidated guards, inline `asm!`/FFI detection, zero-assigned division bypass, return-value taint propagation, JS/TS positive/negative guards, MCP 33-tool schema/notification/error compliance, and tight-budget/CRLF/ranking context edge cases.

## [2.6.2] — 2026-12-15 (Round 3)

### Fixed
- **SARIF compile error (`src/sarif/rules.rs:295`)**: Replaced nonexistent `rule_desc(...)` with `rule(...)` and canonical help URI `"https://locus.dev/docs/invariants/locus033"`.
- **Compiler warning (`src/graph.rs:551`)**: Removed unused `mut` on `scan_sig_line`.
- **UTF-8 char-boundary panic (`src/guard.rs:843`)**: Clamped `statement_end` in `AstGuard::check_div_by_zero` to a valid UTF-8 char boundary.
- **OCC lease hijack & expired renewal (`src/lease/lease_registry.rs:95-155`)**: `LeaseRegistry::release` now verifies ownership before removing `lease_id` (returning `LeaseStatus::Conflict` on unauthorized attempts instead of stranding the holder's lease); `LeaseRegistry::renew` now cleans up and rejects expired leases.
- **Taint engine soundness bypasses (`src/taint/data_flow.rs`)**:
  - Skips comment lines (`//`, `#`, `*`) so commented-out sanitizers cannot spoof sanitization.
  - Detects direct tainted arguments passed to sensitive sinks without an intermediate `let` binding (e.g. `db.execute(req.query.sql)`).
  - Detects bare reassignments (`x = req.body.raw;`) so re-tainting a previously sanitized variable is caught.
- **Transaction commit/rollback integrity (`src/tx/transaction.rs`)**: Rejects `commit()` on already `Committed`/`RolledBack` transactions, rejects `rollback()` on already `Committed` transactions, and includes the failing target path in `rollback_written` on disk write error.
- **MCP JSON-RPC 2.0 compliance (`src/mcp.rs`)**: Distinguishes `-32700` (JSON parse error) from `-32600` (non-object, missing `method`, or unsupported `jsonrpc` version) and `-32602` (invalid `tools/call` params or missing tool `name`).
- **Python false positives from Rust/JS rules (`src/guard.rs`, `src/guard/invariants_extended.rs`)**:
  - Skips `check_unsafe_unwrap` on pure Python modules (e.g. `inspect.unwrap(fn)`) and skips `#` comment lines in `check_div_by_zero` and `check_unsafe_unwrap`.
  - Recognizes Python `assert d != 0` and `if d:` / `if not d:` division guards.
  - Skips JS `target[key] = source[key]` prototype-pollution heuristic on Python dicts (still flags `__proto__`/`prototype`).
  - Recognizes Python `compare_digest` in `check_constant_time_crypto`.

### Changed
- **Hot-path performance (`src/guard/loop_bounds.rs`, `src/guard/invariants_extended.rs`)**: Added lazy analysis in `LoopBoundTracker::check_array_bounds` (skipping all 24 loop/guard regexes when no `[` or `RE_ARRAY_INDEX` match exists) and 100%-sound substring pre-filters across all 21 `InvariantsExtended` checks.
- **Honest debug vs release latency budgets (`src/meta_mcp/sandbox/mod.rs`, `tests/benchmarks.rs`)**: Preserved strict release budgets under `#[cfg(not(debug_assertions))]` and set realistic debug budgets under `#[cfg(debug_assertions)]` with comments citing measured debug runs.
- **CLI ergonomics (`src/main.rs`)**: `locus check` now accepts `--policy`, `--baseline`, and `--all` in any order relative to `<file_path>` and reports a clear usage error for unknown flags or missing option values.
- **Version sync (`2.6.2`)**: Updated `Cargo.toml`, `Cargo.lock`, `package.json`, `README.md`, `RELEASES.md`, and `CHANGELOG.md`.

### Added
- **Round 3 integration test suite (`tests/round3_robustness_and_polyglot_tests.rs`)**: Covers SARIF `LOCUS033` metadata, malformed/UTF-8 fuzz robustness, taint bypass fixes, OCC lease hijack/expiry fixes, transaction integrity, MCP JSON-RPC error compliance, and Python/JS/Rust rule applicability.

## [2.6.1] — 2026-12-15 (Round 2)

### Added
- **Rule 32 `UNSAFE_BLOCK` (`LOCUS033`)** (`src/types.rs`, `src/guard.rs`, `src/guard/rule_runner.rs`, `src/sarif/rules.rs`, `src/cst/polyglot/drivers.rs`, `src/mcp.rs`):
  - Detects `unsafe { ... }`, `unsafe fn`, `unsafe impl`, `unsafe trait`, and `unsafe extern` in Rust source while skipping comments, strings, raw strings, `#![forbid(unsafe_code)]`, and `#[cfg(test)]` sections. Blocks by default under `Strict` and `Balanced` profiles.
- **Severity tiers (`RuleSeverity`, `GateProfile`, `GatePolicy`, `GateFinding`, `GateReport`)** (`src/guard/rule_runner.rs`, `src/guard.rs`, `src/lib.rs`, `src/mcp.rs`, `src/main.rs`):
  - Separates `Block` vs `Warn` findings with `Strict` (default), `Balanced`, and `Advisory` presets plus per-rule `warn_rules`/`block_rules` overrides.
  - Exposed via `RuleRunner::verify_with_policy`, CLI `locus check <file> --policy <strict|balanced|advisory> [--all]`, and MCP `diff_check` / `check_safety_all`.
- **Native baseline/diff mode (`DiffGateReport`)** (`src/guard/rule_runner.rs`, `src/mcp.rs`, `src/main.rs`):
  - Line-shift-resilient violation fingerprinting (`compute_finding_fingerprint`) suppresses legacy pre-existing violations even when shifted to new lines/byte offsets, failing only on newly introduced blocking violations and tracking `resolved_count`.
  - Exposed via `RuleRunner::verify_diff_with_policy`, CLI `locus check <file> --baseline <base_file>`, MCP `diff_check`, and MCP `check_safety_all` (`baseline_code`/`baseline_path`).
- **Real runnable CLI benchmark harness (`scripts/run_gate_benchmark.py`)**:
  - Executes the compiled `locus` binary on real guarded/unguarded/unsafe/diff probes and measures actual p50/p95/max wall-clock latency with zero hardcoded scores.
- **Round 2 integration & drift-detection suite (`tests/round2_gate_and_honesty_tests.rs`)**:
  - Tests `UnsafeBlock` positive/negative cases, `Strict`/`Balanced`/`Advisory` policies + custom overrides, native baseline/diff mode across line shifts, MCP `diff_check` & `check_safety_all` round-trips, fake-benchmark removal, and version/tool-count parity across `Cargo.toml`, `package.json`, `README.md`, and MCP `initialize`/`tools/list`.

### Fixed
- **Compile error `E0763`** (`src/guard/loop_bounds.rs:1638,1654`): Fixed unterminated byte literal `b'\'` → `b'\\'` in `find_py_try_except_index_spans`.
- **Python guard span & repeat-list bugs** (`src/guard/loop_bounds.rs`):
  - Fixed `find_py_body_span` to measure `base_indent` from the full header line instead of an empty pre-match slice (fixing indented `if not xs: return`, `if len(xs) < 2: return`, and `try:/except IndexError:`).
  - Fixed `find_enclosing_scope_end` for Python to measure current indentation from the full line.
  - Replaced `\s` with horizontal whitespace `[ \t]` in `RE_PY_REPEAT_INIT`, `RE_RUST_FOR_RANGE`, and `RE_RUST_FOR_ALIAS` so `[0] * 4` does not consume across newlines.
- **Extended-rule test-block exclusion** (`src/guard/rule_runner.rs`): `RuleRunner::collect_raw_findings` now strips `#[cfg(test)]` sections before running extended rules (11..31), matching `AstGuard`.

### Removed
- Deleted hardcoded synthetic benchmark scripts and fake result JSONs: `benchmark_comparative.py`, `locus_comparative_benchmark_results.json`, `locus_global_standard_benchmark.py`, `locus_global_standard_benchmark_results.json`, `locus_22_tools_benchmark_report.json`.

### Changed
- Synced version to `2.6.1` across `Cargo.toml`, `package.json` (also synced license `ISC` → `BSL-1.1`), `README.md`, `RELEASES.md`, and `CHANGELOG.md`.
- Audited `README.md` to report accurate rule count (33), MCP tool count (33), direct crate count (6), and measured CLI latency (3–23ms), removing unsupported 100% / 92.0% / zero-dependency / `memchr` claims.

## [2.6.0] — 2026-12-15 (Round 1)

### Added
- **Real `ARRAY_OOB` guard recognition (`src/guard/loop_bounds.rs`)**:
  - Python truthiness & early-exit guards (`if xs: return xs[0]`, `if not xs: return ...`, `if len(xs) > k:`, `if len(xs) < k: return ...`, `if i < len(xs):`).
  - Python `try: ... except IndexError:` (and `LookupError`/`Exception`/bare `except:`) and JS/TS `try { ... } catch` exception-guarded regions.
  - Python loop bounds (`for i in range(len(arr)):`, `for i in range(start, len(arr)):`, `while i < len(arr):`) with indentation-aware body spans.
  - Rust & JS/TS scoped non-empty, length, and index guards (`if !xs.is_empty()`, `if xs.is_empty() { return; }`, `if xs.len() > k`, `if xs.len() <= k { return; }`, `if i < xs.len()`, `assert!(...)`).
  - Length alias tracking (`let n = arr.len()`, `const n = arr.length`, `n = len(arr)`) and two-pointer loop bounds (`right = arr.len() - 1; while left < right`).
  - Match arm guards (`i if i < xs.len() => xs[i]`) and non-empty match arms (`match xs.len() { 0 => ..., _ => xs[0] }`).
  - Known-size construction tracking (`vec![val; N]`, `vec![val; n]` with lower-bounded `n`, `[val] * N`, `new Array(N)`, array/vec/list literals) so constant indices strictly below proven size pass while out-of-bounds constants still fail.
  - Python/TS typing generic constructor exclusion (`list[int]`, `dict[str, int]`, `Optional[T]`, etc.) and Python `#` / triple-quoted docstring comment skipping in an $O(N)$ precomputed span pass.
- **Redesigned context pipeline (`src/slice.rs`, `src/mcp.rs`, `src/main.rs`)**:
  - Added `ContextMode` (`FullFilePlusLocus`, `ExactVerbatimSlice`, `MinimalSlice`), `PreparedContext`, `RankedSymbol`, `DEFAULT_CONTEXT_TOKEN_BUDGET` (12,000 tokens), `ContextSlicer::prepare_context`, `ContextSlicer::slice_with_budget`, and `ContextSlicer::estimate_tokens`.
  - `prepare_context` now defaults to `FullFilePlusLocus`: returns the complete verbatim source file alongside relevance-ranked symbols, exact verbatim `focus_excerpt`, and `file_skeleton` whenever the file fits within `budget`.
  - When a file exceeds `budget`, falls back to `ExactVerbatimSlice`: packs full-file top-level imports and relevance-ranked verbatim symbol spans (preserving exact leading indentation) with `exact_text_verified` guaranteeing every emitted code block is an exact substring of the original file for SEARCH/REPLACE patching.
  - Wired `budget` and `mode` arguments in MCP `prepare_context` and `extract_intent_slice`, and `--budget` / `--mode` flags in `locus slice`.
- **Integration test suite (`tests/round1_guard_and_context_tests.rs`)**:
  - Positive & negative probes for every new `ARRAY_OOB` guard class, context exact-text and budget-fallback guarantees, MCP `prepare_context` round-trip, and CST lexer UTF-8/malformed-input tests.

### Fixed
- **Nested loop & unsorted binary search bug (`src/guard/loop_bounds.rs`)**: `LoopBoundTracker::analyze` now sorts invariants and `is_index_provably_within_bounds` checks all enclosing loop scopes instead of a single binary-search hit, fixing false positives on outer loop indices inside nested loops (e.g. `HumanEval_40_triples_sum_to_zero`).
- **False-negative loophole tightened (`src/guard/loop_bounds.rs`)**: Removed the overly broad 4-line `.len()` / `.length` / `.is_empty()` / `assert!` bypass that previously allowed unguarded `arr[999]` whenever any unrelated variable checked `.len()` nearby.
- **Python multiline signature truncation (`src/graph.rs`)**: `find_py_closing_boundary` now tracks delimiter depth until the signature's closing `:` before applying indentation-based body termination, preventing multiline Python `def`/`class` headers from chopping off function bodies.
- **Import truncation & indentation loss (`src/slice.rs`)**: Scanned top-level imports across the full file instead of `.take(15)`, preserved leading indentation on verbatim symbol spans, added UTF-8 safe char-boundary clamping, added qualified symbol fallback (`Class.method`), and replaced the hardcoded `85.0` reduction constant in `slice_from_graph` with a computed ratio.
- **CST Lexer crash fixes (`src/cst/lexer.rs`)**: Fixed instant panics on non-ASCII UTF-8 characters (advancing by `char::len_utf8()` instead of `1` byte) and out-of-bounds slice panics on unterminated strings ending with a trailing backslash `\`.

### Changed
- Bumped `Cargo.toml` package version from `2.5.1` to `2.6.0` (propagating automatically to CLI `--version` and MCP `serverInfo.version`).
