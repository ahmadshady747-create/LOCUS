//! Round 5 integration tests:
//! - Batch A: JS/TS braceless comparison early-return guards (each variant asserted independently),
//!   modulo/compound division by zero (`%`, `%=`, `/=`, literal `0`), and pure verbatim tiny-budget
//!   context excerpts on CRLF files (`source.contains(&excerpt)`).
//! - Batch B: Alias-based guard invalidation (Rust `&mut` alias, Python list alias), symbolic zero
//!   divisors (`a - a`, `a * 0`, `0 * a`), and 2-hop / destructured return taint propagation.
//! - Batch C: False-negative hunt round 3 (`unwrap_unchecked`, `std::mem::transmute`,
//!   `from_raw_parts`, and `process::exit` in library code).

use locus_engine::guard::AstGuard;
use locus_engine::slice::{ContextMode, ContextSlicer};
use locus_engine::taint::DataFlowTracker;
use locus_engine::types::{Language, ViolationKind};

// =========================================================================
// Batch A.1: JS/TS Braceless Comparison Early-Return Guards (1 test per variant)
// =========================================================================

#[test]
fn test_js_braceless_early_return_strict_eq_zero() {
    let code = "function f(xs) { if (xs.length === 0) return null; return xs[0]; }\n";
    let rep = AstGuard::verify(code);
    assert!(
        rep.passed,
        "Expected pass for `if (xs.length === 0) return null;`: {:?}",
        rep.violations
    );
}

#[test]
fn test_js_braceless_early_return_loose_eq_zero() {
    let code = "function f(xs) { if (xs.length == 0) return null; return xs[0]; }\n";
    let rep = AstGuard::verify(code);
    assert!(
        rep.passed,
        "Expected pass for `if (xs.length == 0) return null;`: {:?}",
        rep.violations
    );
}

#[test]
fn test_js_braceless_early_return_lt_one() {
    let code = "function f(xs) { if (xs.length < 1) return null; return xs[0]; }\n";
    let rep = AstGuard::verify(code);
    assert!(
        rep.passed,
        "Expected pass for `if (xs.length < 1) return null;`: {:?}",
        rep.violations
    );
}

#[test]
fn test_js_braceless_early_return_reversed_zero_eq() {
    let code = "function f(xs) { if (0 === xs.length) return null; return xs[0]; }\n";
    let rep = AstGuard::verify(code);
    assert!(
        rep.passed,
        "Expected pass for `if (0 === xs.length) return null;`: {:?}",
        rep.violations
    );
}

#[test]
fn test_js_braceless_comparison_negative_probes_still_fail() {
    let bad_cases = [
        // Wrong variable guarded
        "function wrongVar(xs, ys) { if (ys.length === 0) return null; return xs[0]; }\n",
        // Insufficient length (length === 0 only guarantees len >= 1, not index 1)
        "function tooSmall(xs) { if (xs.length === 0) return null; return xs[1]; }\n",
        // Reversed guard insufficient for index 1
        "function revTooSmall(xs) { if (0 === xs.length) return null; return xs[1]; }\n",
        // Guard invalidated by mutation after early-return check
        "function mutated(xs) { if (xs.length === 0) return null; xs.shift(); return xs[0]; }\n",
    ];
    for code in bad_cases {
        let rep = AstGuard::verify(code);
        assert_eq!(
            rep.violation,
            Some(ViolationKind::ArrayOutOfBounds),
            "Expected ARRAY_OOB for unsafe JS case:\n{}\nGot: {:?}",
            code,
            rep
        );
    }
}

// =========================================================================
// Batch A.2: Modulo & Compound Division by Zero
// =========================================================================

