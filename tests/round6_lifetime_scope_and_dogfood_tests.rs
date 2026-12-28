//! Round 6 integration tests:
//! - Item 1: Lifetime-safe string/comment lexing across UnsafeBlock, DivisionByZero,
//!   UnsafeUnwrap, and ArrayOutOfBounds (including `'static`, `'a`, and real char literals `'x'`, `'\''`).
//! - Item 2: `process::exit` / `process::abort` allowance scoped strictly to `fn main()`'s body span
//!   (exit-after-main and exit-before-main both flagged).
//! - Item 3: Inline parenthesized symbolic zero divisors (`x % (a - a)`, `x / (a * 0)`, `x / (0 * a)`)
//!   while keeping `x / (a - b)` passing.
//! - Item 4: Bidirectional alias guard transfer (`let ys = xs; if !ys.is_empty() { xs[0] }`) with
//!   mutation invalidation still winning.
//! - Batch A: `mem::forget`, `Box::leak`, `process::abort`, and raw pointer `.offset(`.
//! - Batch B: Dogfooding self-check across LOCUS's own `src/` tree (zero panics + per-rule breakdown).

use std::collections::BTreeMap;
use std::path::Path;

use locus_engine::guard::{AstGuard, GatePolicy, RuleMask, RuleRunner};
use locus_engine::types::ViolationKind;

#[test]
fn test_lifetime_before_unsafe_from_raw_parts_and_ptr_read() {
    let raw_parts =
        "pub fn f(p: *const u8, n: usize) -> &'static [u8] { std::slice::from_raw_parts(p, n) }\n";
    let r1 = AstGuard::verify(raw_parts);
    assert_eq!(
        r1.violation,
        Some(ViolationKind::UnsafeBlock),
        "Lifetime `'static` on same line must NOT mask from_raw_parts: {:?}",
        r1
    );

    let ptr_read = "pub fn f<'a>(p: *const i32) -> i32 { std::ptr::read(p) }\n";
    let r2 = AstGuard::verify(ptr_read);
    assert_eq!(
        r2.violation,
        Some(ViolationKind::UnsafeBlock),
        "Lifetime `'a` on same line must NOT mask std::ptr::read: {:?}",
        r2
    );
}

#[test]
fn test_lifetime_before_div_by_zero_unwrap_and_array_oob() {
    let div_code = "pub fn f<'a>(x: i32, d: i32) -> i32 { x / d }\n";
    let r1 = AstGuard::verify(div_code);
    assert_eq!(
        r1.violation,
        Some(ViolationKind::DivisionByZero),
        "Lifetime `'a` on same line must NOT mask DivisionByZero: {:?}",
        r1
    );

    let unwrap_code = "pub fn f<'a>(x: Option<&'a i32>) -> &'a i32 { x.unwrap() }\n";
    let r2 = AstGuard::verify(unwrap_code);
    assert_eq!(
        r2.violation,
        Some(ViolationKind::UnsafeUnwrap),
        "Lifetime `'a` on same line must NOT mask UnsafeUnwrap: {:?}",
        r2
    );

    let oob_code = "pub fn f<'a>(xs: &'a [i32]) -> i32 { xs[0] }\n";
    let r3 = AstGuard::verify(oob_code);
    assert_eq!(
        r3.violation,
        Some(ViolationKind::ArrayOutOfBounds),
        "Lifetime `'a` on same line must NOT mask ArrayOutOfBounds: {:?}",
        r3
    );
}

#[test]
fn test_char_literals_still_handled_correctly_alongside_violations_and_strings() {
    let char_then_div = "pub fn f(x: i32, d: i32) -> (char, i32) { let c = 'x'; (c, x / d) }\n";
    let r1 = AstGuard::verify(char_then_div);
    assert_eq!(
        r1.violation,
        Some(ViolationKind::DivisionByZero),
        "Char literal `'x'` before `x / d` must not mask DivisionByZero: {:?}",
        r1
    );

    let escaped_char = "pub fn ok_char() -> char { let c = '\\''; c }\n";
    let r2 = AstGuard::verify(escaped_char);
    assert!(
        r2.passed,
        "Valid escaped char literal must pass: {:?}",
        r2.violations
    );

    let lifetime_and_string =
        "pub fn ok_str() -> &'static str { \"std::slice::from_raw_parts(p, n)\" }\n";
    let r3 = AstGuard::verify(lifetime_and_string);
    assert!(
        r3.passed,
        "from_raw_parts inside string literal after `'static` must still pass: {:?}",
        r3.violations
    );
}

#[test]
fn test_process_exit_and_abort_scoped_strictly_to_fn_main() {
    let exit_after_main =
        "fn main() { println!(\"hi\"); }\npub fn g() { std::process::exit(1); }\n";
    let r1 = AstGuard::verify(exit_after_main);
    assert_eq!(
        r1.violation,
        Some(ViolationKind::ResourceDescriptorLeak),
        "process::exit after fn main() must be flagged: {:?}",
        r1
    );

    let exit_before_main =
        "pub fn g() { std::process::exit(1); }\nfn main() { println!(\"hi\"); }\n";
    let r2 = AstGuard::verify(exit_before_main);
    assert_eq!(
        r2.violation,
        Some(ViolationKind::ResourceDescriptorLeak),
        "process::exit before fn main() must be flagged: {:?}",
        r2
    );

    let lib_abort = "pub fn g() { std::process::abort(); }\n";
    let r3 = AstGuard::verify(lib_abort);
    assert_eq!(
        r3.violation,
        Some(ViolationKind::ResourceDescriptorLeak),
        "process::abort in library code must be flagged: {:?}",
        r3
    );

    let inside_main = "fn main() { std::process::exit(0); }\n";
    let r4 = AstGuard::verify(inside_main);
    assert!(
        r4.passed,
        "process::exit inside fn main() body must pass: {:?}",
        r4.violations
    );
}

