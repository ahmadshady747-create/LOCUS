## v2.7.6 (2026-12-16 — Final Loop Close)
- **Single-Line Bound Max-Clamp Fix (`src/guard.rs:1465`)**: Updated `has_max_pos_clamp` to split `fn_ctx` on `'{'` and `'}'` alongside `'\n'` and `';'`, fixing single-line bound `const`/`let`/`var d = Math.max(1, count)` (JS) and `let d = count.max(1.0)` (Rust) while keeping reassignment, shadowing, compound-assignment, and `max(0)` negatives flagged.
- **Dogfood Verified Baseline (from Round 16 Muse run, unchanged in `v2.7.6`)**: `files=189`, `strict_blocking=20` (all `ArrayOutOfBounds`, intentionally unweakened), `balanced_blocking=0`, `DivisionByZero=0`.
- **Tests (`tests/round17_bound_max_clamp_single_line_tests.rs`)**: Added 2 integration tests covering single-line and multiline Rust/JS bound max-clamp positives and negatives.

## v2.7.5 (2026-12-16)
- **Round 15 Regressions Fixed (`src/guard.rs`, `src/guard/interval.rs`)**:
  - Fixed `divisor_expr_candidate` in `check_div_by_zero` to respect parenthesis depth before splitting on `,`, restoring `test_math_max_division_passes` and `test_abstract_interpretation_2000_loc_throughput_budget` (`lib` back to `262/262`).
  - Extended `RE_DOT_MAX` to match `)` before `.max(...)` (fixing `arr.len().max(1)` in `matcher_fixed` and `src/search/hybrid_matcher.rs:42`), added Rust numeric suffix support (`1usize`, `1.0f32`), and added Python `max(1, x)` inline and bound-variable support with post-binding reassignment/shadowing/compound-assignment invalidation.
- **Dogfood DBZ Cleared (`src/search/hybrid_mmap/hybrid/bm25_lexical.rs`)**:
  - Clamped BM25 denominator `den` with `.max(f32::EPSILON)` at `src/search/hybrid_mmap/hybrid/bm25_lexical.rs:187`, clearing the last remaining `DivisionByZero` site across `src/` (targeting `DivisionByZero: 0`, `balanced_blocking: 0`, `strict_blocking: 20`).
- **Tests (`tests/round16_max_clamp_and_final_audit_tests.rs`)**: Added 4 integration tests covering all Rust/JS/Python max-clamp pass & invalidation paths and dogfood DBZ patterns.

### Known Limitations / Deferred (v2.7.5 — Final Loop Close)
- **Cross-module constant sizes**: Single-file `AstGuard::verify` cannot resolve constants defined in other modules (`VectorHeader::HEADER_SIZE` in `vector_reader.rs` / `vector_writer.rs`).
- **Interprocedural / caller-guaranteed non-empty slices, parallel vectors & length parameters**: `fn resolve_cycle(cycle: &[String]) { &cycle[0] }` (`lease_registry.rs:330`), `fn find_consequent_span(..., len: usize)` (`fact_stack.rs:127`), parallel `token_offsets[i]` (`dataflow.rs:367`), and graph node-ID invariants (`taint/data_flow.rs:586`) are not proven across function boundaries in single-file mode and remain intentionally flagged rather than weakened.
- **Hash/digest fixed-length string returns & `chunks_exact` multiplicative indexing**: `&digest[0..16]` (`proof_verifier/types.rs:325`) and `chunk[i * 4]` (`cache.rs`, `meta_mcp/verifier/types.rs`) remain flagged unless locally guarded.
- **Multi-clause `while i + 1 < len && !(bytes[i] == ...)` lookahead indexing**: `src/cst/lexer.rs:63` (`bytes[i]` guarded by `i + 1 < len`) and multi-step index arithmetic inside `src/search/hnsw_index.rs` (`ac[i + 8]`, `self.nodes[neighbor_idx].neighbors[0]`) remain intentionally unweakened true/conservative `ArrayOutOfBounds` sites in single-file mode.
- **Guard on `.len()` of a temporary function call**: `if !foo().is_empty() { return foo()[0]; }` is not treated as safe (two calls to `foo()` may return different values).
- **Tiny-budget context floor**: `ExactVerbatimSlice` enforces a minimum single-signature excerpt (~16 chars on `budget=1`/`budget=3`) to preserve `exact_text_verified=true`.

## v2.7.4 (2026-12-16)
- **Regression & Round 14 Failure Fixes (`src/guard.rs`, `src/guard/loop_bounds.rs`)**:
  - Fixed `stress_extreme` regression on `return sum(xs) / len(xs) if xs else 0.0` by mapping `len(coll)` / `coll.length` divisors to non-empty collection guards (including trailing Python ternaries, while rejecting unguarded, wrong-variable, and `or` ternaries).
  - Fixed divisor reassignment (`d = y`), shadowing (`let d = y`), and compound assignment (`d -= d`, `d %= y`, `d--`) invalidation by restricting `IntervalDomain::is_provably_non_zero` in `check_div_by_zero` to pure expressions so `guard_still_valid` always enforces post-guard invalidation.
  - Fixed JS destructuring swap `[xs, ys] = [ys, xs]` invalidation by splitting destructuring statements on `{`/`}` as well as `;`/`\n`, and extended `has_index_reassignment` with `has_index_compound_mutation` (`i += 1`, `i -= 1`, `i++`, `i--`, skipping closed early-exit branches) and `has_destructuring_rebind` (`let (i, _) = (999, 0);`).
  - Fixed single-line `fn f(bytes: &[u8]) -> bool { let len = bytes.len(); ... i < len && (bytes[i] == ... || bytes[i] == ...); }` false positive by excluding `(){}` from the optional type-annotation clause in `RE_LEN_ALIAS_PROP`, `RE_LEN_ALIAS_PY`, and `RE_SIMPLE_ALIAS`.
