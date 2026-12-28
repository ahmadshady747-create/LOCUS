//! Round 13 (v2.7.2) regression tests:
//! - Reassignment & shadowing invalidation across Rust, Python, JS/TS (sound & unsound forms)
//! - Dogfood FP reduction patterns (dotted-path guards, `iter().position()`, bitmask-bounded static arrays,
//!   reversed sub-range loops under `IndexGuard`, same-line short-circuit `&&`, and non-empty `.len()` divisors)
//! - Hunt Round 11 soundness fixes (Python nested early-return scope leak, JS `xs.length = n`, Python slice clear, `.get(i).unwrap()`)

use locus_engine::guard::AstGuard;
use locus_engine::types::ViolationKind;

#[test]
fn test_round13_reassignment_invalidation_rust_py_js() {
    // Muse Probe 1 (Rust reassignment invalidates prior !is_empty() guard)
    let rust_reassign = r#"
pub fn f(mut xs: &[i32], ys: &[i32]) -> i32 {
    if !xs.is_empty() {
        xs = ys;
        return xs[0];
    }
    0
}
"#;
    assert_eq!(
        AstGuard::verify(rust_reassign).violation,
        Some(ViolationKind::ArrayOutOfBounds),
        "Rust reassignment must invalidate prior !is_empty() guard"
    );

    // Python reassignment invalidates prior truthiness guard
    let py_reassign =
        "def f(xs, ys):\n    if xs:\n        xs = ys\n        return xs[0]\n    return 0\n";
    assert_eq!(
        AstGuard::verify(py_reassign).violation,
        Some(ViolationKind::ArrayOutOfBounds),
        "Python reassignment must invalidate prior guard"
    );

    // JS reassignment invalidates prior length guard
    let js_reassign =
        "function f(xs, ys) { if (xs.length > 0) { xs = ys; return xs[0]; } return 0; }";
    assert_eq!(
        AstGuard::verify(js_reassign).violation,
        Some(ViolationKind::ArrayOutOfBounds),
        "JS reassignment must invalidate prior length guard"
    );

    // Sound: reassign to known-nonempty literal with in-bounds index
    let rust_reassign_nonempty = r#"
pub fn f(mut xs: &[i32]) -> i32 {
    if !xs.is_empty() {
        xs = &[1, 2];
        return xs[0];
    }
    0
}
"#;
    assert_eq!(
        AstGuard::verify(rust_reassign_nonempty).violation,
        None,
        "Reassigning to known-nonempty slice literal with in-bounds index should pass"
    );

    // Unsound: reassign to known-nonempty literal but OOB index
    let rust_reassign_nonempty_oob = r#"
pub fn f(mut xs: &[i32]) -> i32 {
    if !xs.is_empty() {
        xs = &[1, 2];
        return xs[5];
    }
    0
}
"#;
    assert_eq!(
        AstGuard::verify(rust_reassign_nonempty_oob).violation,
        Some(ViolationKind::ArrayOutOfBounds),
        "Reassigning to 2-element literal and indexing [5] must be flagged"
    );

    // Sound: reassign BEFORE guard
    let rust_reassign_before = r#"
pub fn f(mut xs: &[i32], ys: &[i32]) -> i32 {
    xs = ys;
    if !xs.is_empty() {
        return xs[0];
    }
    0
}
"#;
    assert_eq!(
        AstGuard::verify(rust_reassign_before).violation,
        None,
        "Reassignment before guard must still pass"
    );

    // Sound: element mutation does NOT reassign the slice binding
    let rust_elem_write = r#"
pub fn f(xs: &mut [i32]) -> i32 {
    if !xs.is_empty() {
        xs[0] = 42;
        return xs[0];
    }
    0
}
"#;
    assert_eq!(
        AstGuard::verify(rust_elem_write).violation,
        None,
        "Element write xs[0] = 42 must not invalidate !xs.is_empty()"
    );
}

