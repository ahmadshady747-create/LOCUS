//! Round 14 (v2.7.3) regression tests:
//! - Alias reassignment (`let mut ys = xs; ys = zs;`) and alias-of-alias chains
//! - Same-line short-circuit `&&` with nested `(...)` `||` and transitive `p + 1 < i` offset guards
//! - Parenthesized LHS `(hits as f32) / total` and inline guarded `xs.len()` divisors
//! - Hunt Round 12: index reassignment after guard, divisor reassignment after guard,
//!   tuple/destructuring swap, `mem::swap`, struct field reassignment, JS nested-block shadowing, and Python walrus rebind

use locus_engine::guard::AstGuard;
use locus_engine::types::ViolationKind;

#[test]
fn test_round14_alias_reassignment_and_alias_of_alias() {
    // Round 13 failing case 1: alias reassigned to unguarded `zs`
    let rust_alias_reassign = r#"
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
        AstGuard::verify(rust_alias_reassign).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // Sound: 2-hop alias chain without reassignment
    let rust_alias_chain_ok = r#"
pub fn f(xs: &[i32]) -> i32 {
    if !xs.is_empty() {
        let ys = xs;
        let zs = ys;
        return zs[0];
    }
    0
}
"#;
    assert_eq!(AstGuard::verify(rust_alias_chain_ok).violation, None);

    // Unsound: 2-hop alias chain then reassigned to unguarded `ws`
    let rust_alias_chain_bad = r#"
pub fn f(xs: &[i32], ws: &[i32]) -> i32 {
    if !xs.is_empty() {
        let ys = xs;
        let mut zs = ys;
        zs = ws;
        return zs[0];
    }
    0
}
"#;
    assert_eq!(
        AstGuard::verify(rust_alias_chain_bad).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // Python alias reassigned
    let py_alias_reassign = "def f(xs, zs):\n    if xs:\n        ys = xs\n        ys = zs\n        return ys[0]\n    return 0\n";
    assert_eq!(
        AstGuard::verify(py_alias_reassign).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );
}

#[test]
fn test_round14_short_circuit_paren_or_and_transitive_offset() {
    // Round 13 failing case 2: same-line `&&` guard with `||` nested inside parentheses
    let short_circuit_ok = r#"
fn f(bytes: &[u8], i: usize) -> bool {
    let len = bytes.len();
    let is_doc = i < len && (bytes[i] == b'/' || bytes[i] == b'!');
    is_doc
}
"#;
    assert_eq!(AstGuard::verify(short_circuit_ok).violation, None);

    // Unsound: top-level `||` on same line must still be flagged
    let top_level_or_bad = r#"
fn f(bytes: &[u8], i: usize) -> bool {
    let len = bytes.len();
    let bad = i < len || bytes[i] == b'/';
    bad
}
"#;
    assert_eq!(
        AstGuard::verify(top_level_or_bad).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // Transitive offset guard (`p + 1 < i` where `i` is bounded by `while i < len`)
    let transitive_offset_ok = r#"
fn f(tokens: &[u8]) -> bool {
    let mut i = 0;
    let len = tokens.len();
    while i < len {
        for p in i.saturating_sub(6)..i {
            if p + 1 < i && tokens[p + 1] == b'(' {
                return true;
            }
        }
        i += 1;
    }
    false
}
"#;
    assert_eq!(AstGuard::verify(transitive_offset_ok).violation, None);
}

#[test]
fn test_round14_div_by_zero_paren_lhs_and_inline_guarded_len() {
    // Round 13 failing case 3: parenthesized LHS unguarded divisor
    let paren_unguarded = r#"
pub fn bad_ratio(xs: &[i32], hits: usize) -> f32 {
    let total = xs.len() as f32;
    (hits as f32) / total
}
"#;
    assert_eq!(
        AstGuard::verify(paren_unguarded).violation,
        Some(ViolationKind::DivisionByZero)
    );

    // Unparenthesized unguarded divisor
    let unparen_unguarded = r#"
pub fn bad_ratio2(xs: &[i32], hits: usize) -> f32 {
    let total = xs.len() as f32;
    hits as f32 / total
}
"#;
    assert_eq!(
        AstGuard::verify(unparen_unguarded).violation,
        Some(ViolationKind::DivisionByZero)
    );

    // Inline guarded `xs.len()` divisor (both unparenthesized and parenthesized)
    let inline_guarded = r#"
pub fn ok_inline(xs: &[i32], h: usize) -> f32 {
    if !xs.is_empty() {
        return h as f32 / xs.len() as f32;
    }
    0.0
}
"#;
    assert_eq!(AstGuard::verify(inline_guarded).violation, None);

    let inline_guarded_paren = r#"
pub fn ok_inline_paren(xs: &[i32], h: usize) -> f32 {
    if !xs.is_empty() {
        return (h as f32) / xs.len() as f32;
    }
    0.0
}
"#;
    assert_eq!(AstGuard::verify(inline_guarded_paren).violation, None);

    // Negative: wrong collection guarded
    let inline_wrong_var = r#"
pub fn bad_wrong_var(xs: &[i32], ys: &[i32], h: usize) -> f32 {
    if !ys.is_empty() {
        return h as f32 / xs.len() as f32;
    }
    0.0
}
"#;
    assert_eq!(
        AstGuard::verify(inline_wrong_var).violation,
        Some(ViolationKind::DivisionByZero)
    );

    // Negative: cleared after guard
    let inline_cleared = r#"
pub fn bad_cleared_inline(xs: &mut Vec<i32>, h: usize) -> f32 {
    if !xs.is_empty() {
        xs.clear();
        return h as f32 / xs.len() as f32;
    }
    0.0
}
"#;
    assert_eq!(
        AstGuard::verify(inline_cleared).violation,
        Some(ViolationKind::DivisionByZero)
    );
}

#[test]
fn test_round14_hunt_index_and_divisor_reassignment_after_guard() {
    // Index variable reassigned after bounds check
    let idx_reassigned = r#"
pub fn f(xs: &[i32], mut i: usize) -> i32 {
    if i < xs.len() {
        i = 999;
        return xs[i];
    }
    0
}
"#;
    assert_eq!(
        AstGuard::verify(idx_reassigned).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // Index variable shadowed after bounds check
    let idx_shadowed = r#"
pub fn f(xs: &[i32], i: usize) -> i32 {
    if i < xs.len() {
        let i = 999;
        return xs[i];
    }
    0
}
"#;
    assert_eq!(
        AstGuard::verify(idx_shadowed).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // Divisor reassigned after guard
    let div_reassigned = r#"
pub fn f(x: i32, mut d: i32, y: i32) -> i32 {
    if d != 0 {
        d = y;
        return x / d;
    }
    0
}
"#;
    assert_eq!(
        AstGuard::verify(div_reassigned).violation,
        Some(ViolationKind::DivisionByZero)
    );

    // Divisor shadowed after guard
    let div_shadowed = r#"
pub fn f(x: i32, d: i32, y: i32) -> i32 {
    if d != 0 {
        let d = y;
        return x / d;
    }
    0
}
"#;
    assert_eq!(
        AstGuard::verify(div_shadowed).violation,
        Some(ViolationKind::DivisionByZero)
    );

    // Sound: guarded divisor without reassignment + Python ternary
    let div_ok = "pub fn f(x: i32, d: i32) -> i32 { if d != 0 { return x / d; } 0 }";
    assert_eq!(AstGuard::verify(div_ok).violation, None);
    let py_ternary_div = "def f(x, d):\n    return x / d if d != 0 else 0\n";
    assert_eq!(AstGuard::verify(py_ternary_div).violation, None);
}

#[test]
fn test_round14_hunt_tuple_swap_field_reassign_nested_js_walrus() {
    // 1. Rust std::mem::swap after guard
    let rust_mem_swap = r#"
pub fn f(xs: &mut Vec<i32>, ys: &mut Vec<i32>) -> i32 {
    if !xs.is_empty() {
        std::mem::swap(&mut xs, &mut ys);
        return xs[0];
    }
    0
}
"#;
    assert_eq!(
        AstGuard::verify(rust_mem_swap).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // 2. Python tuple swap after guard
    let py_swap =
        "def f(xs, ys):\n    if xs:\n        xs, ys = ys, xs\n        return xs[0]\n    return 0\n";
    assert_eq!(
        AstGuard::verify(py_swap).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // 3. JS destructuring swap after guard
    let js_swap = "function f(xs, ys) { if (xs.length > 0) { [xs, ys] = [ys, xs]; return xs[0]; } return 0; }";
    assert_eq!(
        AstGuard::verify(js_swap).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // 4. Struct field guarded (passes) vs reassigned after guard (flagged)
    let field_guarded_ok = r#"
pub fn f(s: &Holder) -> i32 {
    if !s.xs.is_empty() {
        return s.xs[0];
    }
    0
}
"#;
    assert_eq!(AstGuard::verify(field_guarded_ok).violation, None);

    let field_reassign = r#"
pub fn f(s: &mut Holder, ys: Vec<i32>) -> i32 {
    if !s.xs.is_empty() {
        s.xs = ys;
        return s.xs[0];
    }
    0
}
"#;
    assert_eq!(
        AstGuard::verify(field_reassign).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // 5. JS nested block shadowing
    let js_nested_shadow =
        "function f(xs, ys) { if (xs.length > 0) { { let xs = ys; return xs[0]; } } return 0; }";
    assert_eq!(
        AstGuard::verify(js_nested_shadow).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // 6. Python walrus rebind inside guarded block
    let py_walrus = "def f(xs, ys):\n    if xs:\n        if (xs := ys):\n            pass\n        return xs[0]\n    return 0\n";
    assert_eq!(
        AstGuard::verify(py_walrus).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );
}