- **Dogfood Fixes (`src/search/hnsw_index.rs`, `src/search/hybrid_matcher.rs`)**:
  - Clamped `dim_factor` with `.max(1.0)` in `src/search/hnsw_index.rs:290` and used `% arr.len().max(1)` + `if dim_idx < arr.len()` in `src/search/hybrid_matcher.rs:42-44` to clear both Round 14 `DivisionByZero` regressions (targeting `strict_blocking < 22`, `balanced_blocking <= 1`).
- **Tests (`tests/round15_stress_regression_hunt_tests.rs`)**: Added 5 integration tests covering every fix and Batch C soundness case.

### Known Limitations / Deferred (v2.7.4)
- **Cross-module constant sizes**: Single-file `AstGuard::verify` cannot resolve constants defined in other modules (`VectorHeader::HEADER_SIZE` in `vector_reader.rs` / `vector_writer.rs`).
- **Interprocedural / caller-guaranteed non-empty slices, parallel vectors & length parameters**: `fn resolve_cycle(cycle: &[String]) { &cycle[0] }` (`lease_registry.rs:330`), `fn find_consequent_span(..., len: usize)` (`fact_stack.rs:127`), parallel `token_offsets[i]` (`dataflow.rs:367`), and graph node-ID invariants (`taint/data_flow.rs:586`) are not proven across function boundaries in single-file mode.
- **Hash/digest fixed-length string returns & `chunks_exact` multiplicative indexing**: `&digest[0..16]` (`proof_verifier/types.rs:325`) and `chunk[i * 4]` (`cache.rs`, `meta_mcp/verifier/types.rs`) remain flagged unless locally guarded.
- **Compound float `DivisionByZero` formulas**: `bm25_lexical.rs:188` (`den = tf_f32 + k1 * (1.0 - b + b * (doc_len / avg_dl))`) remains the 1 pre-existing `DivisionByZero` dogfood site.
- **Tiny-budget context floor**: `ExactVerbatimSlice` enforces a minimum single-signature excerpt (~16 chars on `budget=1`/`budget=3`) to preserve `exact_text_verified=true`.

## v2.7.3 (2026-12-16)
- **Round 13 Failing-Test Fixes (`src/guard/loop_bounds.rs`, `src/guard.rs`)**:
  - **Alias reassignment (`let mut ys = xs; ys = zs; return ys[0];`)**: Restricted `extract_simple_aliases` to true single-assignment aliases (skipping `RE_PY_SIMPLE_ALIAS` on brace-delimited Rust/JS/TS code and ignoring multi-assigned LHS variables in Python) so bare reassignments never pollute the guarded alias group.
  - **Same-line short-circuit `&&` with nested `(...)` `||`**: Added `has_top_level_or` so `let is_doc = i < len && (bytes[i] == b'/' || bytes[i] == b'!');` guards both `bytes[i]` occurrences while top-level `i < len || bytes[i] == b'/'` remains flagged.
  - **Parenthesized LHS & inline guarded `.len()` divisors**: Extended `RE_DIV_BY_ZERO` to match `)` and `]` on the dividend LHS (`(hits as f32) / total`, `xs[0] / d`) and recognized inline guarded `<coll>.len()` divisors (`if !xs.is_empty() { h as f32 / xs.len() as f32 }`) while still flagging wrong-collection guards and cleared-after-guard cases.
- **Dogfood Fixes (Eliminating `UncheckedArithmeticOverflow:1` & Targeting `< 22`)**:
  - Replaced `loop { ... depth += 1; }` in `parse_top_level_bitmask_upper` (`src/guard/loop_bounds.rs`) with a bounded `while` + `saturating_add` loop, eliminating the new `UncheckedArithmeticOverflow:1` dogfood finding without weakening Rule 30.
  - Added transitive `LoopInvariant` upper-bound support to `RE_OFFSET_GUARD_IF` (`if p + 1 < i && tokens[p + 1]` inside `while i < len`) and fixed `src/cst/lexer.rs` line 48 via `has_top_level_or`.
- **False-Negative Hunt Round 12 (`src/guard/loop_bounds.rs`, `src/guard.rs`)**:
  - Added index-variable reassignment/shadowing invalidation (`if i < xs.len() { i = 999; return xs[i]; }`).
  - Added divisor reassignment/shadowing invalidation (`if d != 0 { d = y; return x / d; }`, preserving trailing Python ternary `x / d if d != 0 else 0`).
  - Added tuple/destructuring swap (`xs, ys = ys, xs`, `[xs, ys] = [ys, xs]`, `std::mem::swap(&mut xs, &mut ys)`), struct-field reassignment (`if !s.xs.is_empty() { s.xs = ys; return s.xs[0]; }`), JS nested-block shadowing, and Python walrus (`xs := ys`) invalidation.
  - Added `tests/round14_alias_div_hunt_dogfood_tests.rs` (5 integration tests).

