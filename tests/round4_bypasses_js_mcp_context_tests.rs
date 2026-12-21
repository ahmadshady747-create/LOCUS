//! Round 4 integration tests:
//! - Batch B: False-negative bypass closures (mutation-invalidated guards, inline asm / FFI,
//!   division by zero-assigned variable + assert! bypass removal, return-value taint propagation)
//! - Batch C: JS/TS guard recognition parity (truthiness, optional chaining, early return,
//!   try/catch, known-size arrays) + negative probes
//! - Batch D: MCP protocol depth (all 33 tool schemas, notifications returning None,
//!   unknown method -32601, malformed params per tool)
//! - Batch E: Context engine edge cases (budget smaller than focus excerpt, UTF-8 boundaries,
//!   CRLF files, multi-symbol relevance ranking)

use locus_engine::guard::AstGuard;
use locus_engine::mcp::handle_json_rpc_message;
use locus_engine::slice::{ContextMode, ContextSlicer};
use locus_engine::taint::DataFlowTracker;
use locus_engine::types::{Language, ViolationKind};
use serde_json::Value;

// =========================================================================
// Batch B: False-Negative Bypass Closures
// =========================================================================

#[test]
fn test_guard_invalidated_by_mutation_between_check_and_index() {
    // Rust: guarded by !xs.is_empty(), then cleared before xs[0]
    let rust_mut = r#"
pub fn bad_rust(xs: &mut Vec<i32>) -> i32 {
    if !xs.is_empty() {
        xs.clear();
        return xs[0];
    }
    0
}
"#;
    let r1 = AstGuard::verify(rust_mut);
    assert_eq!(
        r1.violation,
        Some(ViolationKind::ArrayOutOfBounds),
        "xs.clear() between !xs.is_empty() and xs[0] must invalidate guard: {:?}",
        r1
    );

    // Python: guarded by `if xs:`, then popped before xs[0]
    let py_mut =
        "def bad_py(xs):\n    if xs:\n        xs.pop()\n        return xs[0]\n    return 0\n";
    let r2 = AstGuard::verify(py_mut);
    assert_eq!(
        r2.violation,
        Some(ViolationKind::ArrayOutOfBounds),
        "xs.pop() between `if xs:` and xs[0] must invalidate guard: {:?}",
        r2
    );

    // JS: guarded by `if (xs.length)`, then truncated via `xs.length = 0` before xs[0]
    let js_mut = "function badJs(xs) {\n    if (xs.length) {\n        xs.length = 0;\n        return xs[0];\n    }\n    return 0;\n}\n";
    let r3 = AstGuard::verify(js_mut);
    assert_eq!(
        r3.violation,
        Some(ViolationKind::ArrayOutOfBounds),
        "xs.length = 0 between guard and xs[0] must invalidate guard: {:?}",
        r3
    );
}

#[test]
fn test_unsafe_block_catches_inline_asm_and_foreign_extern_blocks() {
    let asm_code = "use std::arch::asm;\npub fn nop() { asm!(\"nop\"); }\n";
    let r1 = AstGuard::verify(asm_code);
    assert_eq!(
        r1.violation,
        Some(ViolationKind::UnsafeBlock),
        "Inline asm! must be caught as UNSAFE_BLOCK: {:?}",
        r1
    );

    let ffi_code = "extern \"C\" {\n    fn raw_c_func(x: i32) -> i32;\n}\n";
    let r2 = AstGuard::verify(ffi_code);
    assert_eq!(
        r2.violation,
        Some(ViolationKind::UnsafeBlock),
        "Foreign extern \"C\" block must be caught as UNSAFE_BLOCK: {:?}",
        r2
    );
}

#[test]
fn test_div_by_zero_rejects_unrelated_assert_and_zero_assigned_divisor() {
    // Unrelated assert!(x > 0) must NOT bypass division by unguarded d
    let unrelated_assert =
        "pub fn div_bad(x: i32, d: i32) -> i32 {\n    assert!(x > 0);\n    x / d\n}\n";
    let r1 = AstGuard::verify(unrelated_assert);
    assert_eq!(
        r1.violation,
        Some(ViolationKind::DivisionByZero),
        "Unrelated assert!(x > 0) must not bypass check_div_by_zero: {:?}",
        r1
    );

    // Divisor explicitly assigned 0 must always be rejected
    let zero_assigned = "pub fn div_zero(x: i32) -> i32 {\n    let d = 0;\n    x / d\n}\n";
    let r2 = AstGuard::verify(zero_assigned);
    assert_eq!(
        r2.violation,
        Some(ViolationKind::DivisionByZero),
        "Division by zero-assigned variable must fail: {:?}",
        r2
    );
}

