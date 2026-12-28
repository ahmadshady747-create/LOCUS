use locus_engine::guard::AstGuard;
use locus_engine::types::ViolationKind;

#[test]
fn test_get_unchecked_and_prefilter_coverage() {
    let cases = [
        "pub fn f(xs: &[i32]) -> i32 { *xs.get_unchecked(0) }\n",
        "pub fn f(xs: &mut [i32]) -> i32 { *xs.get_unchecked_mut(0) }\n",
        "pub fn f(xs: &[i32]) -> i32 { *xs.\n    get_unchecked(0) }\n",
        "pub fn f(p: *const i32) -> i32 { *p.offset(1) }\n",
        "pub fn f(p: *const i32) -> i32 { *p.wrapping_offset(1) }\n",
        "pub fn f(p: *const i32) -> i32 { *p.byte_add(4) }\n",
        "pub fn f(p: *const i32, q: *const i32) -> isize { p.sub_ptr(q) }\n",
        "pub fn f(p: *const i32) -> *const i32 { p.add(1) }\n",
        "pub fn f(p: *const i32) -> *const i32 { p.wrapping_sub(1) }\n",
        "pub fn f(p: *const i32) -> i32 { std::ptr::read(p) }\n",
        "pub fn f(x: u32) -> f32 { std::mem::transmute(x) }\n",
    ];
    for code in cases {
        let rep = AstGuard::verify(code);
        assert_eq!(
            rep.violation,
            Some(ViolationKind::UnsafeBlock),
            "Expected UnsafeBlock for:\n{}\nGot: {:?}",
            code,
            rep
        );
    }
}