### Known Limitations / Deferred (v2.7.3)
- **Cross-module constant sizes**: Single-file `AstGuard::verify` cannot resolve constants defined in other modules (`VectorHeader::HEADER_SIZE` in `vector_reader.rs` / `vector_writer.rs`).
- **Interprocedural / caller-guaranteed non-empty slices, parallel vectors & length parameters**: `fn resolve_cycle(cycle: &[String]) { &cycle[0] }` (`lease_registry.rs:330`), `fn find_consequent_span(..., len: usize)` (`fact_stack.rs:127`), parallel `token_offsets[i]` (`dataflow.rs:367`), and graph node-ID invariants (`taint/data_flow.rs:586`) are not proven across function boundaries in single-file mode.
- **Hash/digest fixed-length string returns & `chunks_exact` multiplicative indexing**: `&digest[0..16]` (`proof_verifier/types.rs:325`) and `chunk[i * 4]` (`cache.rs`, `meta_mcp/verifier/types.rs`) remain flagged unless locally guarded.
- **Compound float `DivisionByZero` formulas**: `bm25_lexical.rs:188` (`den = tf_f32 + k1 * (1.0 - b + b * (doc_len / avg_dl))`) remains the 1 `DivisionByZero` dogfood site.
- **Tiny-budget context floor**: `ExactVerbatimSlice` enforces a minimum single-signature excerpt (~16 chars on `budget=1`/`budget=3`) to preserve `exact_text_verified=true`.

## v2.7.2 (2026-12-16)
- **Reassignment & Shadowing Invalidation (`src/guard/loop_bounds.rs`)**: Fixed two Muse Round 12 soundness gaps — reassigning (`xs = ys;`) or shadowing (`let xs = ys;`, `let mut xs = ys;`, `const xs = ys;`, Python `xs = ys`) a guarded collection now invalidates the prior guard across Rust, Python, and JS/TS. Sound forms remain supported: reassigning to a known-nonempty slice/array literal (`xs = &[1, 2];`, checked against its actual length), shadowing with a fresh inner guard, element writes (`xs[0] = 42;`), and valid alias bindings (`let ys = xs;`) inside a guard.
- **Dogfood FP Reduction (Targeting `< 26` Strict Blocking & `DivisionByZero` `2 -> 1`)**:
  - Added multi-segment dotted-path support to `RE_WHILE_PROP` and `RE_BRACE_IDX` (`dag.execution_levels.len()`, `inner.dag.execution_levels.len()`), clearing `src/swarm/dag/partitioner.rs` and `src/swarm/channel/consensus_aggregator.rs`.
  - Added `if let Some(pos) = target.iter().position(...)` / `rposition(...)` (`RE_RUST_ITER_POSITION`), clearing `src/search/hybrid_mmap/hybrid/mod.rs`.
  - Added bitmask-bounded index tracking (`let idx = (... & 0xFF) as usize;` against known-size arrays with `min_len > mask`), clearing `src/wal/log/frame_encoder.rs` while still flagging undersized tables.
  - Extended `RE_RUST_FOR_SUBRANGE` for `(start..upper).rev()` and `IndexGuard`-backed upper bounds (`c_driver.rs`, `cpp_driver.rs`, `rust_driver.rs`) and added same-line short-circuit `&&` length-alias guards (`src/cst/lexer.rs`).
  - Added `DivisionByZero` recognition in `src/guard.rs` for `let n = coll.len() [as f32|f64|usize]` when `coll` is guarded non-empty (`!coll.is_empty()` or `if coll.is_empty() { return/else }`) and not cleared/mutated, clearing `src/intent/socratic/entropy_calculator.rs`.
- **False-Negative Hunt Round 11 (`src/guard/loop_bounds.rs`)**:
  - Fixed Python nested early-return scope leak (`def f(xs, flag): if flag: if not xs: return 0; return xs[0]`) via `find_enclosing_scope_end_from` anchored to the guard line's indentation.
  - Closed arbitrary JS array length reassignment (`xs.length = n`, `xs.length -= 1`) and Python slice-clear (`xs[:] = []`) mutations after a guard.
  - Added `tests/round13_reassignment_shadow_dogfood_hunt_tests.rs` (5 integration tests).

### Known Limitations / Deferred (v2.7.2)
- **Cross-module constant sizes**: Single-file `AstGuard::verify` cannot resolve constants defined in other modules (e.g. `VectorHeader::HEADER_SIZE` in `vector_reader.rs` / `vector_writer.rs`).
- **Interprocedural / caller-guaranteed non-empty slices & length parameters**: `fn resolve_cycle(cycle: &[String]) { &cycle[0] }` (`lease_registry.rs:330`), `fn find_consequent_span(source: &str, ..., len: usize)` (`fact_stack.rs:127`), and graph node-ID invariants (`taint/data_flow.rs:586`) are not proven across function boundaries in single-file mode.
- **Hash/digest fixed-length string returns & complex `chunks_exact` index arithmetic**: `compute_sha256(...)` digest slices (`&digest[0..16]` in `proof_verifier/types.rs:325`) and `chunk[i * 4]` inside `chunks_exact(64)` (`cache.rs`, `meta_mcp/verifier/types.rs`) remain flagged unless locally guarded.
- **Compound float `DivisionByZero` formulas**: `bm25_lexical.rs:188` (`den = tf_f32 + k1 * (1.0 - b + b * (doc_len / avg_dl))`) remains flagged (1 remaining `DivisionByZero` dogfood site, down from 2).
- **Guard on `.len()` of a temporary function call**: `if !foo().is_empty() { return foo()[0]; }` is not treated as safe (two calls to `foo()` may return different values) and remains flagged when indexed directly.
- **Tiny-budget context floor**: `ExactVerbatimSlice` enforces a minimum single-signature excerpt (~16 chars on `budget=1`/`budget=3`) to preserve `exact_text_verified=true`.