#[test]
fn test_inline_parenthesized_symbolic_zero_rejected_while_a_minus_b_passes() {
    let bad_cases = [
        "pub fn f1(x: i32, a: i32) -> i32 { x % (a - a) }\n",
        "pub fn f2(x: i32, a: i32) -> i32 { x / (a * 0) }\n",
        "pub fn f3(x: i32, a: i32) -> i32 { x / (0 * a) }\n",
    ];
    for code in bad_cases {
        let rep = AstGuard::verify(code);
        assert_eq!(
            rep.violation,
            Some(ViolationKind::DivisionByZero),
            "Inline symbolic zero must fail:\n{}\nGot: {:?}",
            code,
            rep
        );
    }

    let ok = "pub fn ok(x: i32, a: i32, b: i32) -> i32 { x / (a - b) }\n";
    let rep_ok = AstGuard::verify(ok);
    assert!(
        rep_ok.passed,
        "`x / (a - b)` should pass: {:?}",
        rep_ok.violations
    );
}

#[test]
fn test_alias_guard_transfer_both_directions_and_mutation_invalidation() {
    // Direction 1: guard on alias `ys`, access on original `xs`
    let dir1 = "pub fn f(xs: &[i32]) -> i32 {\n    let ys = xs;\n    if !ys.is_empty() {\n        return xs[0];\n    }\n    0\n}\n";
    let r1 = AstGuard::verify(dir1);
    assert!(
        r1.passed,
        "Guard on alias `ys` should transfer to `xs`: {:?}",
        r1.violations
    );

    // Direction 2: guard on original `xs`, access on alias `ys`
    let dir2 = "pub fn f(xs: &[i32]) -> i32 {\n    let ys = xs;\n    if !xs.is_empty() {\n        return ys[0];\n    }\n    0\n}\n";
    let r2 = AstGuard::verify(dir2);
    assert!(
        r2.passed,
        "Guard on `xs` should transfer to alias `ys`: {:?}",
        r2.violations
    );

    // Mutation on original invalidates guard on alias
    let mut1 = "pub fn bad1(xs: &mut Vec<i32>) -> i32 {\n    let ys = &mut xs;\n    if !ys.is_empty() {\n        xs.clear();\n        return xs[0];\n    }\n    0\n}\n";
    let r3 = AstGuard::verify(mut1);
    assert_eq!(
        r3.violation,
        Some(ViolationKind::ArrayOutOfBounds),
        "Got: {:?}",
        r3
    );

    // Mutation on alias invalidates guard on alias before access on original
    let mut2 = "pub fn bad2(xs: &mut Vec<i32>) -> i32 {\n    let ys = &mut xs;\n    if !ys.is_empty() {\n        ys.clear();\n        return xs[0];\n    }\n    0\n}\n";
    let r4 = AstGuard::verify(mut2);
    assert_eq!(
        r4.violation,
        Some(ViolationKind::ArrayOutOfBounds),
        "Got: {:?}",
        r4
    );
}

#[test]
fn test_batch_a_mem_forget_box_leak_and_raw_ptr_offset() {
    let forget_code = "pub fn f(g: std::sync::MutexGuard<'_, i32>) { std::mem::forget(g); }\n";
    let r1 = AstGuard::verify(forget_code);
    assert_eq!(
        r1.violation,
        Some(ViolationKind::ResourceDescriptorLeak),
        "Got: {:?}",
        r1
    );

    let box_leak = "pub fn f(b: Box<i32>) -> &'static mut i32 { Box::leak(b) }\n";
    let r2 = AstGuard::verify(box_leak);
    assert_eq!(
        r2.violation,
        Some(ViolationKind::ResourceDescriptorLeak),
        "Got: {:?}",
        r2
    );

    let ptr_offset = "pub fn f(p: *const i32) -> *const i32 { p.offset(1) }\n";
    let r3 = AstGuard::verify(ptr_offset);
    assert_eq!(
        r3.violation,
        Some(ViolationKind::UnsafeBlock),
        "Got: {:?}",
        r3
    );
}

#[test]
fn test_dogfood_locus_src_tree_violation_report() {
    fn collect_rs_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    collect_rs_files(&p, out);
                } else if p.extension().and_then(|e| e.to_str()) == Some("rs") {
                    out.push(p);
                }
            }
        }
    }

    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rs_files(&src_dir, &mut files);
    files.sort();
    assert!(!files.is_empty(), "Expected Rust files under src/");

    let mut strict_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut balanced_blocking_files = 0usize;
    let mut strict_blocking_files = 0usize;

    let strict_policy = GatePolicy::strict();
    let balanced_policy = GatePolicy::balanced();

    for file in &files {
        let content = std::fs::read_to_string(file).expect("read src file");
        let strict_rep =
            RuleRunner::verify_with_policy(&content, RuleMask::ALL_RULES, &strict_policy);
        if !strict_rep.passed {
            strict_blocking_files += 1;
        }
        for f in strict_rep
            .blocking_violations
            .iter()
            .chain(strict_rep.warnings.iter())
        {
            *strict_counts.entry(format!("{:?}", f.kind)).or_default() += 1;
        }
        let bal_rep =
            RuleRunner::verify_with_policy(&content, RuleMask::ALL_RULES, &balanced_policy);
        if !bal_rep.passed {
            balanced_blocking_files += 1;
        }
    }

    eprintln!(
        "DOGFOOD_REPORT: files={} strict_blocking={} balanced_blocking={} by_rule={:?}",
        files.len(),
        strict_blocking_files,
        balanced_blocking_files,
        strict_counts
    );
}
