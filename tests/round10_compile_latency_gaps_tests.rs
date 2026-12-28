use locus_engine::guard::AstGuard;
use locus_engine::types::ViolationKind;

#[test]
fn test_raw_pointer_method_family_and_ub_intrinsics() {
    let unsafe_cases = [
        "pub fn f(p: *const u8) -> *const u8 { p.wrapping_byte_add(4) }\n",
        "pub fn f(p: *const u8) -> *const u8 { p.wrapping_byte_sub(4) }\n",
        "pub fn f(p: *const u8) -> *const u8 { p.wrapping_byte_offset(4) }\n",
        "pub fn f(p: *const u8, q: *const u8) -> isize { p.offset_from(q) }\n",
        "pub fn f(p: *const u8, q: *const u8) -> isize { p.byte_offset_from(q) }\n",
        "pub fn f(p: *const u8) -> u8 { p.read_volatile() }\n",
        "pub fn f(p: *mut u8, v: u8) { p.write_unaligned(v); }\n",
        "pub fn f() -> u64 { std::mem::zeroed() }\n",
        "pub fn f(m: std::mem::MaybeUninit<u64>) -> u64 { m.assume_init() }\n",
        "pub fn f(p: *const u8) -> *const [u8] { std::ptr::slice_from_raw_parts(p, 4) }\n",
    ];
    for code in unsafe_cases {
        let rep = AstGuard::verify(code);
        assert_eq!(
            rep.violation,
            Some(ViolationKind::UnsafeBlock),
            "Expected UnsafeBlock for:\n{}\nGot: {:?}",
            code,
            rep
        );
    }

    // Safe lookalikes (including `fn add` which previously triggered latency regression)
    assert!(AstGuard::verify("pub fn add(a: i32, b: i32) -> i32 { a + b }\n").passed);
    assert!(AstGuard::verify("pub fn f(x: u32) -> u32 { x.wrapping_add(1) }\n").passed);
}

