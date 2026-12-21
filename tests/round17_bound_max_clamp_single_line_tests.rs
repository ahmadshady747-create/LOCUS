use locus_engine::guard::AstGuard;
use locus_engine::types::ViolationKind;

#[test]
fn test_round17_single_line_and_multiline_rust_bound_max_clamp() {
    // Muse probe: single-line Rust bound `.max(1.0)` and `.max(1)`
    let rust_single_f64 = "pub fn f(x: f64, count: f64) -> f64 { let d = count.max(1.0); x / d }";
    assert_eq!(
        AstGuard::verify(rust_single_f64).violation,
        None,
        "Single-line Rust bound .max(1.0) must pass"
    );

    let rust_single_mut =
        "pub fn f(x: usize, count: usize) -> usize { let mut d = count.max(1); x / d }";
    assert_eq!(AstGuard::verify(rust_single_mut).violation, None);

    // Multiline Rust bound `.max(1.0)`
    let rust_multi = r#"
pub fn f(x: f64, count: f64) -> f64 {
    let d = count.max(1.0);
    x / d
}
"#;
    assert_eq!(AstGuard::verify(rust_multi).violation, None);

    // Negatives: single-line reassign, shadow, compound-assign, and max(0.0) must all flag
    let rust_single_reassign =
        "pub fn f(x: f64, count: f64, y: f64) -> f64 { let mut d = count.max(1.0); d = y; x / d }";
    assert_eq!(
        AstGuard::verify(rust_single_reassign).violation,
        Some(ViolationKind::DivisionByZero)
    );

    let rust_single_shadow =
        "pub fn f(x: f64, count: f64, y: f64) -> f64 { let d = count.max(1.0); let d = y; x / d }";
    assert_eq!(
        AstGuard::verify(rust_single_shadow).violation,
        Some(ViolationKind::DivisionByZero)
    );

    let rust_single_compound =
        "pub fn f(x: f64, count: f64) -> f64 { let mut d = count.max(1.0); d -= d; x / d }";
    assert_eq!(
        AstGuard::verify(rust_single_compound).violation,
        Some(ViolationKind::DivisionByZero)
    );

    let rust_single_zero = "pub fn f(x: f64, count: f64) -> f64 { let d = count.max(0.0); x / d }";
    assert_eq!(
        AstGuard::verify(rust_single_zero).violation,
        Some(ViolationKind::DivisionByZero)
    );
}

#[test]
fn test_round17_single_line_and_multiline_js_bound_math_max_clamp() {
    // Single-line JS const / let / var bound Math.max(1, count)
    let js_single_const = "function f(x, count) { const d = Math.max(1, count); return x / d; }";
    assert_eq!(
        AstGuard::verify(js_single_const).violation,
        None,
        "Single-line JS const Math.max must pass"
    );

    let js_single_let = "function f(x, count) { let d = Math.max(1, count); return x / d; }";
    assert_eq!(AstGuard::verify(js_single_let).violation, None);

    let js_single_var = "function f(x, count) { var d = Math.max(1, count); return x / d; }";
    assert_eq!(AstGuard::verify(js_single_var).violation, None);

    // Multiline JS bound Math.max
    let js_multi = r#"
function f(x, count) {
    const d = Math.max(1, count);
    return x / d;
}
"#;
    assert_eq!(AstGuard::verify(js_multi).violation, None);

    // Negatives: single-line reassign, shadow, compound-assign, and Math.max(0, count) must all flag
    let js_single_reassign =
        "function f(x, count, y) { let d = Math.max(1, count); d = y; return x / d; }";
    assert_eq!(
        AstGuard::verify(js_single_reassign).violation,
        Some(ViolationKind::DivisionByZero)
    );

    let js_single_shadow =
        "function f(x, count, y) { const d = Math.max(1, count); { const d = y; return x / d; } }";
    assert_eq!(
        AstGuard::verify(js_single_shadow).violation,
        Some(ViolationKind::DivisionByZero)
    );

    let js_single_compound =
        "function f(x, count) { let d = Math.max(1, count); d -= d; return x / d; }";
    assert_eq!(
        AstGuard::verify(js_single_compound).violation,
        Some(ViolationKind::DivisionByZero)
    );

    let js_single_zero = "function f(x, count) { const d = Math.max(0, count); return x / d; }";
    assert_eq!(
        AstGuard::verify(js_single_zero).violation,
        Some(ViolationKind::DivisionByZero)
    );
}
