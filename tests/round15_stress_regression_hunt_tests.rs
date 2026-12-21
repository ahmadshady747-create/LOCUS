use locus_engine::guard::AstGuard;
use locus_engine::types::ViolationKind;

#[test]
fn test_round15_python_ternary_and_len_divisor_regression() {
    // Exact stress_extreme.rs sample (must pass — Round 14 regression fix)
    let stress_py =
        "def compute_mean(xs: list) -> float:\n    return sum(xs) / len(xs) if xs else 0.0\n";
    assert_eq!(
        AstGuard::verify(stress_py).violation,
        None,
        "Exact stress_extreme compute_mean sample must pass"
    );

    // Python ternary with explicit len(xs) > 0
    let py_ternary_len = "def f(xs):\n    return sum(xs) / len(xs) if len(xs) > 0 else 0.0\n";
    assert_eq!(AstGuard::verify(py_ternary_len).violation, None);

    // Negative: unguarded len(xs) divisor
    let py_unguarded = "def f(xs):\n    return sum(xs) / len(xs)\n";
    assert_eq!(
        AstGuard::verify(py_unguarded).violation,
        Some(ViolationKind::DivisionByZero)
    );

    // Negative: wrong-variable ternary guard
    let py_wrong_var = "def f(xs, ys):\n    return sum(xs) / len(xs) if ys else 0.0\n";
    assert_eq!(
        AstGuard::verify(py_wrong_var).violation,
        Some(ViolationKind::DivisionByZero)
    );

    // Negative: unsound `or` in ternary guard
    let py_or_guard = "def f(xs, ys):\n    return sum(xs) / len(xs) if xs or ys else 0.0\n";
    assert_eq!(
        AstGuard::verify(py_or_guard).violation,
        Some(ViolationKind::DivisionByZero)
    );

    // JS ternary xs.length divisor (guarded passes, unguarded & wrong-var flag)
    let js_ok = "function f(xs, total) { return xs.length > 0 ? total / xs.length : 0; }";
    assert_eq!(AstGuard::verify(js_ok).violation, None);
    let js_unguarded = "function f(xs, total) { return total / xs.length; }";
    assert_eq!(
        AstGuard::verify(js_unguarded).violation,
        Some(ViolationKind::DivisionByZero)
    );
    let js_wrong = "function f(xs, ys, total) { return ys.length > 0 ? total / xs.length : 0; }";
    assert_eq!(
        AstGuard::verify(js_wrong).violation,
        Some(ViolationKind::DivisionByZero)
    );
}

#[test]
fn test_round15_divisor_reassignment_shadow_and_compound_invalidation() {
    // Single-line and multi-line divisor reassignment
    let single_reassign =
        "pub fn f(x: i32, mut d: i32, y: i32) -> i32 { if d != 0 { d = y; return x / d; } 0 }";
    assert_eq!(
        AstGuard::verify(single_reassign).violation,
        Some(ViolationKind::DivisionByZero)
    );
    let multi_reassign = r#"
pub fn f(x: i32, mut d: i32, y: i32) -> i32 {
    if d != 0 {
        d = y;
        return x / d;
    }
    0
}
"#;
    assert_eq!(
        AstGuard::verify(multi_reassign).violation,
        Some(ViolationKind::DivisionByZero)
    );

    // Single-line and multi-line divisor shadowing
    let single_shadow =
        "pub fn f(x: i32, d: i32, y: i32) -> i32 { if d != 0 { let d = y; return x / d; } 0 }";
    assert_eq!(
        AstGuard::verify(single_shadow).violation,
        Some(ViolationKind::DivisionByZero)
    );

    // Batch C: compound assignment on divisor after guard (`d -= d`, `d %= y`, JS `d--`)
    let div_sub_assign =
        "pub fn f(x: i32, mut d: i32) -> i32 { if d != 0 { d -= d; return x / d; } 0 }";
    assert_eq!(
        AstGuard::verify(div_sub_assign).violation,
        Some(ViolationKind::DivisionByZero)
    );
    let div_rem_assign =
        "pub fn f(x: i32, mut d: i32, y: i32) -> i32 { if d != 0 { d %= y; return x / d; } 0 }";
    assert_eq!(
        AstGuard::verify(div_rem_assign).violation,
        Some(ViolationKind::DivisionByZero)
    );
    let js_dec_assign = "function f(x, d) { if (d !== 0) { d--; return x / d; } return 0; }";
    assert_eq!(
        AstGuard::verify(js_dec_assign).violation,
        Some(ViolationKind::DivisionByZero)
    );

    // Sound guarded forms still pass
    let ok_rust = "pub fn f(x: i32, d: i32) -> i32 { if d != 0 { return x / d; } 0 }";
    assert_eq!(AstGuard::verify(ok_rust).violation, None);
    let ok_py = "def f(x, d):\n    return x / d if d != 0 else 0\n";
    assert_eq!(AstGuard::verify(ok_py).violation, None);
}