#[test]
fn test_taint_propagates_through_function_return_values() {
    let code = r#"
function get_input(req) {
    const raw = req.query.q;
    return raw;
}

export async function handle(req, res) {
    const val = get_input(req);
    await db.execute(val);
}
"#;
    let reports = DataFlowTracker::analyze_source("src/ret_taint.ts", "*", code);
    assert!(
        reports.iter().any(|r| !r.is_sanitized),
        "Taint returned from helper function into db.execute(val) must be detected: {:?}",
        reports
    );
}

// =========================================================================
// Batch C: JS/TS Guard Recognition Parity + Negative Probes
// =========================================================================

#[test]
fn test_js_ts_guarded_indexing_positive_parity() {
    let cases = [
        // Truthiness length guard (braced & braceless)
        "function f1(xs) { if (xs.length) { return xs[0]; } return null; }\n",
        "function f2(xs) { if (xs.length) return xs[0]; return null; }\n",
        // Early return on empty
        "function f3(xs) { if (!xs.length) return null; return xs[0]; }\n",
        "function f4(xs) { if (xs.length === 0) return null; return xs[0]; }\n",
        "function f5(xs) { if (xs.length < 2) return null; return xs[1]; }\n",
        // Optional chaining guards
        "function f6(xs) { if (xs?.length) { return xs[0]; } return null; }\n",
        "function f7(xs) { if (!xs?.length) return null; return xs[0]; }\n",
        "function f8(xs) { if (xs?.length >= 2) return xs[1]; return null; }\n",
        // try/catch guard
        "function f9(xs, i) { try { return xs[i]; } catch (e) { return null; } }\n",
        // Known-size JS arrays
        "function f10() { const buf = new Array(4); return buf[3]; }\n",
        "function f11() { const arr = [10, 20, 30]; return arr[2]; }\n",
    ];
    for code in cases {
        let rep = AstGuard::verify(code);
        assert!(
            rep.passed,
            "Guarded JS/TS case should pass AstGuard:\n{}\nGot: {:?}",
            code, rep.violations
        );
    }
}

#[test]
fn test_js_ts_unguarded_and_insufficient_guards_still_fail() {
    let bad_cases = [
        // Wrong variable guarded
        "function wrongVar(xs, ys) { if (ys.length) return xs[0]; return null; }\n",
        // Insufficient length guard (length > 0 does not guarantee index 1)
        "function tooSmall(xs) { if (xs.length > 0) return xs[1]; return null; }\n",
        // Out-of-bounds on known-size Array(4)
        "function oobFixed() { const buf = new Array(4); return buf[4]; }\n",
    ];
    for code in bad_cases {
        let rep = AstGuard::verify(code);
        assert_eq!(
            rep.violation,
            Some(ViolationKind::ArrayOutOfBounds),
            "Unsafe JS/TS case must fail with ARRAY_OOB:\n{}\nGot: {:?}",
            code,
            rep
        );
    }
}

// =========================================================================
// Batch D: MCP Protocol Depth (33 Tool Schemas, Notifications, Errors)
// =========================================================================

