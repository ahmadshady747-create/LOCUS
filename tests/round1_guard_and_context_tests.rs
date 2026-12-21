//! Round 1 integration tests:
//! 1. ARRAY_OOB guard recognition (positive guarded cases AND negative unguarded probes).
//! 2. Context redesign (FullFilePlusLocus, ExactVerbatimSlice, exact-text guarantee,
//!    relevance ranking, token-budget awareness, multiline Python signatures, MCP round-trip).
//! 3. CST Lexer robustness on non-ASCII UTF-8 and malformed trailing-backslash strings.

use locus_engine::cst::{parse_to_cst, to_lossless_text};
use locus_engine::guard::LoopBoundTracker;
use locus_engine::mcp::handle_json_rpc_message;
use locus_engine::{
    AstGuard, ContextMode, ContextSlicer, Language, ViolationKind, DEFAULT_CONTEXT_TOKEN_BUDGET,
};
use serde_json::Value;

// ===========================================================================
// 1. ARRAY_OOB Guard Recognition — Guarded cases (MUST PASS)
// ===========================================================================

#[test]
fn test_oob_python_truthiness_if_xs() {
    let code = r#"
def head(xs):
    if xs:
        return xs[0]
    return None
"#;
    assert_eq!(LoopBoundTracker::check_array_bounds(code), None);
}

#[test]
fn test_oob_python_single_line_if_xs() {
    let code = "def head(xs):\n    if xs: return xs[0]\n    return None\n";
    assert_eq!(LoopBoundTracker::check_array_bounds(code), None);
}

#[test]
fn test_oob_python_early_return_if_not_xs() {
    let code = r#"
def head_and_tail(xs):
    if not xs:
        return None
    return (xs[0], xs[-1])
"#;
    assert_eq!(LoopBoundTracker::check_array_bounds(code), None);
}

#[test]
fn test_oob_python_len_guards_and_early_exit() {
    let code = r#"
def second_item(xs):
    if len(xs) < 2:
        return None
    return xs[1]

def third_item(ys):
    if len(ys) > 2:
        return ys[2]
    return None
"#;
    assert_eq!(LoopBoundTracker::check_array_bounds(code), None);
}

#[test]
fn test_oob_python_try_except_index_error() {
    let code = r#"
def safe_get(xs, i):
    try:
        return xs[i]
    except IndexError:
        return None
"#;
    assert_eq!(LoopBoundTracker::check_array_bounds(code), None);
}

#[test]
fn test_oob_python_for_range_len_and_alias() {
    let code = r#"
def sum_pairs(arr):
    total = 0
    for i in range(len(arr)):
        total += arr[i]
    n = len(arr)
    for j in range(1, n):
        total += arr[j]
    return total
"#;
    assert_eq!(LoopBoundTracker::check_array_bounds(code), None);
}

#[test]
fn test_oob_python_typing_generics_not_flagged() {
    let code = r#"
def process(items: list[int], mapping: dict[str, int]) -> Optional[int]:
    if items:
        return items[0]
    return None
"#;
    assert_eq!(LoopBoundTracker::check_array_bounds(code), None);
}

#[test]
fn test_oob_rust_nonempty_early_return_and_match() {
    let code = r#"
pub fn first_early(xs: &[i32]) -> i32 {
    if xs.is_empty() {
        return 0;
    }
    xs[0]
}

pub fn first_match(xs: &[i32]) -> i32 {
    match xs.len() {
        0 => 0,
        _ => xs[0],
    }
}

pub fn match_guard_idx(xs: &[i32], idx: usize) -> i32 {
    match idx {
        i if i < xs.len() => xs[i],
        _ => 0,
    }
}
"#;
    assert_eq!(LoopBoundTracker::check_array_bounds(code), None);
}

#[test]
fn test_oob_pilot_humaneval_96_sieve_known_size_vec() {
    let code = r#"
pub fn count_up_to(n: usize) -> Vec<usize> {
    if n <= 2 {
        return vec![];
    }
    let mut is_prime = vec![true; n];
    is_prime[0] = false;
    is_prime[1] = false;
    let mut primes = Vec::new();
    for i in 2..is_prime.len() {
        if is_prime[i] {
            primes.push(i);
        }
    }
    primes
}
"#;
    let rep = AstGuard::verify(code);
    assert!(
        rep.passed,
        "Guarded sieve must pass AstGuard, got: {:?}",
        rep.violations
    );
}