#[test]
fn test_destructuring_js_ts_and_python_guarded_and_unguarded() {
    // JS/TS unguarded destructuring -> FAIL
    let js_bad = "function f(xs) { const [a] = xs; return a; }\n";
    assert_eq!(
        AstGuard::verify(js_bad).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // JS/TS guarded destructuring -> PASS
    let js_ok = "function f(xs) { if (xs.length) { const [a] = xs; return a; } return 0; }\n";
    assert!(
        AstGuard::verify(js_ok).passed,
        "Guarded JS destructuring should pass"
    );

    // JS/TS insufficient guard (needs 2, only guarded for 1) -> FAIL
    let js_insuff =
        "function f(xs) { if (xs.length) { const [a, b] = xs; return b; } return 0; }\n";
    assert_eq!(
        AstGuard::verify(js_insuff).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // JS/TS sufficient guard for 2 -> PASS
    let js_ok2 =
        "function f(xs) { if (xs.length >= 2) { const [a, b] = xs; return b; } return 0; }\n";
    assert!(AstGuard::verify(js_ok2).passed);

    // JS/TS rest-only, defaulted, or literal RHS -> PASS
    assert!(AstGuard::verify("function f(xs) { const [...rest] = xs; return rest; }\n").passed);
    assert!(AstGuard::verify("function f(xs) { const [a = 0] = xs; return a; }\n").passed);
    assert!(AstGuard::verify("function f() { const [a, b] = [1, 2]; return a + b; }\n").passed);

    // Python starred unpacking unguarded -> FAIL
    let py_bad = "def f(xs):\n    a, *rest = xs\n    return a\n";
    assert_eq!(
        AstGuard::verify(py_bad).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // Python starred unpacking guarded -> PASS
    let py_ok = "def f(xs):\n    if xs:\n        a, *rest = xs\n        return a\n    return 0\n";
    assert!(
        AstGuard::verify(py_ok).passed,
        "Guarded Python starred unpacking should pass"
    );

    // Python insufficient guard (needs 2, only truthiness) -> FAIL
    let py_insuff =
        "def f(xs):\n    if xs:\n        a, b, *rest = xs\n        return b\n    return 0\n";
    assert_eq!(
        AstGuard::verify(py_insuff).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // Python sufficient guard for 2 -> PASS
    let py_ok2 = "def f(xs):\n    if len(xs) >= 2:\n        a, b, *rest = xs\n        return b\n    return 0\n";
    assert!(AstGuard::verify(py_ok2).passed);
}

#[test]
fn test_dogfood_batch_a_const_len_enumerate_and_max_pos_clamp() {
    // 1. Named `const HEADER_SIZE: usize = 20;` guard (in-bounds passes, OOB fails)
    let const_ok = "const HEADER_SIZE: usize = 20;\npub fn parse(bytes: &[u8]) -> Result<u8, ()> {\n    if bytes.len() < HEADER_SIZE { return Err(()); }\n    Ok(bytes[19])\n}\n";
    assert!(
        AstGuard::verify(const_ok).passed,
        "In-bounds const length guard should pass"
    );

    let const_oob = "const HEADER_SIZE: usize = 20;\npub fn parse(bytes: &[u8]) -> Result<u8, ()> {\n    if bytes.len() < HEADER_SIZE { return Err(()); }\n    Ok(bytes[20])\n}\n";
    assert_eq!(
        AstGuard::verify(const_oob).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // 2. `for (i, x) in xs.iter().enumerate()` (same collection passes, wrong collection fails)
    let enum_ok = "pub fn sum_idx(xs: &[i32]) -> i32 {\n    let mut s = 0;\n    for (i, _x) in xs.iter().enumerate() { s += xs[i]; }\n    s\n}\n";
    assert!(
        AstGuard::verify(enum_ok).passed,
        "xs.iter().enumerate() indexing xs[i] should pass"
    );

    let enum_bad = "pub fn wrong_idx(xs: &[i32], ys: &[i32]) -> i32 {\n    let mut s = 0;\n    for (i, _x) in ys.iter().enumerate() { s += xs[i]; }\n    s\n}\n";
    assert_eq!(
        AstGuard::verify(enum_bad).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // 3. Function-scoped `.max(1.0)` clamp (`.max(1.0)` passes, `.max(0.0)` fails)
    let div_ok = "pub fn score(x: f32, doc_len: f32) -> f32 {\n    let avg_dl = x.max(1.0);\n    let a = 1.0;\n    let b = 2.0;\n    let c = 3.0;\n    let d = 4.0;\n    let e = 5.0;\n    let _ = a + b + c + d + e;\n    doc_len / avg_dl\n}\n";
    assert!(
        AstGuard::verify(div_ok).passed,
        "Divisor clamped with .max(1.0) should pass"
    );

    let div_bad = "pub fn score_bad(x: f32, doc_len: f32) -> f32 {\n    let avg_dl = x.max(0.0);\n    doc_len / avg_dl\n}\n";
    assert_eq!(
        AstGuard::verify(div_bad).violation,
        Some(ViolationKind::DivisionByZero)
    );
}

#[test]
fn test_batch_b_split_at_unwrap_chains_and_safe_patterns() {
    // 1. Unguarded split_at(K) -> FAIL; guarded -> PASS; insufficient guard -> FAIL
    let split_bad = "pub fn head(xs: &[u8]) -> (&[u8], &[u8]) { xs.split_at(1) }\n";
    assert_eq!(
        AstGuard::verify(split_bad).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    let split_ok = "pub fn head_ok(xs: &[u8]) -> Option<&[u8]> {\n    if xs.len() >= 1 { return Some(xs.split_at(1).0); }\n    None\n}\n";
    assert!(AstGuard::verify(split_ok).passed);

    let split_insuff = "pub fn two_bad(xs: &[u8]) -> Option<&[u8]> {\n    if !xs.is_empty() { return Some(xs.split_at(2).0); }\n    None\n}\n";
    assert_eq!(
        AstGuard::verify(split_insuff).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // 2. Panic-prone unwrap / expect chains -> FAIL
    assert_eq!(
        AstGuard::verify("pub fn f(xs: &[i32]) -> i32 { *xs.get(0).unwrap() }\n").violation,
        Some(ViolationKind::UnsafeUnwrap)
    );
    assert_eq!(
        AstGuard::verify("pub fn f(xs: &[i32]) -> &[i32] { xs.chunks(2).next().unwrap() }\n")
            .violation,
        Some(ViolationKind::UnsafeUnwrap)
    );
    assert_eq!(
        AstGuard::verify("pub fn f(x: Option<i32>) -> i32 { x.expect(\"missing\") }\n").violation,
        Some(ViolationKind::UnsafeUnwrap)
    );

    // 3. Safe patterns -> PASS
    assert!(AstGuard::verify("pub fn f(xs: &[i32]) -> i32 { *xs.get(0).unwrap_or(&0) }\n").passed);
    assert!(
        AstGuard::verify(
            "pub fn f(xs: &[i32]) -> i32 { if let Some(&x) = xs.get(0) { x } else { 0 } }\n"
        )
        .passed
    );
}