#[test]
fn test_modulo_and_compound_div_by_zero_rules() {
    let fail_cases = [
        "pub fn f1(x: i32) -> i32 { x % 0 }\n",
        "pub fn f2(x: i32) -> i32 { x / 0 }\n",
        "pub fn f3(mut x: i32) -> i32 { x %= 0; x }\n",
        "pub fn f4(mut x: i32) -> i32 { x /= 0; x }\n",
        "pub fn f5(x: i32, d: i32) -> i32 { x % d }\n",
        "pub fn f6(mut x: i32, d: i32) -> i32 { x %= d; x }\n",
        "pub fn f7(mut x: i32, d: i32) -> i32 { x /= d; x }\n",
        "pub fn f8(x: i32) -> i32 { let d = 0; x % d }\n",
        "pub fn f9(x: i32, d: i32) -> i32 { assert!(x > 0); x % d }\n",
    ];
    for code in fail_cases {
        let rep = AstGuard::verify(code);
        assert_eq!(
            rep.violation,
            Some(ViolationKind::DivisionByZero),
            "Expected DivisionByZero for:\n{}\nGot: {:?}",
            code,
            rep
        );
    }

    let pass_cases = [
        "pub fn ok1(x: i32, d: i32) -> i32 { assert!(d != 0); x % d }\n",
        "pub fn ok2(x: i32) -> i32 { x % 2 }\n",
        "pub fn ok3(mut x: i32, d: i32) -> i32 { if d != 0 { x %= d; } x }\n",
    ];
    for code in pass_cases {
        let rep = AstGuard::verify(code);
        assert!(
            rep.passed,
            "Expected safe modulo/div case to pass:\n{}\nGot: {:?}",
            code, rep.violations
        );
    }
}

// =========================================================================
// Batch A.3: Pure Verbatim Tiny-Budget Excerpt on CRLF Files
// =========================================================================

#[test]
fn test_tiny_budget_crlf_excerpt_is_pure_verbatim_substring() {
    let source = "def target_fn(a):\r\n    b = a + 1\r\n    c = b + 2\r\n    return c\r\n\r\ndef other():\r\n    return 0\r\n";
    let pkg = ContextSlicer::prepare_context(
        source,
        Some("target_fn"),
        1,
        Language::Python,
        10,
        ContextMode::ExactVerbatimSlice,
    );
    assert_eq!(pkg.context_mode, ContextMode::ExactVerbatimSlice);
    assert!(pkg.exact_text_verified);
    let excerpt = pkg.focus_excerpt.expect("focus_excerpt expected");
    assert!(!excerpt.is_empty());
    assert!(
        !excerpt.contains("--- lines"),
        "focus_excerpt must not inject synthetic line headers: {:?}",
        excerpt
    );
    assert!(
        source.contains(&excerpt),
        "Tiny-budget focus_excerpt must be an exact verbatim substring of CRLF source.\nExcerpt: {:?}\nSource: {:?}",
        excerpt,
        source
    );
}

// =========================================================================
// Batch B: Alias Guard Invalidation, Symbolic Zero Divisor, 2-Hop & Destructured Taint
// =========================================================================

#[test]
fn test_alias_guard_invalidation_rust_and_python() {
    let rust_alias = "pub fn bad(xs: &mut Vec<i32>) -> i32 {\n    let ys = &mut xs;\n    if !xs.is_empty() {\n        ys.clear();\n        return xs[0];\n    }\n    0\n}\n";
    let r1 = AstGuard::verify(rust_alias);
    assert_eq!(
        r1.violation,
        Some(ViolationKind::ArrayOutOfBounds),
        "Clearing via mutable alias `ys` must invalidate `xs` guard: {:?}",
        r1
    );

    let py_alias = "def bad(xs):\n    ys = xs\n    if xs:\n        ys.pop()\n        return xs[0]\n    return 0\n";
    let r2 = AstGuard::verify(py_alias);
    assert_eq!(
        r2.violation,
        Some(ViolationKind::ArrayOutOfBounds),
        "Popping via Python alias `ys` must invalidate `xs` guard: {:?}",
        r2
    );
}