#[test]
fn test_oob_pilot_humaneval_40_nested_loops_and_two_pointers() {
    let code = r#"
pub fn triples_sum_to_zero(nums: &[i32]) -> bool {
    if nums.len() < 3 {
        return false;
    }
    let mut sorted = nums.to_vec();
    sorted.sort();
    for i in 0..sorted.len() {
        let mut left = i + 1;
        let mut right = sorted.len() - 1;
        while left < right {
            let sum = sorted[i] + sorted[left] + sorted[right];
            if sum == 0 {
                return true;
            } else if sum < 0 {
                left += 1;
            } else {
                right -= 1;
            }
        }
    }
    false
}
"#;
    let rep = AstGuard::verify(code);
    assert!(
        rep.passed,
        "Nested loop + two-pointer guarded indexing must pass, got: {:?}",
        rep.violations
    );
}

#[test]
fn test_oob_known_size_literals_pass() {
    let rust_lit = r#"
pub fn fixed() -> i32 {
    let arr = [10, 20, 30];
    arr[0] + arr[2]
}
"#;
    assert_eq!(LoopBoundTracker::check_array_bounds(rust_lit), None);

    let py_repeat = "def make():\n    buf = [0] * 4\n    return buf[3]\n";
    assert_eq!(LoopBoundTracker::check_array_bounds(py_repeat), None);
}

// ===========================================================================
// 2. ARRAY_OOB Negative Probes — Unguarded cases (MUST STILL FAIL)
// ===========================================================================

#[test]
fn test_oob_unguarded_index_still_fails() {
    let rust_bad = "pub fn f(xs: &[i32]) -> i32 { xs[0] }";
    let rep = AstGuard::verify(rust_bad);
    assert!(!rep.passed);
    assert_eq!(rep.violation, Some(ViolationKind::ArrayOutOfBounds));

    let py_bad = "def f(xs):\n    return xs[0]\n";
    assert!(LoopBoundTracker::check_array_bounds(py_bad).is_some());
}

#[test]
fn test_oob_wrong_variable_guard_still_fails() {
    let bad = r#"
pub fn f(xs: &[i32], ys: &[i32]) -> i32 {
    if !ys.is_empty() {
        return xs[0];
    }
    0
}
"#;
    assert!(LoopBoundTracker::check_array_bounds(bad).is_some());
}

#[test]
fn test_oob_insufficient_length_guard_still_fails() {
    let bad_guard = r#"
pub fn f(xs: &[i32]) -> i32 {
    if xs.len() > 0 {
        return xs[1];
    }
    0
}
"#;
    assert!(LoopBoundTracker::check_array_bounds(bad_guard).is_some());

    let bad_lit = "pub fn f() -> i32 { let a = [1, 2]; a[2] }";
    assert!(LoopBoundTracker::check_array_bounds(bad_lit).is_some());
}

#[test]
fn test_oob_python_wrong_loop_index_still_fails() {
    let bad = r#"
def f(arr, j):
    for i in range(len(arr)):
        x = arr[j]
    return x
"#;
    assert!(LoopBoundTracker::check_array_bounds(bad).is_some());
}

// ===========================================================================
// 3. Context Redesign — Full-File-Plus-LOCUS & Exact-Text Guarantee
// ===========================================================================

#[test]
fn test_context_full_file_plus_locus_preserves_entire_file_and_exact_excerpt() {
    let py_source = r#"# Copyright header line 1
# Copyright header line 2
# Copyright header line 3
# Copyright header line 4
# Copyright header line 5
# Copyright header line 6
# Copyright header line 7
# Copyright header line 8
# Copyright header line 9
# Copyright header line 10
# Copyright header line 11
# Copyright header line 12
# Copyright header line 13
# Copyright header line 14
# Copyright header line 15
# Copyright header line 16
import os
from pathlib import Path

class Blueprint:
    def __init__(
        self,
        name: str,
        import_name: str,
    ) -> None:
        if not name:
            raise ValueError("'name' may not be empty.")
        self.name = name
        self.import_name = import_name

    def route(self, rule: str) -> str:
        return f"{self.name}:{rule}"
"#;

    let pkg = ContextSlicer::prepare_context(
        py_source,
        Some("Blueprint.__init__"),
        2,
        Language::Python,
        DEFAULT_CONTEXT_TOKEN_BUDGET,
        ContextMode::FullFilePlusLocus,
    );

    assert_eq!(pkg.context_mode, ContextMode::FullFilePlusLocus);
    assert!(pkg.full_file_included);
    assert_eq!(pkg.full_source.as_deref(), Some(py_source));
    assert!(pkg.exact_text_verified);

    let excerpt = pkg.focus_excerpt.expect("focus_excerpt must be present");
    assert!(
        py_source.contains(&excerpt),
        "focus_excerpt must be an exact verbatim substring of source"
    );
    assert!(excerpt.contains("    def __init__("));
    assert!(excerpt.contains("self.import_name = import_name"));
}