#[test]
fn test_round13_shadowing_invalidation_rust_js() {
    // Muse Probe 2 (Rust shadowing invalidates prior !is_empty() guard)
    let rust_shadow = r#"
pub fn f(xs: &[i32], ys: &[i32]) -> i32 {
    if !xs.is_empty() {
        let xs = ys;
        return xs[0];
    }
    0
}
"#;
    assert_eq!(
        AstGuard::verify(rust_shadow).violation,
        Some(ViolationKind::ArrayOutOfBounds),
        "Rust `let xs = ys;` shadowing must invalidate prior guard"
    );

    // Rust `let mut xs = ys;` shadowing
    let rust_shadow_mut = r#"
pub fn f(xs: &[i32], ys: &[i32]) -> i32 {
    if !xs.is_empty() {
        let mut xs = ys;
        return xs[0];
    }
    0
}
"#;
    assert_eq!(
        AstGuard::verify(rust_shadow_mut).violation,
        Some(ViolationKind::ArrayOutOfBounds),
        "Rust `let mut xs = ys;` shadowing must invalidate prior guard"
    );

    // JS `const xs = ys;` shadowing
    let js_shadow =
        "function f(xs, ys) { if (xs.length > 0) { const xs = ys; return xs[0]; } return 0; }";
    assert_eq!(
        AstGuard::verify(js_shadow).violation,
        Some(ViolationKind::ArrayOutOfBounds),
        "JS `const xs = ys;` shadowing must invalidate prior guard"
    );

    // Sound: shadow with its own fresh guard
    let rust_shadow_reguarded = r#"
pub fn f(xs: &[i32], ys: &[i32]) -> i32 {
    if !xs.is_empty() {
        let xs = ys;
        if !xs.is_empty() {
            return xs[0];
        }
    }
    0
}
"#;
    assert_eq!(
        AstGuard::verify(rust_shadow_reguarded).violation,
        None,
        "Shadowed variable with its own fresh guard should pass"
    );

    // Sound: valid alias created from guarded variable
    let rust_valid_alias = r#"
pub fn f(xs: &[i32]) -> i32 {
    if !xs.is_empty() {
        let ys = xs;
        return ys[0];
    }
    0
}
"#;
    assert_eq!(
        AstGuard::verify(rust_valid_alias).violation,
        None,
        "Alias `let ys = xs;` inside `!xs.is_empty()` should still pass"
    );

    // Unsound: alias later reassigned to unguarded variable
    let rust_alias_reassigned = r#"
pub fn f(xs: &[i32], zs: &[i32]) -> i32 {
    if !xs.is_empty() {
        let mut ys = xs;
        ys = zs;
        return ys[0];
    }
    0
}
"#;
    assert_eq!(
        AstGuard::verify(rust_alias_reassigned).violation,
        Some(ViolationKind::ArrayOutOfBounds),
        "Alias reassigned to unguarded `zs` must be flagged"
    );
}

