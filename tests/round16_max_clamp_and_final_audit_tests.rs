use locus_engine::guard::AstGuard;
use locus_engine::types::ViolationKind;

#[test]
fn test_round16_rust_dot_max_inline_bound_and_reassigned() {
    // Inline `.max(...)` on identifiers, method calls, parenthesized expressions, and numeric suffixes
    let inline_ident = "pub fn f(x: usize, y: usize) -> usize { x / y.max(1) }";
    assert_eq!(AstGuard::verify(inline_ident).violation, None);

    let inline_method = "pub fn f(hash: usize, arr: &[i8]) -> usize { hash % arr.len().max(1) }";
    assert_eq!(AstGuard::verify(inline_method).violation, None);

    let inline_suffix = "pub fn f(x: usize, y: usize) -> usize { x / y.max(1usize) }";
    assert_eq!(AstGuard::verify(inline_suffix).violation, None);

    let inline_paren = "pub fn f(a: f32, b: f32) -> f32 { a / (b * 2.0).max(1.0) }";
    assert_eq!(AstGuard::verify(inline_paren).violation, None);

    // Bound `.max(1.0)` / `.max(f32::EPSILON)` without reassignment
    let bound_ok = r#"
pub fn f(dim: usize, dist: i32) -> f32 {
    let dim_factor = ((dim as f32) * 127.0 * 127.0).max(1.0);
    ((-dist as f32) / dim_factor).clamp(0.0, 1.0)
}
"#;
    assert_eq!(AstGuard::verify(bound_ok).violation, None);

    // Negative: non-positive `.max(0)` / `.max(-1)` must still flag
    let max_zero = "pub fn f(x: i32, y: i32) -> i32 { x / y.max(0) }";
    assert_eq!(
        AstGuard::verify(max_zero).violation,
        Some(ViolationKind::DivisionByZero)
    );

    // Negative (soundness hunt): reassigned or shadowed after `.max(1)` must flag
    let max_then_reassign = r#"
pub fn f(x: usize, y: usize, z: usize) -> usize {
    let mut d = y.max(1);
    d = z;
    x / d
}
"#;
    assert_eq!(
        AstGuard::verify(max_then_reassign).violation,
        Some(ViolationKind::DivisionByZero)
    );

    let max_then_shadow = r#"
pub fn f(x: usize, y: usize, z: usize) -> usize {
    let d = y.max(1);
    let d = z;
    x / d
}
"#;
    assert_eq!(
        AstGuard::verify(max_then_shadow).violation,
        Some(ViolationKind::DivisionByZero)
    );
}

#[test]
fn test_round16_js_math_max_inline_bound_and_reassigned() {
    // Inline Math.max (exact lib regression case + swapped arg order)
    let js_inline = "const ratio = x / Math.max(1, count);";
    assert_eq!(AstGuard::verify(js_inline).violation, None);

    let js_inline_swapped = "const ratio = x / Math.max(count, 0.001);";
    assert_eq!(AstGuard::verify(js_inline_swapped).violation, None);

    // Bound Math.max
    let js_bound = "function f(x, count) { const d = Math.max(1, count); return x / d; }";
    assert_eq!(AstGuard::verify(js_bound).violation, None);

    // Negative: Math.max(0, count) and reassigned-after-Math.max
    let js_zero = "const ratio = x / Math.max(0, count);";
    assert_eq!(
        AstGuard::verify(js_zero).violation,
        Some(ViolationKind::DivisionByZero)
    );

    let js_reassigned =
        "function f(x, count, y) { let d = Math.max(1, count); d = y; return x / d; }";
    assert_eq!(
        AstGuard::verify(js_reassigned).violation,
        Some(ViolationKind::DivisionByZero)
    );
}

#[test]
fn test_round16_python_max_inline_bound_and_reassigned() {
    // Inline and bound Python max(1, count)
    let py_inline = "def f(x, count):\n    return x / max(1, count)\n";
    assert_eq!(AstGuard::verify(py_inline).violation, None);

    let py_swapped = "def f(x, count):\n    return x / max(count, 1.0)\n";
    assert_eq!(AstGuard::verify(py_swapped).violation, None);

    let py_bound = "def f(x, count):\n    d = max(1, count)\n    return x / d\n";
    assert_eq!(AstGuard::verify(py_bound).violation, None);

    // Negative: max(0, count), reassigned after max, compound-assigned after max
    let py_zero = "def f(x, count):\n    return x / max(0, count)\n";
    assert_eq!(
        AstGuard::verify(py_zero).violation,
        Some(ViolationKind::DivisionByZero)
    );

    let py_reassigned = "def f(x, count, y):\n    d = max(1, count)\n    d = y\n    return x / d\n";
    assert_eq!(
        AstGuard::verify(py_reassigned).violation,
        Some(ViolationKind::DivisionByZero)
    );

    let py_compound = "def f(x, count):\n    d = max(1, count)\n    d -= d\n    return x / d\n";
    assert_eq!(
        AstGuard::verify(py_compound).violation,
        Some(ViolationKind::DivisionByZero)
    );
}

#[test]
fn test_round16_bm25_and_matcher_dogfood_div_zero_clean() {
    // Exact bm25_lexical.rs clamped denominator pattern
    let bm25_code = r#"
pub fn bm25_term(tf: u32, doc_len: f32, total_tokens: usize, n_docs: usize) -> f32 {
    if n_docs == 0 {
        return 0.0;
    }
    let avg_dl = (total_tokens as f32 / n_docs as f32).max(1.0);
    let k1: f32 = 1.2;
    let b: f32 = 0.75;
    let tf_f32 = tf as f32;
    let num = tf_f32 * (k1 + 1.0);
    let den = (tf_f32 + k1 * (1.0 - b + b * (doc_len / avg_dl))).max(f32::EPSILON);
    num / den
}
"#;
    assert_eq!(AstGuard::verify(bm25_code).violation, None);

    // Exact hybrid_matcher.rs pattern
    let matcher_code = r#"
pub fn bucket(hash: u64, weight: i8) -> [i8; 64] {
    let mut arr = [0i8; 64];
    let dim_idx = (hash as usize) % arr.len().max(1);
    if dim_idx < arr.len() {
        arr[dim_idx] = arr[dim_idx].saturating_add(weight);
    }
    arr
}
"#;
    assert_eq!(AstGuard::verify(matcher_code).violation, None);
}
