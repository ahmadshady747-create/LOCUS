//! Round 7 integration tests:
//! - Item 1: Lifetime-annotated (`<'a>`, `&'static`) and `&mut [T]` slice signatures pass when guarded
//!   and still fail `ARRAY_OOB` when unguarded.
//! - Item 2: Single-line alias guard transfer (both directions) + single-line mutation invalidation.
//! - Item 3: Raw pointer arithmetic (`*p.add(1)`, `p.add(1)`, `*p.sub(1)`, `p.wrapping_add(1)`,
//!   `p.wrapping_sub(1)`, `p.wrapping_offset(1)`) flagged while safe types (`u32::wrapping_add`,
//!   `Duration::add`) pass.
//! - Item 4: `std::mem::ManuallyDrop::new(x)` flagged as `ResourceDescriptorLeak`.
//! - Batch A: Dogfood false-positive reduction pairs (`if i < len` length alias, `for i in 0..K`
//!   against known-size `[0u32; N]`) with guarded-pass + unguarded-fail assertions.
//! - Batch B: False-negative hunt round 5 (`// #[cfg(test)]` smuggling, `// r#"` smuggling,
//!   multiline-split `x /\n0`, `xs\n[0]`, `x.\nunwrap()`, `macro_rules!` bodies, byte strings).

use locus_engine::guard::AstGuard;
use locus_engine::types::ViolationKind;

#[test]
fn test_lifetime_and_mut_slice_signatures_guarded_pass_and_unguarded_fail() {
    let guarded_cases = [
        // Single-line lifetime param
        "pub fn f<'a>(xs: &'a [i32]) -> i32 { if !xs.is_empty() { return xs[0]; } 0 }\n",
        // Multi-line lifetime param
        "pub fn f<'a>(xs: &'a [i32]) -> i32 {\n    if !xs.is_empty() {\n        return xs[0];\n    }\n    0\n}\n",
        // &'static slice
        "pub fn f(xs: &'static [i32]) -> i32 { if !xs.is_empty() { return xs[0]; } 0 }\n",
        // &mut slice
        "pub fn f(xs: &mut [i32]) -> i32 { if !xs.is_empty() { return xs[0]; } 0 }\n",
        // Vec param
        "pub fn f(xs: &Vec<i32>) -> i32 { if !xs.is_empty() { return xs[0]; } 0 }\n",
    ];
    for code in guarded_cases {
        let rep = AstGuard::verify(code);
        assert!(
            rep.passed,
            "Guarded slice/Vec signature should pass:\n{}\nGot: {:?}",
            code, rep.violations
        );
    }

    let unguarded_cases = [
        "pub fn f<'a>(xs: &'a [i32]) -> i32 { xs[0] }\n",
        "pub fn f(xs: &'static [i32]) -> i32 { xs[0] }\n",
        "pub fn f(xs: &mut [i32]) -> i32 { xs[0] }\n",
        "pub fn f(xs: &Vec<i32>) -> i32 { xs[0] }\n",
    ];
    for code in unguarded_cases {
        let rep = AstGuard::verify(code);
        assert_eq!(
            rep.violation,
            Some(ViolationKind::ArrayOutOfBounds),
            "Unguarded slice/Vec signature must fail ARRAY_OOB:\n{}\nGot: {:?}",
            code,
            rep
        );
    }
}

#[test]
fn test_single_line_alias_guard_transfer_and_mutation_invalidation() {
    let dir1 =
        "pub fn f(xs: &[i32]) -> i32 { let ys = xs; if !ys.is_empty() { return xs[0]; } 0 }\n";
    assert!(
        AstGuard::verify(dir1).passed,
        "Single-line alias guard (ys -> xs) should pass"
    );

    let dir2 =
        "pub fn f(xs: &[i32]) -> i32 { let ys = xs; if !xs.is_empty() { return ys[0]; } 0 }\n";
    assert!(
        AstGuard::verify(dir2).passed,
        "Single-line alias guard (xs -> ys) should pass"
    );

    let mutated = "pub fn f(xs: &mut Vec<i32>) -> i32 { let ys = &mut xs; if !ys.is_empty() { ys.clear(); return xs[0]; } 0 }\n";
    let rep = AstGuard::verify(mutated);
    assert_eq!(
        rep.violation,
        Some(ViolationKind::ArrayOutOfBounds),
        "Single-line alias mutation must invalidate guard: {:?}",
        rep
    );
}