#[test]
fn test_round13_dogfood_fp_reduction_sound_patterns() {
    // 1. Dotted field path in while-loop (`src/swarm/dag/partitioner.rs`)
    let dotted_while_ok = r#"
fn f(dag: &Dag) {
    let mut level_idx = 0;
    while level_idx < dag.execution_levels.len() {
        let _cur = dag.execution_levels[level_idx].clone();
        level_idx += 1;
    }
}
"#;
    assert_eq!(AstGuard::verify(dotted_while_ok).violation, None);

    // 2. Dotted field path in if-guard (`src/swarm/channel/consensus_aggregator.rs`)
    let dotted_if_ok = r#"
fn f(inner: &Inner, current_lvl: usize) {
    if current_lvl < inner.dag.execution_levels.len() {
        let _tasks = &inner.dag.execution_levels[current_lvl];
    }
}
"#;
    assert_eq!(AstGuard::verify(dotted_if_ok).violation, None);

    let dotted_if_wrong_var = r#"
fn f(inner: &Inner, current_lvl: usize, other_lvl: usize) {
    if current_lvl < inner.dag.execution_levels.len() {
        let _tasks = &inner.dag.execution_levels[other_lvl];
    }
}
"#;
    assert_eq!(
        AstGuard::verify(dotted_if_wrong_var).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // 3. `if let Some(pos) = vec.iter().position(...)` (`src/search/hybrid_mmap/hybrid/mod.rs`)
    let iter_pos_ok = r#"
fn f(vec_lock: &mut Vec<i32>, target: i32) {
    if let Some(pos) = vec_lock.iter().position(|r| *r == target) {
        vec_lock[pos] = target;
    }
}
"#;
    assert_eq!(AstGuard::verify(iter_pos_ok).violation, None);

    let iter_pos_wrong_target = r#"
fn f(vec_lock: &Vec<i32>, other: &mut Vec<i32>, target: i32) {
    if let Some(pos) = vec_lock.iter().position(|r| *r == target) {
        other[pos] = target;
    }
}
"#;
    assert_eq!(
        AstGuard::verify(iter_pos_wrong_target).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // 4. Bitmask-bounded index on known-size static array (`src/wal/log/frame_encoder.rs`)
    let bitmask_ok = r#"
static CRC32C_TABLE: [u32; 256] = [0; 256];
fn crc32c(byte: u8, crc: u32) -> u32 {
    let idx = ((crc ^ (byte as u32)) & 0xFF) as usize;
    (crc >> 8) ^ CRC32C_TABLE[idx]
}
"#;
    assert_eq!(AstGuard::verify(bitmask_ok).violation, None);

    let bitmask_too_small = r#"
static SMALL_TABLE: [u32; 16] = [0; 16];
fn bad(byte: u8, crc: u32) -> u32 {
    let idx = ((crc ^ (byte as u32)) & 0xFF) as usize;
    SMALL_TABLE[idx]
}
"#;
    assert_eq!(
        AstGuard::verify(bitmask_too_small).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // 5. Reversed sub-range loop under IndexGuard (`c_driver.rs` / `cpp_driver.rs`)
    let rev_subrange_ok = r#"
fn f(tokens: &[u8], i: usize, paren_idx: usize) -> u8 {
    let len = tokens.len();
    if paren_idx < len {
        for k in (i..paren_idx).rev() {
            return tokens[k];
        }
    }
    0
}
"#;
    assert_eq!(AstGuard::verify(rev_subrange_ok).violation, None);

    // 6. Same-line short-circuit `&&` guard with length alias (`src/cst/lexer.rs`)
    let short_circuit_ok = r#"
fn f(bytes: &[u8], i: usize) -> bool {
    let len = bytes.len();
    let is_doc = i < len && (bytes[i] == b'/' || bytes[i] == b'!');
    is_doc
}
"#;
    assert_eq!(AstGuard::verify(short_circuit_ok).violation, None);
}

#[test]
fn test_round13_div_by_zero_nonempty_len_divisor() {
    // Sound: early-return `!is_empty()` / `is_empty()` branch before `let total = xs.len() as f32;`
    let guarded_early = r#"
pub fn ratio(xs: &[i32], hits: usize) -> f32 {
    if xs.is_empty() {
        return 0.0;
    }
    let total = xs.len() as f32;
    (hits as f32) / total
}
"#;
    assert_eq!(AstGuard::verify(guarded_early).violation, None);

    // Sound: `if xs.is_empty() { ... } else { ... / total }` (`entropy_calculator.rs` pattern)
    let guarded_else = r#"
pub fn entropy(extracted_identifiers: &[String], missing: usize) -> f32 {
    if extracted_identifiers.is_empty() {
        0.95
    } else {
        let total_idents = extracted_identifiers.len() as f32;
        (missing as f32) / total_idents
    }
}
"#;
    assert_eq!(AstGuard::verify(guarded_else).violation, None);

    // Unsound: no non-empty guard on collection
    let unguarded = r#"
pub fn bad_ratio(xs: &[i32], hits: usize) -> f32 {
    let total = xs.len() as f32;
    (hits as f32) / total
}
"#;
    assert_eq!(
        AstGuard::verify(unguarded).violation,
        Some(ViolationKind::DivisionByZero)
    );

    // Unsound: collection cleared after guard
    let mutated = r#"
pub fn bad_cleared(xs: &mut Vec<i32>, hits: usize) -> f32 {
    if !xs.is_empty() {
        xs.clear();
        let total = xs.len() as f32;
        return (hits as f32) / total;
    }
    0.0
}
"#;
    assert_eq!(
        AstGuard::verify(mutated).violation,
        Some(ViolationKind::DivisionByZero)
    );
}

#[test]
fn test_round13_hunt_nested_py_early_return_and_js_py_mutations() {
    // Hunt 1: Python early-return inside nested `if flag:` must NOT guard outer scope
    let py_nested_leak = "def f(xs, flag):\n    if flag:\n        if not xs:\n            return 0\n    return xs[0]\n";
    assert_eq!(
        AstGuard::verify(py_nested_leak).violation,
        Some(ViolationKind::ArrayOutOfBounds),
        "Python early-return inside nested `if flag:` must not leak to outer return"
    );

    // Sound: Python early-return used inside the SAME nested block
    let py_nested_safe = "def f(xs, flag):\n    if flag:\n        if not xs:\n            return 0\n        return xs[0]\n    return 0\n";
    assert_eq!(
        AstGuard::verify(py_nested_safe).violation,
        None,
        "Python early-return inside same nested block should pass"
    );

    // Hunt 2: JS arbitrary array length reassignment (`xs.length = n`)
    let js_len_reassign =
        "function f(xs, n) { if (xs.length > 0) { xs.length = n; return xs[0]; } return 0; }";
    assert_eq!(
        AstGuard::verify(js_len_reassign).violation,
        Some(ViolationKind::ArrayOutOfBounds),
        "JS `xs.length = n` must invalidate prior length guard"
    );

    // Hunt 3: Python `del xs[0]`, `xs.clear()`, `xs[:] = []` after guard
    let py_del = "def f(xs):\n    if xs:\n        del xs[0]\n        return xs[0]\n    return 0\n";
    assert_eq!(
        AstGuard::verify(py_del).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );
    let py_slice_clear =
        "def f(xs):\n    if xs:\n        xs[:] = []\n        return xs[0]\n    return 0\n";
    assert_eq!(
        AstGuard::verify(py_slice_clear).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // Hunt 4: `.get(i).unwrap()` chain still caught as UnsafeUnwrap
    let rust_get_unwrap = "pub fn f(xs: &[i32], i: usize) -> i32 { *xs.get(i).unwrap() }";
    assert_eq!(
        AstGuard::verify(rust_get_unwrap).violation,
        Some(ViolationKind::UnsafeUnwrap)
    );
}