#[test]
fn test_enumerate_offset_indexing_flagged_and_guarded_passes() {
    // 1. Unprotected xs[i + 1] inside enumerate panics on last iteration -> FAIL
    let bad_enum = "pub fn f(xs: &[i32]) -> i32 {\n    let mut s = 0;\n    for (i, _x) in xs.iter().enumerate() { s += xs[i + 1]; }\n    s\n}\n";
    assert_eq!(
        AstGuard::verify(bad_enum).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // 2. Outer `xs.len() > 1` does NOT prove `i + 1 < xs.len()` on the last iteration -> STILL FAIL
    let bad_outer_len = "pub fn f(xs: &[i32]) -> i32 {\n    let mut s = 0;\n    if xs.len() > 1 {\n        for (i, _x) in xs.iter().enumerate() { s += xs[i + 1]; }\n    }\n    s\n}\n";
    assert_eq!(
        AstGuard::verify(bad_outer_len).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // 3. Explicit inner guard `if i + 1 < xs.len()` -> PASS
    let ok_inner = "pub fn f(xs: &[i32]) -> i32 {\n    let mut s = 0;\n    for (i, _x) in xs.iter().enumerate() {\n        if i + 1 < xs.len() { s += xs[i + 1]; }\n    }\n    s\n}\n";
    assert!(
        AstGuard::verify(ok_inner).passed,
        "Explicit `i + 1 < xs.len()` guard should pass"
    );

    // 4. Plain `xs[i]` inside enumerate still passes
    let ok_plain = "pub fn f(xs: &[i32]) -> i32 {\n    let mut s = 0;\n    for (i, _x) in xs.iter().enumerate() { s += xs[i]; }\n    s\n}\n";
    assert!(AstGuard::verify(ok_plain).passed);
}

#[test]
fn test_nested_destructuring_slice_ranges_and_const_as_usize() {
    // 1. Nested JS destructuring: unguarded -> FAIL; guarded -> PASS
    let nested_bad = "function f(xs) { const [[a]] = xs; return a; }\n";
    assert_eq!(
        AstGuard::verify(nested_bad).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );
    let nested_ok = "function f(xs) { if (xs.length) { const [[a]] = xs; return a; } return 0; }\n";
    assert!(AstGuard::verify(nested_ok).passed);

    // 2. Slice-range `&xs[..K]` and `&xs[..=K]`: unguarded & insufficient -> FAIL; guarded -> PASS
    let slice_bad = "pub fn f(xs: &[u8]) -> &[u8] { &xs[..2] }\n";
    assert_eq!(
        AstGuard::verify(slice_bad).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    let slice_insuff =
        "pub fn f(xs: &[u8]) -> &[u8] {\n    if xs.len() >= 1 { return &xs[..2]; }\n    &[]\n}\n";
    assert_eq!(
        AstGuard::verify(slice_insuff).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    let slice_ok =
        "pub fn f(xs: &[u8]) -> &[u8] {\n    if xs.len() >= 2 { return &xs[..2]; }\n    &[]\n}\n";
    assert!(AstGuard::verify(slice_ok).passed);

    let slice_incl_bad =
        "pub fn f(xs: &[u8]) -> &[u8] {\n    if xs.len() >= 2 { return &xs[..=2]; }\n    &[]\n}\n";
    assert_eq!(
        AstGuard::verify(slice_incl_bad).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    let slice_incl_ok =
        "pub fn f(xs: &[u8]) -> &[u8] {\n    if xs.len() >= 3 { return &xs[..=2]; }\n    &[]\n}\n";
    assert!(AstGuard::verify(slice_incl_ok).passed);

    // 3. Non-usize const with `as usize` cast
    let const_cast_ok = "const N: u32 = 3;\npub fn f(b: &[u8]) -> u8 {\n    if b.len() < N as usize { return 0; }\n    b[2]\n}\n";
    assert!(AstGuard::verify(const_cast_ok).passed);

    let const_cast_oob = "const N: u32 = 3;\npub fn f(b: &[u8]) -> u8 {\n    if b.len() < N as usize { return 0; }\n    b[3]\n}\n";
    assert_eq!(
        AstGuard::verify(const_cast_oob).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );
}

#[test]
fn test_library_panic_todo_unimplemented_flagged_and_main_allowed() {
    assert_eq!(
        AstGuard::verify("pub fn f() { panic!(\"boom\"); }\n").violation,
        Some(ViolationKind::UnsafeUnwrap)
    );
    assert_eq!(
        AstGuard::verify("pub fn f() { todo!(); }\n").violation,
        Some(ViolationKind::UnsafeUnwrap)
    );
    assert_eq!(
        AstGuard::verify("pub fn f() { unimplemented!(); }\n").violation,
        Some(ViolationKind::UnsafeUnwrap)
    );
    // Allowed in fn main(), #[cfg(test)], and inside strings/comments
    assert!(AstGuard::verify("fn main() { panic!(\"fatal cli error\"); }\n").passed);
    assert!(AstGuard::verify("pub fn ok() -> &'static str { \"panic!(not real)\" }\n#[cfg(test)]\nmod tests { fn t() { panic!(\"ok\"); } }\n").passed);
}

#[test]
fn test_dogfood_else_chain_is_empty_guard_pass_and_negative_fail() {
    // 1. `if words.is_empty() { ... } else { words[0] }` and `else if words[0]...` -> PASS
    let else_ok = "pub fn first(words: &[i32]) -> i32 {\n    if words.is_empty() { 0 } else { words[0] }\n}\n";
    assert!(AstGuard::verify(else_ok).passed);

    let else_if_ok = "pub fn pick(words: &[i32]) -> i32 {\n    if words.is_empty() { 0 } else if words[0] > 0 { words[0] } else { 1 }\n}\n";
    assert!(AstGuard::verify(else_if_ok).passed);

    // 2. Accessing inside the `is_empty()` branch -> FAIL
    let empty_branch_bad =
        "pub fn bad(words: &[i32]) -> i32 {\n    if words.is_empty() { words[0] } else { 0 }\n}\n";
    assert_eq!(
        AstGuard::verify(empty_branch_bad).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    // 3. Insufficient length in else branch (`words[1]` when only `>= 1` proved) -> FAIL
    let insuff_else_bad =
        "pub fn bad2(words: &[i32]) -> i32 {\n    if words.is_empty() { 0 } else { words[1] }\n}\n";
    assert_eq!(
        AstGuard::verify(insuff_else_bad).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );
}
