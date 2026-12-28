use locus_engine::guard::AstGuard;
use locus_engine::types::ViolationKind;

#[test]
fn test_length_alias_guards_pass_and_invalid_forms_fail() {
    // 1. Direct `if i < len` guard (pass)
    let ok_if = "pub fn peek(bytes: &[u8], i: usize) -> u8 {\n    let len = bytes.len();\n    if i < len { return bytes[i]; }\n    0\n}\n";
    let rep = AstGuard::verify(ok_if);
    assert!(
        rep.passed,
        "Guarded `if i < len` should pass: {:?}",
        rep.violations
    );

    // 2. Compound `if i < len && bytes[i] != 0` guard (pass)
    let ok_and = "pub fn peek_nz(bytes: &[u8], i: usize) -> u8 {\n    let len = bytes.len();\n    if i < len && bytes[i] != 0 { return bytes[i]; }\n    0\n}\n";
    let rep = AstGuard::verify(ok_and);
    assert!(
        rep.passed,
        "Guarded `if i < len && bytes[i] != 0` should pass: {:?}",
        rep.violations
    );

    // 3. Early-return `if i >= len { return 0; } bytes[i]` (pass)
    let ok_early = "pub fn peek_early(bytes: &[u8], i: usize) -> u8 {\n    let len = bytes.len();\n    if i >= len { return 0; }\n    bytes[i]\n}\n";
    let rep = AstGuard::verify(ok_early);
    assert!(
        rep.passed,
        "Early-return `if i >= len` should pass: {:?}",
        rep.violations
    );

    // 4. Symmetric `if len > i` guard (pass)
    let ok_gt = "pub fn peek_gt(bytes: &[u8], i: usize) -> u8 {\n    let len = bytes.len();\n    if len > i { return bytes[i]; }\n    0\n}\n";
    let rep = AstGuard::verify(ok_gt);
    assert!(
        rep.passed,
        "Guarded `if len > i` should pass: {:?}",
        rep.violations
    );

    // 5. Wrong-variable length alias must FAIL
    let bad_wrong_var = "pub fn wrong(xs: &[u8], ys: &[u8], i: usize) -> u8 {\n    let len = ys.len();\n    if i < len { return xs[i]; }\n    0\n}\n";
    assert_eq!(
        AstGuard::verify(bad_wrong_var).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // 6. Mutated-after-alias (stale length) must FAIL
    let bad_mutated = "pub fn stale(xs: &mut Vec<u8>, i: usize) -> u8 {\n    let len = xs.len();\n    xs.clear();\n    if i < len { return xs[i]; }\n    0\n}\n";
    assert_eq!(
        AstGuard::verify(bad_mutated).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );
}

#[test]
fn test_block_comments_nested_unterminated_and_string_safety() {
    // 1. Violations inside simple block comment must PASS
    let in_block = "/* xs[0] x.unwrap() unsafe { *p } */\npub fn f(x: i32) -> i32 { x }\n";
    let rep = AstGuard::verify(in_block);
    assert!(
        rep.passed,
        "Violations inside block comment must pass: {:?}",
        rep.violations
    );

    // 2. Rust nested block comment `/* /* */ */` must PASS
    let nested_ok = "/* outer /* inner x.unwrap() */ still commented unsafe { *p } */\npub fn f(x: i32) -> i32 { x }\n";
    let rep = AstGuard::verify(nested_ok);
    assert!(
        rep.passed,
        "Violations inside Rust nested block comment must pass: {:?}",
        rep.violations
    );

    // 3. Code AFTER a closed block comment must still be scanned (FAIL)
    let after_closed = "/* safe comment */\npub fn f(x: Option<i32>) -> i32 { x.unwrap() }\n";
    assert_eq!(
        AstGuard::verify(after_closed).violation,
        Some(ViolationKind::UnsafeUnwrap)
    );

    // 4. `/*` inside a string literal must NOT start a block comment (FAIL)
    let in_string = "pub fn f(x: Option<i32>) -> i32 {\n    let _s = \"/*\";\n    x.unwrap()\n}\n";
    assert_eq!(
        AstGuard::verify(in_string).violation,
        Some(ViolationKind::UnsafeUnwrap)
    );

    // 5. Unterminated block comment must NOT create a smuggling hole (FAIL)
    let unterminated = "/* unclosed comment\npub fn f(p: *const i32) -> i32 { unsafe { *p } }\n";
    assert_eq!(
        AstGuard::verify(unterminated).violation,
        Some(ViolationKind::UnsafeBlock)
    );
}

#[test]
fn test_ternary_conditional_expression_guards_python_js_rust() {
    // 1. Python alias + ternary truthiness guard (pass)
    let py_alias = "def f(xs):\n    ys = xs; return ys[0] if xs else 0\n";
    let rep = AstGuard::verify(py_alias);
    assert!(
        rep.passed,
        "Python alias ternary should pass: {:?}",
        rep.violations
    );

    // 2. Python direct ternary truthiness and len() guards (pass)
    let py_truthy = "def f(xs):\n    return xs[0] if xs else 0\n";
    assert!(AstGuard::verify(py_truthy).passed);
    let py_len = "def f(xs):\n    return xs[0] if len(xs) > 0 else 0\n";
    assert!(AstGuard::verify(py_len).passed);

    // 3. JS/TS ternary guards (pass)
    let js_truthy = "function f(xs) { return xs.length ? xs[0] : 0; }\n";
    assert!(AstGuard::verify(js_truthy).passed);
    let js_len = "function f(xs) { return xs.length > 0 ? xs[0] : 0; }\n";
    assert!(AstGuard::verify(js_len).passed);

    // 4. Rust if-expression guard (pass)
    let rs_if_expr = "pub fn f(xs: &[i32]) -> i32 { if !xs.is_empty() { xs[0] } else { 0 } }\n";
    assert!(AstGuard::verify(rs_if_expr).passed);

    // 5. Unguarded ternary with unrelated condition must FAIL (JS & Python)
    let js_bad = "function f(xs, cond) { return cond ? xs[0] : 0; }\n";
    assert_eq!(
        AstGuard::verify(js_bad).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );
    let py_bad = "def f(xs, cond):\n    return xs[0] if cond else 0\n";
    assert_eq!(
        AstGuard::verify(py_bad).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );
    let js_else_bad = "function f(xs) { return xs.length ? 0 : xs[0]; }\n";
    assert_eq!(
        AstGuard::verify(js_else_bad).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );
}

#[test]
fn test_dogfood_batch_a_guarded_pass_and_unguarded_fail_pairs() {
    // 1. DynamicCodeEval inside string/comment passes; real eval() fails
    let eval_in_str =
        "pub fn desc() -> &'static str { \"Dynamic code execution via eval(), new Function()\" }\n";
    assert!(AstGuard::verify(eval_in_str).passed);
    let eval_real = "function run(s) { return eval(s); }\n";
    assert_eq!(
        AstGuard::verify(eval_real).violation,
        Some(ViolationKind::DynamicCodeEval)
    );

    // 2. PrototypePollution inside Rust source / raw string passes; real JS prototype pollution fails
    let proto_rust = "pub fn pat() -> &'static str { r#\"obj['__proto__']\"# }\n";
    assert!(AstGuard::verify(proto_rust).passed);
    let proto_js = "function merge(obj, v) { obj['__proto__'] = v; }\n";
    assert_eq!(
        AstGuard::verify(proto_js).violation,
        Some(ViolationKind::PrototypePollution)
    );

    // 3. DivisionByZero: float epsilon guard & if-eq-zero else-branch pass; unguarded fails
    let div_eps_ok = "pub fn norm(norm_sq: f32) -> f32 {\n    if norm_sq > 1e-12 { return 1.0 / norm_sq.sqrt(); }\n    0.0\n}\n";
    assert!(AstGuard::verify(div_eps_ok).passed);
    let div_eps_bad = "pub fn norm_bad(norm_sq: f32) -> f32 {\n    1.0 / norm_sq.sqrt()\n}\n";
    assert_eq!(
        AstGuard::verify(div_eps_bad).violation,
        Some(ViolationKind::DivisionByZero)
    );

    let div_field_ok = "pub fn pct(&self, r: usize) -> f64 {\n    if self.total_input_mutations == 0 { 0.0 } else { (r as f64 / self.total_input_mutations as f64) * 100.0 }\n}\n";
    assert!(AstGuard::verify(div_field_ok).passed);
    let div_field_bad = "pub fn pct_bad(&self, r: usize) -> f64 {\n    (r as f64 / self.total_input_mutations as f64) * 100.0\n}\n";
    assert_eq!(
        AstGuard::verify(div_field_bad).violation,
        Some(ViolationKind::DivisionByZero)
    );

    // 4. Fixed-size Rust array type annotation `[T; N]`: in-bounds passes, OOB fails
    let arr_ok = "pub fn read_hdr(header_buf: &[u8; 16]) -> u8 { header_buf[15] }\n";
    assert!(AstGuard::verify(arr_ok).passed);
    let arr_bad = "pub fn read_hdr_oob(header_buf: &[u8; 16]) -> u8 { header_buf[16] }\n";
    assert_eq!(
        AstGuard::verify(arr_bad).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );
}

#[test]
fn test_batch_b_false_negative_and_safe_pattern_hunt() {
    // 1. Unsafe unchecked indexing and panic-prone unwrap chains must FAIL
    let get_unch = "pub fn f(xs: &[i32]) -> i32 { *xs.get_unchecked(0) }\n";
    assert_eq!(
        AstGuard::verify(get_unch).violation,
        Some(ViolationKind::UnsafeBlock)
    );

    let first_unwrap = "pub fn f(xs: &[i32]) -> i32 { *xs.first().unwrap() }\n";
    assert_eq!(
        AstGuard::verify(first_unwrap).violation,
        Some(ViolationKind::UnsafeUnwrap)
    );

    let nth_unwrap = "pub fn f(xs: &[i32]) -> i32 { *xs.iter().nth(0).unwrap() }\n";
    assert_eq!(
        AstGuard::verify(nth_unwrap).violation,
        Some(ViolationKind::UnsafeUnwrap)
    );

    // 2. macro_rules! body containing violation must FAIL
    let macro_bad = "macro_rules! bad_macro { ($p:expr) => { unsafe { *$p } }; }\n";
    assert_eq!(
        AstGuard::verify(macro_bad).violation,
        Some(ViolationKind::UnsafeBlock)
    );

    // 3. #[cfg(any())] / #[cfg(all())] must NOT bypass gate like #[cfg(test)]
    let cfg_all_smuggle =
        "#[cfg(all(test, not(test)))]\npub fn f(p: *const i32) -> i32 { unsafe { *p } }\n";
    assert_eq!(
        AstGuard::verify(cfg_all_smuggle).violation,
        Some(ViolationKind::UnsafeBlock)
    );

    // 4. Byte strings b"..." and br#"..."# containing violations must PASS; b"/*" must NOT start a comment
    let byte_str_ok = "pub fn f() -> &'static [u8] { b\"unsafe { *p } x.unwrap()\" }\n";
    assert!(AstGuard::verify(byte_str_ok).passed);
    let raw_byte_str_ok = "pub fn f() -> &'static [u8] { br#\"unsafe { *p } x.unwrap()\"# }\n";
    assert!(AstGuard::verify(raw_byte_str_ok).passed);
    let byte_str_comment_smuggle =
        "pub fn f(p: *const i32) -> i32 { let _b = b\"/*\"; unsafe { *p } }\n";
    assert_eq!(
        AstGuard::verify(byte_str_comment_smuggle).violation,
        Some(ViolationKind::UnsafeBlock)
    );

    // 5. Safe Rust patterns must PASS
    let safe_if_let =
        "pub fn f(xs: &[i32]) -> i32 { if let Some(&x) = xs.first() { x } else { 0 } }\n";
    assert!(AstGuard::verify(safe_if_let).passed);
    let safe_get = "pub fn f(xs: &[i32]) -> Option<i32> { xs.get(0).copied() }\n";
    assert!(AstGuard::verify(safe_get).passed);
    let safe_match =
        "pub fn f(xs: &[i32]) -> i32 { match xs.first() { Some(&x) => x, None => 0 } }\n";
    assert!(AstGuard::verify(safe_match).passed);
}