#[test]
fn test_symbolic_zero_divisor_rejected() {
    let cases = [
        "pub fn sub_self(x: i32, a: i32) -> i32 {\n    let d = a - a;\n    x / d\n}\n",
        "pub fn mul_zero_r(x: i32, a: i32) -> i32 {\n    let d = a * 0;\n    x / d\n}\n",
        "pub fn mul_zero_l(x: i32, a: i32) -> i32 {\n    let d = 0 * a;\n    x % d\n}\n",
    ];
    for code in cases {
        let rep = AstGuard::verify(code);
        assert_eq!(
            rep.violation,
            Some(ViolationKind::DivisionByZero),
            "Symbolic zero divisor must fail:\n{}\nGot: {:?}",
            code,
            rep
        );
    }
}

#[test]
fn test_taint_two_hop_return_and_destructured_return() {
    // 1. Two-hop return chain: get_input -> wrap_input -> handle -> db.execute
    let two_hop = r#"
function get_input(req) {
    const raw = req.query.q;
    return raw;
}

function wrap_input(req) {
    return get_input(req);
}

export async function handle(req, res) {
    const val = wrap_input(req);
    await db.execute(val);
}
"#;
    let r1 = DataFlowTracker::analyze_source("src/two_hop.ts", "*", two_hop);
    assert!(
        r1.iter().any(|r| !r.is_sanitized),
        "2-hop return taint must reach db.execute(val): {:?}",
        r1
    );

    // 2. Destructured return: const { q } = get_input(req); await db.execute(q);
    let destructured = r#"
function get_input(req) {
    const raw = req.query.q;
    return { q: raw };
}

export async function handle(req, res) {
    const { q } = get_input(req);
    await db.execute(q);
}
"#;
    let r2 = DataFlowTracker::analyze_source("src/destr.ts", "*", destructured);
    assert!(
        r2.iter().any(|r| !r.is_sanitized),
        "Destructured return taint `const {{ q }} = get_input(req)` must reach db.execute(q): {:?}",
        r2
    );
}

// =========================================================================
// Batch C: False-Negative Hunt Round 3
// =========================================================================

#[test]
fn test_batch_c_bypasses_closed_unwrap_unchecked_transmute_and_process_exit() {
    // 1. unwrap_unchecked() cannot be bypassed by is_some()
    let unwrap_unch = "pub fn f(x: Option<i32>) -> i32 {\n    if x.is_some() { return x.unwrap_unchecked(); }\n    0\n}\n";
    let r1 = AstGuard::verify(unwrap_unch);
    assert_eq!(
        r1.violation,
        Some(ViolationKind::UnsafeUnwrap),
        "Got: {:?}",
        r1
    );

    // 2. std::mem::transmute caught as UnsafeBlock
    let transmute_code = "pub fn f(x: u32) -> f32 { std::mem::transmute::<u32, f32>(x) }\n";
    let r2 = AstGuard::verify(transmute_code);
    assert_eq!(
        r2.violation,
        Some(ViolationKind::UnsafeBlock),
        "Got: {:?}",
        r2
    );

    // 3. std::slice::from_raw_parts caught as UnsafeBlock
    let raw_parts =
        "pub fn f(p: *const u8, n: usize) -> &'static [u8] { std::slice::from_raw_parts(p, n) }\n";
    let r3 = AstGuard::verify(raw_parts);
    assert_eq!(
        r3.violation,
        Some(ViolationKind::UnsafeBlock),
        "Got: {:?}",
        r3
    );

    // 4. process::exit in library code caught as ResourceDescriptorLeak, while fn main() is allowed
    let lib_exit = "pub fn abort_lib() { std::process::exit(1); }\n";
    let r4 = AstGuard::verify(lib_exit);
    assert_eq!(
        r4.violation,
        Some(ViolationKind::ResourceDescriptorLeak),
        "process::exit in library code must be flagged: {:?}",
        r4
    );

    let main_exit = "fn main() { std::process::exit(0); }\n";
    let r5 = AstGuard::verify(main_exit);
    assert!(
        r5.passed,
        "process::exit inside fn main() must remain allowed: {:?}",
        r5.violations
    );
}