#[test]
fn test_context_budget_fallback_exact_verbatim_slice_and_ranking() {
    let mut py_source = String::from("# Header\n");
    for i in 0..20 {
        py_source.push_str(&format!("# doc line {i}\n"));
    }
    py_source.push_str("import math\nfrom collections import defaultdict\n\n");
    for i in 0..35 {
        py_source.push_str(&format!(
            "def unrelated_helper_{i}(v: int) -> int:\n    return v * {i}\n\n"
        ));
    }
    py_source.push_str(
        "def solve_bug(xs: list) -> int:\n    if not xs:\n        return 0\n    return xs[0]\n",
    );

    let slice = ContextSlicer::slice_with_budget(
        &py_source,
        "solve_bug",
        2,
        Language::Python,
        140,
        ContextMode::FullFilePlusLocus,
    );

    assert_eq!(slice.context_mode, ContextMode::ExactVerbatimSlice);
    assert!(!slice.full_file_included);
    assert!(slice.exact_text_verified);
    assert!(slice.sliced_code.contains("import math"));
    assert!(slice
        .sliced_code
        .contains("from collections import defaultdict"));
    assert!(slice
        .sliced_code
        .contains("def solve_bug(xs: list) -> int:"));
    assert!(slice.sliced_code.contains("return xs[0]"));
    assert!(!slice.relevance_ranked_symbols.is_empty());
    assert_eq!(slice.relevance_ranked_symbols[0].name, "solve_bug");
}

#[test]
fn test_mcp_prepare_context_returns_full_file_and_exact_verification() {
    let req = r#"{
        "jsonrpc": "2.0",
        "id": 901,
        "method": "tools/call",
        "params": {
            "name": "prepare_context",
            "arguments": {
                "target_file": "src/lib.rs",
                "symbol": "SymbolGraph",
                "budget": 12000
            }
        }
    }"#;
    let resp = handle_json_rpc_message(req).expect("MCP response expected");
    let parsed: Value = serde_json::from_str(&resp).unwrap();
    let text = parsed["result"]["content"][0]["text"].as_str().unwrap();
    let payload: Value = serde_json::from_str(text).unwrap();

    assert_eq!(payload["context_mode"], "full_file_plus_locus");
    assert_eq!(payload["full_file_included"], true);
    assert_eq!(payload["exact_text_verified"], true);
    assert!(payload["full_file"]
        .as_str()
        .unwrap()
        .contains("pub mod slice;"));
    assert_eq!(payload["token_budget"], 12000);
}

// ===========================================================================
// 4. CST Lexer Robustness — Non-ASCII UTF-8 & Malformed Strings
// ===========================================================================

#[test]
fn test_cst_lexer_handles_unicode_and_malformed_strings_without_panic() {
    let unicode_py = "def مرحبا(π):\n    # تعليق 🎉\n    return π\n";
    let tree = parse_to_cst(unicode_py);
    assert_eq!(to_lossless_text(&tree), unicode_py);

    let trailing_bs_double = "let s = \"unterminated\\";
    let tree2 = parse_to_cst(trailing_bs_double);
    assert_eq!(to_lossless_text(&tree2), trailing_bs_double);

    let trailing_bs_single = "const s = 'unterminated\\";
    let tree3 = parse_to_cst(trailing_bs_single);
    assert_eq!(to_lossless_text(&tree3), trailing_bs_single);

    let unclosed_block = "fn x() { /* unclosed comment";
    let tree4 = parse_to_cst(unclosed_block);
    assert_eq!(to_lossless_text(&tree4), unclosed_block);
}