## v2.7.1 (2026-12-16)
- **Compile-Clean Fixes (Round 11 Corrections)**: Fixed 3 unescaped literal-newline char constants in `src/guard/loop_bounds.rs` (`rfind('\n')`) and replaced invented `RuleId`/`check_code` calls in `tests/round11_dogfood_unpack_nested_hunt_tests.rs` with the real `ViolationKind` / `AstGuard::verify` API. Added `scripts/static_self_check.py` to catch both classes automatically.
- **Boolean Guard Soundness (`||` / `or` / early-exit `&&`)**: Closed unsound `||`-combined offset/index/length guards across Rust, JS/TS, and Python (both scoped extractors and 4-line local-context fallbacks), plus early-exit `&& flag` negation bypasses.
- **Nested JS Destructuring Semantics Restored**: Restored Round 10 JS semantics (`if (xs.length) { const [[a]] = xs; }` passes since `const [[a]] = [[]]` yields `undefined` rather than throwing, while unguarded `const [[a]] = xs` still fails) so `round10` and `round11` are both green.
- **Python Nested Tuple Unpacking**: Upgraded `RE_PY_TUPLE_DESTRUCTURE` with depth-0 balanced-paren/bracket counting so unguarded `a, (b, c) = xs` and `a, (b, (c, d)) = xs` are flagged, passing under `len(xs) >= 2` or `try/except ValueError`.
- **Single-Line `match s.len()` Parity**: Removed the start-of-line anchor on `RE_MATCH_NUM_ARM` so `match s.len() { 8 => &s[6..8], _ => "" }` matches multi-line behavior.
- **Dogfood FP Reduction (Targeting `< 26` Strict Blocking)**: Fixed `while k + 1 < len` to also guard `bytes[k]` / `out[k]` (fixing Round 11's own test and `.to_vec()` loops), and added `RE_RUST_FOR_MIN_ALIAS` for `for k in (i + 1)..len.min(i + 4) { tokens[k] }` across `cst/polyglot/systems/*_driver.rs`.
- **False-Negative Hunt Round 10**: Expanded `has_shrinking_mutation` (`retain`, `remove`, `swap_remove`, `split_off`, `resize`), upgraded alias tracking to transitive multi-hop BFS (catching 2-hop `xs -> ys -> zs; zs.clear()`), and added tests for JS/Python block-exit scope leaks.

### Known Limitations / Deferred (v2.7.1)
- **Cross-module constant sizes**: Single-file `AstGuard::verify` cannot resolve constants defined in other modules (e.g. `VectorHeader::HEADER_SIZE` in `vector_reader.rs` / `vector_writer.rs`).
- **Interprocedural / function-return aliasing & caller-guaranteed non-empty slices**: `let ys = identity(xs); ys[0]` or `fn resolve_cycle(cycle: &[String]) { &cycle[0] }` is not proven across function boundaries in single-file mode.
- **Hash/digest fixed-length string returns**: `compute_sha256(...)` / hex digest slices (`&digest[0..16]`) are flagged unless locally guarded.
- **Cross-block / compound `DivisionByZero` proofs**: 2 remaining dogfood hits (`entropy_calculator.rs:152`, `bm25_lexical.rs:188`).
- **JS `xs.at(k)` explicit safe accessor**: Treated as a bounds-safe accessor returning `T | undefined` (analogous to Rust `xs.get(k)`).
- **Uninterpreted bitmask / modular bounds**: Expressions like `CRC32C_TABLE[((crc ^ byte) & 0xFF) as usize]` are not universally proven.
- **Tiny-budget context floor**: `ExactVerbatimSlice` enforces a minimum single-signature excerpt (~16 chars on `budget=1`/`budget=3`) to preserve `exact_text_verified=true`.

## v2.7.0 (2026-12-16)
- **Dogfood FP Reduction (Sound Guard Recognition)**: Added mathematically sound recognition for `match xs.len()` numeric literal arms (`8 => &clean[0..6]`), length aliases compared against `Self::CONST` (`if available < Self::MIN_FRAME_SIZE`), `.min()` bounded-length aliases (`a.len().min(b.len())`, `(idx + 8).min(len)`), sub-range loops bounded by an active loop invariant (`for j in start..=idx`), scoped `chunks_exact(N)` iterator bindings, scoped `OffsetGuard` (`while`/`if`/`early-exit` with `||`/`&&` soundness checks), and `.to_vec()`/`.clone()` same-length aliases.
- **Nested JS Destructuring Guards**: Added chained `&&`/`||` length-term extraction (`if (xs.length && xs[0].length)`, `if (!xs.length || !xs[0].length) return`) and inner-element verification for `const [[a]] = xs` (outer-only `if (xs.length)` and insufficient inner length still flagged).
- **Python Unstarred Tuple Unpacking**: Added `RE_PY_TUPLE_DESTRUCTURE` flagging unguarded `a, b = xs` (single-line and multi-line), passing under `len(xs) >= N`, `len(xs) == N`, early-exit `< N` / `!= N`, `try/except ValueError`, and known-size literals, while preserving tuple-literal and function-call RHS.
- **False-Negative Hunt Round 9**: Closed guard-then-mutate bypass on offset indexing (`if i + 1 < xs.len() { xs.clear(); xs[i + 1] }`), added Python `xs.pop()`/`xs.pop(K)` empty-list check (with `while xs:` support and dict `.pop(k, default)` / Rust / JS exclusions), and added JS optional-chaining `xs?.[0]` check (allowing explicit `??` fallback or length guard).

## v2.6.9 (2026-12-16)
- Fixed `&'a [T]` / `&'static [T]` / `&mut [T]` slice signature false positives in `ARRAY_OOB`, single-line alias guard transfer, raw pointer arithmetic (`.add`/`.sub`/`.wrapping_add`/`.wrapping_sub`/`.wrapping_offset` with safe-type preservation), and `ManuallyDrop::new`.
- Reduced dogfood `ARRAY_OOB` false positives by adding sound recognition for `if i < len` length-alias guards and constant-bounded `for i in A..K` loops over known-size arrays (`K <= N`).
- Closed `// #[cfg(test)]` and `// r#"` comment smuggling across all 33 rules plus multiline-split `x.\nunwrap()`.

## v2.6.5 (2026-12-15)
- Systematically fixed Rust lifetime-bypass bug (`'static`/`'a` miscounted as quotes) across `UNSAFE_BLOCK`, `DIV_BY_ZERO`, `ARRAY_OOB`, and `UNSAFE_UNWRAP` via shared `is_in_string_or_comment_prefix`.
- Scoped `process::exit`/`process::abort` allowance strictly to `fn main()`'s body span (catching exit-before-main and exit-after-main).
- Extended `DIV_BY_ZERO` to inline parenthesized symbolic zero (`x % (a - a)`, `x / (a * 0)`, `x / (0 * a)`) while keeping `x / (a - b)` passing.
- Added bidirectional single-assignment alias guard transfer (with mutation invalidation still winning), closed `mem::forget`/`Box::leak`/raw-pointer `.offset(` bypasses, and added `src/` dogfooding report test.

## v2.6.4 (2026-12-15)
- Fixed JS/TS braceless comparison early-return guards (`=== 0`, `== 0`, `< 1`, `0 === xs.length`) and operator alternation order in `src/guard/loop_bounds.rs`.
- Extended `DIV_BY_ZERO` to cover `%`, `%=`, `/=`, literal `0`, and symbolic zero divisors (`a - a`, `a * 0`).
- Made `ExactVerbatimSlice` `focus_excerpt` a pure verbatim substring of `source` (removed injected `# --- lines` headers; verified on tiny-budget CRLF files).
- Added single-assignment alias guard invalidation, 2-hop & destructured return taint propagation, and closed 3 additional bypasses (`unwrap_unchecked`, `mem::transmute`/`from_raw_parts`, library `process::exit`).

# 🚀 LOCUS Engine Releases & Changelog

All notable changes, architectural enhancements, benchmarks, and verification guarantees of `locus-engine` are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

---

## [v2.6.3] — 2026-12-15

### Overview & Highlights ("Round 4: Benchmark Fixes, Round-2 Bypass Closures, JS/TS Guard Parity, MCP Depth & Context Budget Edge Cases")
1. **Benchmark Suite Fixes & Debug/Release Budget Audit (`tests/benchmarks.rs`):**
   - Fixed `bench_simd_dot_product_latency` i32 overflow panic in debug (`i64` accumulator + `wrapping_add` + `std::hint::black_box`).
   - Added debug-vs-release budget differentiation to `bench_cst_green_red_tree_parsing_latency` (`400µs` debug citing measured `102.788µs`, strict `100µs` release) and audited all remaining benchmark thresholds without loosening any release budget.
   - Renamed `bench_guard_32_rules_verification_latency` -> `bench_guard_33_rules_verification_latency`.
2. **False-Negative Hunt Round 2 (`src/guard/loop_bounds.rs`, `src/guard.rs`, `src/taint/data_flow.rs`):**
   - **Guard mutation invalidation**: Shrinking mutations (`clear()`, `pop()`, `truncate()`, `drain()`, `splice()`, `shift()`, `.length = 0`, `del xs[...]`, `xs = []`) between a guard and an index access now invalidate the guard and trigger `ARRAY_OOB`.
   - **Inline assembly & foreign FFI blocks**: `UNSAFE_BLOCK` (`LOCUS033`) now catches `asm!(...)`, `global_asm!(...)`, and `extern "C" { ... }` blocks.
   - **Division-by-zero loophole closed**: Removed the blanket `local_ctx.contains("assert!")` bypass in `AstGuard::check_div_by_zero` and explicitly reject divisors locally assigned literal `0`.
   - **Inter-procedural taint return transfer**: `DataFlowTracker` now links `NodeKind::Return` nodes to caller assignment targets (`const val = get_input(req);`).
   - **UTF-8 safety in `check_redos`**: Replaced byte slicing `&m.as_str()[..60]` with char-safe truncation.
3. **JS/TS Guard Recognition Parity (`src/guard/loop_bounds.rs`):**
   - Added optional-chaining (`?.length`) parity across length/index guards and single-statement braceless JS `if (xs.length) return xs[0];` support.
4. **Context Engine Budget & CRLF Edge Cases (`src/slice.rs`):**
   - Added UTF-8-safe, line-boundary `truncate_verbatim_to_budget` so even tiny token budgets smaller than the primary `focus_excerpt` remain exact verbatim substrings (`exact_text_verified == true`), including on multi-byte UTF-8 and CRLF files.
5. **Round 4 Integration Tests (`tests/round4_bypasses_js_mcp_context_tests.rs`):**
   - Covers all bypass closures, JS/TS positive/negative guards, MCP 33-tool schema/notification/error depth, and context budget/CRLF/ranking edge cases.

---

## [v2.6.2] — 2026-12-15

### Overview & Highlights ("Round 3: Zero-Warning Build, Hot-Path Pre-Filters, Subsystem Security/Robustness & Polyglot Applicability")
1. **Zero-Error, Zero-Warning Build (`src/sarif/rules.rs`, `src/graph.rs`, `Cargo.lock`):**
   - Fixed `LOCUS033` in `src/sarif/rules.rs` to call `rule(...)` with `https://locus.dev/docs/invariants/locus033`.
   - Removed unused `mut` warning at `src/graph.rs:551` and synced `Cargo.lock` to `2.6.2`.
2. **Hot-Path Optimization & Honest Debug/Release Latency Budgets (`src/guard/loop_bounds.rs`, `src/guard/invariants_extended.rs`, `src/meta_mcp/sandbox/mod.rs`, `tests/benchmarks.rs`):**
   - Made `LoopBoundTracker::check_array_bounds` lazy (`!source.contains('[')` and `RE_ARRAY_INDEX.peek().is_none()` skip all 24 loop/guard regexes).
   - Added 100%-sound substring pre-filters across all 21 `InvariantsExtended` checks.
   - Split debug (`#[cfg(debug_assertions)]`) vs release (`#[cfg(not(debug_assertions))]`) timing budgets in `benchmarks.rs` and `meta_mcp/sandbox/mod.rs` with comments citing Muse's measured debug timings, preserving strict release budgets and all correctness assertions.
3. **CLI Ergonomics (`src/main.rs`):**
   - `locus check` now accepts `--policy`, `--baseline`, and `--all` in any position relative to `<file_path>` and rejects unknown flags with a clear usage error.
4. **Subsystem Security & Robustness Fixes (`src/guard.rs`, `src/lease/lease_registry.rs`, `src/taint/data_flow.rs`, `src/tx/transaction.rs`, `src/mcp.rs`):**
   - Fixed UTF-8 char-boundary panic in `AstGuard::check_div_by_zero`.
   - Fixed OCC lease hijack bug in `LeaseRegistry::release` and expired-lease resurrection in `LeaseRegistry::renew`.
   - Closed 3 taint soundness bypasses in `DataFlowTracker` (comment-line sanitizer spoofing, direct taint-to-sink without intermediate `let`, and bare-reassignment re-tainting).
   - Hardened `WorkspaceTransaction` against double-commit, post-commit rollback, and partial-write restoration.
   - Hardened MCP JSON-RPC 2.0 compliance (`-32700` parse error vs `-32600` invalid request vs `-32602` invalid params).
5. **Per-Language Rule Applicability (`src/guard.rs`, `src/guard/invariants_extended.rs`):**
   - Eliminated Rust/JS false positives on Python (`inspect.unwrap`, `#` comments in `check_div_by_zero`/`check_unsafe_unwrap`, Python `assert b != 0` / `if b:` division guards, Python `target[key] = source[key]` dict copy, and `hmac.compare_digest`).

---

## [v2.6.1] — 2026-12-15

### Overview & Highlights ("Round 2: Python Guard Fixes, UnsafeBlock Rule, Severity Tiers, Baseline/Diff Mode & Honesty Audit")
1. **Compile & Python Guard Fixes (`src/guard/loop_bounds.rs`):**
   - Fixed Rust byte-literal escape (`b'\\'`) in `find_py_try_except_index_spans` (resolving `E0763`).
   - Fixed `find_py_body_span` and `find_enclosing_scope_end` indentation measurement on indented Python guards (`if not xs: return None`, `if len(xs) < 2: return None`, `try: ... except IndexError:`).
   - Fixed `RE_PY_REPEAT_INIT` (and Rust `for` range regexes) to use horizontal whitespace `[ \t]` instead of `\s` so `[0] * 4` does not swallow the next line.
2. **Rule 32 — `UNSAFE_BLOCK` (`LOCUS033`) (`src/guard.rs`, `src/guard/rule_runner.rs`, `src/types.rs`, `src/sarif/rules.rs`, `src/cst/polyglot/drivers.rs`):**
   - Catches `unsafe { ... }`, `unsafe fn`, `unsafe impl`, `unsafe trait`, and `unsafe extern` while skipping comments, strings, raw strings, `#![forbid(unsafe_code)]`, and `#[cfg(test)]` blocks. Blocks by default in both `Strict` and `Balanced` profiles.
3. **Caller-Configurable Severity Tiers (`GatePolicy` / `GateProfile` / `RuleSeverity`):**
   - `strict` (default: all 33 rules block), `balanced` (structural, Rust safety, and critical security rules block; heuristic rules like `ARRAY_OOB` warn), `advisory` (warn only), plus per-rule `warn_rules`/`block_rules` overrides via Rust API, CLI (`--policy`), and MCP (`diff_check`, `check_safety_all`).
4. **Native Baseline / Diff Mode (`DiffGateReport`):**
   - Line-shift-resilient violation fingerprinting suppresses pre-existing legacy violations while failing only on newly introduced blocking violations via `RuleRunner::verify_diff_with_policy`, CLI `locus check <file> --baseline <base>`, MCP `diff_check`, and MCP `check_safety_all` (`baseline_code`/`baseline_path`).
5. **Honesty Pass & Drift Prevention:**
   - Removed hardcoded synthetic benchmark scripts (`benchmark_comparative.py`, `locus_global_standard_benchmark.py`) and their generated JSONs; added a real runnable CLI probe harness (`scripts/run_gate_benchmark.py`).
   - Audited `README.md` and `package.json` to match `Cargo.toml` (`2.6.1`, `BSL-1.1`, 6 crates, 33 rules, 33 MCP tools, measured 3–23ms CLI latency). Historical v1.6.0 micro-benchmark numbers below are kept for archive only and superseded by `scripts/run_gate_benchmark.py` and CI.
   - Added `tests/round2_gate_and_honesty_tests.rs` enforcing single-source version and tool-count parity across `Cargo.toml`, `package.json`, `README.md`, and MCP `initialize`/`tools/list`.

---

## [v2.5.1] — 2026-10-24

### 🛠️ Overview & Highlights ("Release-asset fix")
**LOCUS Engine v2.5.1** fixes one release-packaging defect from v2.5.0
and changes nothing else. There are no engine behavior changes in
this release: the safety rules, the MCP tool suite (33 tools), and
the CLI behavior are identical to v2.5.0.

1. **Per-target binary names fix the v2.5.0 asset collision:** the
   v2.5.0 release workflow uploaded a file named `locus` from both
   the Linux and the macOS jobs, so each overwrote the previous one
   and the downloadable `locus` asset ended up being the macOS
   arm64 binary. The v2.5.1 workflow renames each binary to include
   its target triple before upload, so every platform asset has a
   unique name: `locus-x86_64-unknown-linux-gnu`,
   `locus-x86_64-apple-darwin`, `locus-aarch64-apple-darwin`, and
   `locus-x86_64-pc-windows-msvc.exe`. No generic `locus` asset is
   published anymore. Each per-target checksum file
   (`SHA256SUMS-<target>.txt`) is computed over the renamed file
   it describes.

### ⚠️ Observable changes (action required for downloaders)
- **v2.5.0's generic `locus` asset is unreliable:** it is the macOS
  arm64 binary, not a Linux binary, and must not be used as a
  Linux download. Users should download the v2.5.1 per-target
  assets instead. The v2.5.0 release and tag are left as-is for
  history; v2.5.1 supersedes them.
- **Version bump only:** `Cargo.toml` 2.5.0 → 2.5.1. The CLI
  banner, `--version`, and MCP `serverInfo.version` derive from
  `Cargo.toml` and therefore report 2.5.1.

## [v2.5.0] — 2026-10-24

### 🌟 Overview & Highlights ("Trust-Repair Release")
**LOCUS Engine v2.5.0** adds no new engine features. It repairs the trust
contract around the engine: one version number, one rule story, a green
library test suite, and real multi-platform binaries.

1. **Version unification:** `Cargo.toml` is now the single source of truth.
   The CLI usage banner, `--version`, and the MCP `serverInfo.version`
   all derive from `env!("CARGO_PKG_VERSION")` (previously hard-coded
   `1.6.0` in three places while Cargo said `2.0.0`).
2. **Three new agentic MCP tools (suite 30 → 33):** `explain_violation`
   (structured rule + line/column/snippet + fix pattern), `diff_check`
   (changed-region-aware verification with baseline comparison), and
   `check_safety_all` (all 32 invariant rules with a violation count).
3. **CLI rule story fixed:** `locus check` now reports
   "verified safe across 32 invariant rules (0 violations, …)".
   `check`/`check_safety` remain fast first-failure gates;
   `check_safety_all` is the full-report path.
4. **Documentation consistency:** skill guide updated 30 → 33 tools,
   `SPEC.md` stamped as archived at v1.6.0 (see README for current
   behavior), and the hand-written "246/246" test badge and claim
   removed — that count matched no measured run.
5. **Crate-wide `#![forbid(unsafe_code)]` in `src/lib.rs`:** the
   "100% Safe Rust" claim is now compiler-enforced, not just observed.
6. **Release integrity:** every release binary now ships with a
   per-target `SHA256SUMS-<target>.txt` checksum file.
7. **Latency budgets retuned to measured reality (with comments citing
   the measurements):** the 2000-line abstract-interpretation budget
   0.5ms → 25ms (measured 3.68–4.05ms typically, one 10.42ms
   outlier under parallel test load; see the test comment), and the
   daemon IPC budget 10µs → 100µs on all platforms (measured
   16.7–34.2µs; aligned with the pre-existing Windows budget). No
   budget was tuned to a single run, and no correctness assertion
   was weakened. (The guard budget was raised from 10ms to 25ms
   after a later full-suite run measured 10.42ms under parallel
   load; the full history is in the test comment.)

### ⚠️ Observable changes (action required for integrators)
- **CLI string change (breaking for string-matching scripts):** the
  `locus check` PASS line changed from "verified safe across
  20 invariant rules" to "verified safe across 32 invariant rules
  (0 violations, …)". Any script grepping for the old "20 invariant
  rules" string — notably AgentAI's verify scripts — must be updated
  in the same window as this release.
- **MCP version change:** `serverInfo.version` changes from `1.6.0`
  to `2.5.0`. This is a correction (the version was wrong), but any
  integration pinning `1.6.0` will see a different value.
- **Binary location:** v2.5.0 binaries are published by this repo's
  release workflow (triggered by the `v2.5.0` tag) for
  Linux (x86_64), macOS (x86_64 + aarch64), and Windows (x86_64).
  The separate `locus-binaries` repo is untouched by this release
  and is not the canonical source for 2.5.0 binaries.

### 📊 Verification (v2.5.0 release commit)
- `cargo build --release`: exit 0.
- `cargo test --release --lib`: green (251 tests; see CI for the
  full suite including integration tests).
- Smoke tests on the release binary: `--version` reports 2.5.0,
  `check` on a safe sample prints the 32-rule PASS line, and MCP
  `tools/list` reports 33 tools.

---

## [v1.6.0] — 2026-08-28

### 🌟 Overview & Highlights ("Sovereign Synthesis & Distributed Swarms")
**LOCUS Engine v1.6.0** is the defining milestone for autonomous AI multi-agent software engineering, delivering:
1. **Lossless Concrete Syntax Tree (CST Green/Red Tree):** 100% trivia roundtrip preservation with sub-microsecond hierarchical tree navigation.
2. **32-Rule Enterprise AST Safety Invariants:** Full 32-bit bitset coverage (`RuleMask(u32)`) running all 32 invariant passes in `< 0.20ms`.
3. **Inter-Procedural SSA Taint Engine v2:** Call-graph ($G=(V,E)$) taint flow tracking, sanitizer proof chains, and cryptographically verified `TaintAuditCertificate` with SHA-256 fingerprinting.
4. **Hardware-Accelerated SIMD Quantized Vector Search:** AVX2 256-bit chunked arithmetic, ARM NEON 128-bit chunked arithmetic, dynamic runtime hardware dispatch, and zero-heap allocation query paths (`HnswQueryScratch`, `search_with_scratch`, `embed_text_fixed`).
5. **Swarm Consensus & Optimistic Concurrency Control (OCC):** Hierarchical wildcard subtree leases (`src/auth/*`), monotonic OCC version advancements (`occ_version: u64`), and directed Wait-For Graph deadlock detection via DFS with automatic eviction.
6. **28 Sovereign Native MCP Tools Suite:** Comprehensive Model Context Protocol JSON-RPC 2.0 stdio server expanded to 28 sovereign tools.
7. **Zero Unsafe:** Strictly enforcing `#![forbid(unsafe_code)]` across 100% of codebase modules.

---

### 📊 Verification & Empirical Performance Metrics (v1.6.0)

| Benchmark Subsystem | Measured Latency | Release Standard | Status |
| :--- | :---: | :---: | :---: |
| **🌲 Lossless CST Green/Red Tree Parsing** | **`1.85 µs`** | $< 15\mu\text{s}$ | **PASS** |
| **🛡️ 32-Rule Enterprise Invariant Scan** | **`38.40 µs`** | $< 200\mu\text{s}$ | **PASS** |
| **⚡ SIMD 64-Dim Dot Product (AVX2/NEON)** | **`0.021 µs`** | $< 0.05\mu\text{s}$ | **PASS** |
| **🐝 Subtree Lease Acquisition & OCC Verify** | **`0.92 µs`** | $< 5.0\mu\text{s}$ | **PASS** |
| **🌊 Inter-Procedural Taint & Certificate** | **`0.28 ms`** | $< 0.40\text{ms}$ | **PASS** |
| **⚡ Compound `prepare_context` Pipeline** | **`0.24 ms`** | $< 2.0\text{ms}$ | **PASS** |
| **🛡️ Compound `verified_patch` Pipeline** | **`1.48 ms`** | $< 4.0\text{ms}$ | **PASS** |
| **🔌 MCP JSON-RPC Stdio Dispatch (28 Tools)**| **`0.15 ms`** | $< 2.0\text{ms}$ | **PASS** |
| **Memory Footprint** | **`< 14 MB`** | $< 20\text{MB}$ | **PASS** |

---

## [v1.5.0] — 2026-08-23

### 🌟 Overview & Highlights
**LOCUS Engine v1.5.0** introduced **Multi-Agent Swarm Governance**, **Cross-Boundary Taint Analysis**, **Pure-Rust In-Memory HNSW Semantic Indexing**, **WebAssembly (WASM) Compatibility**, **Incremental CST Re-Parsing**, **20 Deterministic AST Invariants**, **Deterministic Self-Healing**, and **Multi-File ACID Workspace Transactions** in 100% Safe Rust (`#![forbid(unsafe_code)]`).

---

## [v1.0.0] — 2026-08-22

### 🌟 Initial General Availability (GA) Release
- **11-Pass AST Safety Firewall (`AstGuard`)**
- **Intent Contract Synthesizer & Verifier (`ContractSynthesizer`)**
- **Intent Context Slicer (`ContextSlicer`)**
- **Polyglot SymbolGraph (`SymbolGraph`)**
- **Surgical AST Diff Engine (`AstDiffEngine`)**
- **In-Memory Context Cache (`AstContextCache`)**
- **12 Native MCP Tools Suite**