#[test]
fn test_round15_index_compound_mutation_and_tuple_destructure() {
    // Muse probe: Rust compound index increment after guard
    let rust_inc =
        "pub fn f(xs: &[i32], mut i: usize) -> i32 { if i < xs.len() { i += 1; return xs[i]; } 0 }";
    assert_eq!(
        AstGuard::verify(rust_inc).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // Rust compound index decrement after guard
    let rust_dec =
        "pub fn f(xs: &[i32], mut i: usize) -> i32 { if i < xs.len() { i -= 1; return xs[i]; } 0 }";
    assert_eq!(
        AstGuard::verify(rust_dec).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // JS & Python compound index mutation after guard
    let js_inc = "function f(xs, i) { if (i < xs.length) { i++; return xs[i]; } return 0; }";
    assert_eq!(
        AstGuard::verify(js_inc).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );
    let py_inc =
        "def f(xs, i):\n    if i < len(xs):\n        i += 1\n        return xs[i]\n    return 0\n";
    assert_eq!(
        AstGuard::verify(py_inc).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // Batch C: Rust tuple destructuring index rebind after guard
    let rust_tuple_idx = r#"
pub fn f(xs: &[i32], i: usize) -> i32 {
    if i < xs.len() {
        let (i, _) = (999, 0);
        return xs[i];
    }
    0
}
"#;
    assert_eq!(
        AstGuard::verify(rust_tuple_idx).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // Sound: early-exit branch `i += 1; continue;` does not invalidate subsequent loop-body access
    let sound_loop = r#"
pub fn f(xs: &[i32]) -> i32 {
    let mut i = 0;
    let mut acc = 0;
    while i < xs.len() {
        if i == 0 {
            i += 1;
            continue;
        }
        acc += xs[i];
        i += 1;
    }
    acc
}
"#;
    assert_eq!(AstGuard::verify(sound_loop).violation, None);
}

#[test]
fn test_round15_js_swap_and_alias_swap_invalidation() {
    // JS destructuring swap after guard (Round 14 test fix)
    let js_swap = "function f(xs, ys) { if (xs.length > 0) { [xs, ys] = [ys, xs]; return xs[0]; } return 0; }";
    assert_eq!(
        AstGuard::verify(js_swap).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // Batch C: Guard on one alias, swap the other alias, index through first
    let rust_alias_swap = r#"
pub fn f(xs: &mut Vec<i32>, zs: &mut Vec<i32>) -> i32 {
    let mut ys = xs;
    if !xs.is_empty() {
        std::mem::swap(&mut ys, &mut zs);
        return xs[0];
    }
    0
}
"#;
    assert_eq!(
        AstGuard::verify(rust_alias_swap).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    let py_alias_swap = "def f(xs, zs):\n    ys = xs\n    if xs:\n        ys, zs = zs, ys\n        return xs[0]\n    return 0\n";
    assert_eq!(
        AstGuard::verify(py_alias_swap).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    let js_alias_swap = "function f(xs, zs) { let ys = xs; if (xs.length > 0) { [ys, zs] = [zs, ys]; return xs[0]; } return 0; }";
    assert_eq!(
        AstGuard::verify(js_alias_swap).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );
}

#[test]
fn test_round15_single_line_paren_or_and_dogfood_div_fixes() {
    // Muse probe: single-line function with `bytes: &[u8]` param + `let len = bytes.len()` + parenthesized `||`
    let single_line_ok = "pub fn f(bytes: &[u8]) -> bool { let len = bytes.len(); let mut i = 0; let is_doc = i < len && (bytes[i] == b'/' || bytes[i] == b'!'); is_doc }";
    assert_eq!(
        AstGuard::verify(single_line_ok).violation,
        None,
        "Single-line fn with bytes: &[u8] and parenthesized || after && must pass"
    );

    // Negative: top-level `||` on single-line fn must still flag
    let single_line_unsound = "pub fn f(bytes: &[u8]) -> bool { let len = bytes.len(); let mut i = 0; let is_doc = i < len || bytes[i] == b'/'; is_doc }";
    assert_eq!(
        AstGuard::verify(single_line_unsound).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // Dogfood patterns from src/search/hnsw_index.rs and src/search/hybrid_matcher.rs
    let hnsw_fixed = r#"
pub fn score(dim: usize, dist: i32) -> f32 {
    let dim_factor = ((dim as f32) * 127.0 * 127.0).max(1.0);
    ((-dist as f32) / dim_factor).clamp(0.0, 1.0)
}
"#;
    assert_eq!(AstGuard::verify(hnsw_fixed).violation, None);

    let matcher_fixed = r#"
pub fn bucket(hash: u64, weight: i8) -> [i8; 64] {
    let mut arr = [0i8; 64];
    let dim_idx = (hash as usize) % arr.len().max(1);
    if dim_idx < arr.len() {
        arr[dim_idx] = arr[dim_idx].saturating_add(weight);
    }
    arr
}
"#;
    assert_eq!(AstGuard::verify(matcher_fixed).violation, None);
}