#[test]
fn test_raw_pointer_arithmetic_flagged_and_safe_types_pass() {
    let bad_ptr_cases = [
        "pub fn f(p: *const i32) -> i32 { *p.add(1) }\n",
        "pub fn f(p: *const i32) -> *const i32 { p.add(1) }\n",
        "pub fn f(p: *const i32) -> i32 { *p.sub(1) }\n",
        "pub fn f(p: *const i32) -> *const i32 { p.wrapping_add(1) }\n",
        "pub fn f(p: *const i32) -> *const i32 { p.wrapping_sub(1) }\n",
        "pub fn f(p: *const i32) -> *const i32 { p.wrapping_offset(1) }\n",
    ];
    for code in bad_ptr_cases {
        let rep = AstGuard::verify(code);
        assert_eq!(
            rep.violation,
            Some(ViolationKind::UnsafeBlock),
            "Raw pointer arithmetic must be flagged UnsafeBlock:\n{}\nGot: {:?}",
            code,
            rep
        );
    }

    // Safe non-pointer types using .wrapping_add / .add must NOT be false-flagged
    let safe_cases = [
        "pub fn inc(x: u32) -> u32 { x.wrapping_add(1) }\n",
        "pub fn sum_dur(a: std::time::Duration, b: std::time::Duration) -> std::time::Duration { a.add(b) }\n",
    ];
    for code in safe_cases {
        let rep = AstGuard::verify(code);
        assert!(
            rep.passed,
            "Safe non-pointer arithmetic should pass:\n{}\nGot: {:?}",
            code, rep.violations
        );
    }
}

#[test]
fn test_manually_drop_flagged_as_resource_leak() {
    let code = "pub fn leak_vec(x: Vec<u8>) { let _m = std::mem::ManuallyDrop::new(x); }\n";
    let rep = AstGuard::verify(code);
    assert_eq!(
        rep.violation,
        Some(ViolationKind::ResourceDescriptorLeak),
        "ManuallyDrop::new must be flagged as ResourceDescriptorLeak: {:?}",
        rep
    );
}

#[test]
fn test_dogfood_guarded_patterns_pass_and_unguarded_fail() {
    // 1. Length-alias `if i < len` guard (pass) vs unguarded (fail)
    let len_alias_ok = "pub fn peek(bytes: &[u8], i: usize) -> u8 {\n    let len = bytes.len();\n    if i < len && bytes[i] != 0 {\n        return bytes[i];\n    }\n    0\n}\n";
    assert!(
        AstGuard::verify(len_alias_ok).passed,
        "Guarded `if i < len` should pass"
    );

    let len_alias_bad = "pub fn peek_bad(bytes: &[u8], i: usize) -> u8 {\n    let len = bytes.len();\n    let _ = len;\n    bytes[i]\n}\n";
    assert_eq!(
        AstGuard::verify(len_alias_bad).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // 2. Constant-bounded `for i in 0..K` against known-size array `[0u32; N]` (K <= N pass, K > N fail)
    let const_for_ok = "pub fn fill() -> [u32; 64] {\n    let mut w = [0u32; 64];\n    for i in 0..16 {\n        w[i] = i as u32;\n    }\n    w\n}\n";
    assert!(
        AstGuard::verify(const_for_ok).passed,
        "for i in 0..16 on [0u32; 64] should pass"
    );

    let const_for_oob = "pub fn fill_bad() -> [u32; 8] {\n    let mut w = [0u32; 8];\n    for i in 0..16 {\n        w[i] = i as u32;\n    }\n    w\n}\n";
    assert_eq!(
        AstGuard::verify(const_for_oob).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );
}

#[test]
fn test_batch_b_cfg_test_and_raw_string_smuggling_and_multiline_splits() {
    // 1. `// #[cfg(test)]` comment smuggling must NOT disable rules
    let cfg_smuggle = "// #[cfg(test)]\npub fn f(p: *const i32) -> i32 { unsafe { *p } }\n";
    assert_eq!(
        AstGuard::verify(cfg_smuggle).violation,
        Some(ViolationKind::UnsafeBlock)
    );

    // 2. `// r#"` comment smuggling must NOT disable rules
    let raw_smuggle = "// r#\"\npub fn f(p: *const i32) -> i32 { unsafe { *p } }\n";
    assert_eq!(
        AstGuard::verify(raw_smuggle).violation,
        Some(ViolationKind::UnsafeBlock)
    );

    // 3. Multiline-split violations
    let split_div = "pub fn f(x: i32) -> i32 { x /\n0 }\n";
    assert_eq!(
        AstGuard::verify(split_div).violation,
        Some(ViolationKind::DivisionByZero)
    );

    let split_oob = "pub fn f(xs: &[i32]) -> i32 { xs\n[0] }\n";
    assert_eq!(
        AstGuard::verify(split_oob).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    let split_unwrap = "pub fn f(x: Option<i32>) -> i32 { x.\nunwrap() }\n";
    assert_eq!(
        AstGuard::verify(split_unwrap).violation,
        Some(ViolationKind::UnsafeUnwrap)
    );

    // 4. Macro-wrapped unsafe
    let macro_unsafe = "macro_rules! bad { ($p:expr) => { unsafe { *$p } }; }\n";
    assert_eq!(
        AstGuard::verify(macro_unsafe).violation,
        Some(ViolationKind::UnsafeBlock)
    );

    // 5. Byte string literal must still pass
    let byte_str = "pub fn ok() -> &'static [u8] { b\"unsafe { *p }\" }\n";
    assert!(AstGuard::verify(byte_str).passed);
}