#[test]
fn test_mcp_all_33_tool_schemas_valid() {
    let req = r#"{"jsonrpc":"2.0","id":401,"method":"tools/list"}"#;
    let resp: Value = serde_json::from_str(&handle_json_rpc_message(req).unwrap()).unwrap();
    let tools = resp["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 33, "Expected exactly 33 MCP tools");

    for tool in tools {
        let name = tool["name"].as_str().unwrap_or("");
        let desc = tool["description"].as_str().unwrap_or("");
        assert!(!name.is_empty(), "Tool missing non-empty name: {:?}", tool);
        assert!(!desc.is_empty(), "Tool '{}' missing description", name);
        let schema = &tool["inputSchema"];
        assert_eq!(
            schema["type"].as_str(),
            Some("object"),
            "Tool '{}' inputSchema.type must be 'object'",
            name
        );
        assert!(
            schema["properties"].is_object(),
            "Tool '{}' inputSchema.properties must be an object",
            name
        );
    }
}

#[test]
fn test_mcp_notifications_return_none_and_errors_are_structured() {
    // Notifications (no id) must produce NO response
    assert!(
        handle_json_rpc_message(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
            .is_none()
    );
    assert!(
        handle_json_rpc_message(r#"{"jsonrpc":"2.0","method":"notifications/cancelled"}"#)
            .is_none()
    );

    // Unknown method with id -> -32601 Method not found
    let unknown_method: Value = serde_json::from_str(
        &handle_json_rpc_message(r#"{"jsonrpc":"2.0","id":402,"method":"nonexistent/method"}"#)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(unknown_method["error"]["code"], -32601);

    // tools/call with non-object arguments -> -32602 Invalid params
    let bad_args: Value = serde_json::from_str(
        &handle_json_rpc_message(
            r#"{"jsonrpc":"2.0","id":403,"method":"tools/call","params":{"name":"check_safety","arguments":"not_an_object"}}"#,
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(bad_args["error"]["code"], -32602);

    // Per-tool missing required args return isError: true without panicking
    let missing_tool_args = [
        r#"{"jsonrpc":"2.0","id":404,"method":"tools/call","params":{"name":"check_safety","arguments":{}}}"#,
        r#"{"jsonrpc":"2.0","id":405,"method":"tools/call","params":{"name":"diff_check","arguments":{"old_code":"fn a(){}"}}}"#,
        r#"{"jsonrpc":"2.0","id":406,"method":"tools/call","params":{"name":"check_safety_all","arguments":{}}}"#,
    ];
    for req in missing_tool_args {
        let resp: Value = serde_json::from_str(&handle_json_rpc_message(req).unwrap()).unwrap();
        assert_eq!(
            resp["result"]["isError"], true,
            "Expected isError for {}",
            req
        );
    }
}

// =========================================================================
// Batch E: Context Engine Edge Cases (Tiny Budget, UTF-8, CRLF, Ranking)
// =========================================================================

#[test]
fn test_context_tiny_budget_utf8_truncation_preserves_exact_text() {
    let source = "pub fn target_fn(x: i32) -> i32 {\n    // 🦀🦀🦀 multi-byte unicode comment\n    let a = x + 1;\n    let b = a + 2;\n    let c = b + 3;\n    c\n}\n\npub fn unrelated() -> i32 { 0 }\n";
    // Tiny budget (12 tokens ~ 48 bytes) smaller than target_fn itself
    let pkg = ContextSlicer::prepare_context(
        source,
        Some("target_fn"),
        2,
        Language::Rust,
        12,
        ContextMode::ExactVerbatimSlice,
    );
    assert_eq!(pkg.context_mode, ContextMode::ExactVerbatimSlice);
    assert!(
        pkg.exact_text_verified,
        "Truncated excerpt must verify as exact substring"
    );
    let excerpt = pkg.focus_excerpt.expect("focus_excerpt expected");
    assert!(!excerpt.is_empty());
    assert!(
        source.contains(&excerpt),
        "Truncated focus_excerpt itself must be an exact verbatim substring of source:\n{}",
        excerpt
    );
}

#[test]
fn test_context_crlf_file_preserves_exact_text_and_ranks_symbols() {
    let crlf_source = "pub fn target_calc(x: i32) -> i32 {\r\n    helper_add(x, 1)\r\n}\r\n\r\npub fn helper_add(a: i32, b: i32) -> i32 {\r\n    a + b\r\n}\r\n\r\npub fn completely_unrelated() -> i32 {\r\n    42\r\n}\r\n";

    // 1. FullFilePlusLocus preserves exact CRLF full_source
    let full = ContextSlicer::prepare_context(
        crlf_source,
        Some("target_calc"),
        2,
        Language::Rust,
        4000,
        ContextMode::FullFilePlusLocus,
    );
    assert!(full.full_file_included);
    assert!(full.exact_text_verified);
    assert_eq!(full.full_source.as_deref(), Some(crlf_source));
    // Target symbol must be ranked first
    assert_eq!(
        full.relevance_ranked_symbols
            .first()
            .map(|s| s.name.as_str()),
        Some("target_calc")
    );

    // 2. ExactVerbatimSlice on CRLF file still verifies exact_text_verified == true
    let sliced = ContextSlicer::prepare_context(
        crlf_source,
        Some("target_calc"),
        2,
        Language::Rust,
        40,
        ContextMode::ExactVerbatimSlice,
    );
    assert!(sliced.exact_text_verified);
}
