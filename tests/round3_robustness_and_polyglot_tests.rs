//! Round 3 integration tests:
//! - SARIF LOCUS033 canonical rule metadata
//! - Parser / CST / Guard robustness on malformed, truncated, huge, and multi-byte UTF-8 inputs
//! - Taint engine soundness (direct-sink bypass, comment-line sanitizer spoofing, re-tainting)
//! - OCC LeaseRegistry correctness (unauthorized release hijack protection, expired lease renewal)
//! - WorkspaceTransaction commit/rollback integrity
//! - MCP JSON-RPC 2.0 protocol error compliance (-32700, -32600, -32602)
//! - Per-language rule applicability (Python vs JS/TS vs Rust)

use locus_engine::cst::parse_to_cst;
use locus_engine::guard::{AstGuard, InvariantsExtended, RuleRunner};
use locus_engine::lease::LeaseRegistry;
use locus_engine::mcp::handle_json_rpc_message;
use locus_engine::sarif::{get_canonical_rules, lookup_rule};
use locus_engine::taint::DataFlowTracker;
use locus_engine::tx::WorkspaceTransaction;
use locus_engine::types::{Language, LeaseStatus, TransactionStatus, ViolationKind};
use serde_json::Value;
use std::fs;
use std::thread;
use std::time::Duration;

// =========================================================================
// 1. SARIF LOCUS033 Canonical Rule Verification
// =========================================================================

#[test]
fn test_sarif_locus033_unsafe_block_rule_metadata() {
    let rules = get_canonical_rules();
    assert_eq!(rules.len(), 33, "Expected 33 canonical SARIF rules");
    let r = lookup_rule("LOCUS033").expect("LOCUS033 must exist in canonical SARIF rules");
    assert_eq!(r.name.as_deref(), Some("UnsafeBlock"));
    assert_eq!(
        r.help_uri.as_deref(),
        Some("https://locus.dev/docs/invariants/locus033")
    );
}

// =========================================================================
// 2. Parser, CST & Guard Fuzz-Style Robustness (UTF-8, Truncated, Huge)
// =========================================================================

#[test]
fn test_guard_div_by_zero_multibyte_utf8_no_panic() {
    // Previously panicked when m.end() + 60 landed inside a multi-byte UTF-8 character
    // in a file without a trailing semicolon.
    let emoji_pad = "🦀".repeat(25);
    let code = format!(
        "def ratio(a, b):\n    if b:\n        return a / b  # {}\n",
        emoji_pad
    );
    let report = AstGuard::verify(&code);
    assert!(
        report.passed,
        "Guarded Python division with multi-byte UTF-8 suffix must not panic or fail: {:?}",
        report
    );
}

#[test]
fn test_parser_and_guard_malformed_truncated_and_huge_inputs_no_panic() {
    let malformed_cases = [
        "",
        "fn truncated(",
        "let s = \"unclosed string { [ ( \\",
        "// unbalanced { ( [ in line comment\nfn ok() -> i32 { 1 }\n",
        "/* unbalanced { [ ( in block comment */ fn ok() -> i32 { 1 }",
        "def py():\n    x = 'unclosed [ { (\n    return 1\n",
        "🦀🔥🚀 /* unterminated block comment with utf8 λμν",
    ];
    for src in malformed_cases {
        let _ = parse_to_cst(src);
        let _ = AstGuard::verify(src);
        let _ = RuleRunner::verify_all(src);
    }

    // Large synthetic input (~50 KB) must complete cleanly without stack overflow or panic
    let mut huge = String::with_capacity(55_000);
    for i in 0..800 {
        huge.push_str(&format!("pub fn f_{}(x: i32) -> i32 {{ x }}\n", i));
    }
    let rep = AstGuard::verify(&huge);
    assert!(rep.passed, "Large clean Rust file should pass AstGuard");
}

// =========================================================================
// 3. Taint Engine Soundness (Bypass Fixes)
// =========================================================================

#[test]
fn test_taint_catches_direct_sink_without_intermediate_let() {
    let code = r#"
export async function handle(req, res) {
    await db.execute(req.query.sql);
}
"#;
    let reports = DataFlowTracker::analyze_source("src/direct.ts", "*", code);
    assert!(
        reports.iter().any(|r| !r.is_sanitized),
        "Direct tainted sink `db.execute(req.query.sql)` must be detected as unsanitized taint flow"
    );
}

#[test]
fn test_taint_rejects_commented_out_sanitizer_spoofing() {
    let code = r#"
export async function handle(req, res) {
    const input = req.query.q;
    // const input = DOMPurify.sanitize(input);
    await db.execute(input);
}
"#;
    let reports = DataFlowTracker::analyze_source("src/spoof.ts", "*", code);
    assert!(
        reports.iter().any(|r| !r.is_sanitized),
        "Commented-out DOMPurify.sanitize must NOT mark tainted input as sanitized"
    );
}

#[test]
fn test_taint_catches_retainting_after_sanitization() {
    let code = r#"
export async function handle(req, res) {
    const raw = req.query.q;
    let x = DOMPurify.sanitize(raw);
    x = req.body.raw_payload;
    await db.execute(x);
}
"#;
    let reports = DataFlowTracker::analyze_source("src/retaint.ts", "*", code);
    assert!(
        reports.iter().any(|r| !r.is_sanitized),
        "Reassigning a sanitized variable from req.body must be detected as unsanitized taint flow"
    );
}

// =========================================================================
// 4. OCC LeaseRegistry Correctness
// =========================================================================

#[test]
fn test_lease_unauthorized_release_does_not_corrupt_holders_lease() {
    let reg = LeaseRegistry::new();
    let lease_id = match reg.acquire("crate::core::engine", "agent_alpha", 30_000) {
        LeaseStatus::Acquired(l) => l.lease_id,
        other => panic!("Expected Acquired, got {:?}", other),
    };

    // Unauthorized agent attempts to release agent_alpha's lease
    let hijack = reg.release(&lease_id, "agent_mallory");
    assert!(
        matches!(hijack, LeaseStatus::Conflict { .. }),
        "Non-owner release must return Conflict, got {:?}",
        hijack
    );

    // Owner must still be able to renew and then cleanly release its own lease
    let renewed = reg.renew(&lease_id, "agent_alpha", 30_000);
    assert!(
        matches!(renewed, LeaseStatus::Renewed(_)),
        "Owner's lease_id must remain intact after unauthorized release attempt: {:?}",
        renewed
    );
    let released = reg.release(&lease_id, "agent_alpha");
    assert!(matches!(released, LeaseStatus::Released));
}

#[test]
fn test_lease_renew_rejects_expired_lease() {
    let reg = LeaseRegistry::new();
    let lease_id = match reg.acquire("crate::core::short_lived", "agent_alpha", 1) {
        LeaseStatus::Acquired(l) => l.lease_id,
        other => panic!("Expected Acquired, got {:?}", other),
    };
    thread::sleep(Duration::from_millis(10));
    let renewed = reg.renew(&lease_id, "agent_alpha", 30_000);
    assert!(
        matches!(renewed, LeaseStatus::NotFound),
        "Expired lease must not be resurrected by renew(): {:?}",
        renewed
    );
}

// =========================================================================
// 5. WorkspaceTransaction Commit & Rollback Integrity
// =========================================================================

#[test]
fn test_transaction_rejects_double_commit_and_post_commit_rollback() {
    struct TempDirGuard(std::path::PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_dir = std::path::PathBuf::from(format!(
        "target/test_tmp/locus_round3_tx_test_{}_{}",
        std::process::id(),
        nanos
    ));
    let _guard = TempDirGuard(tmp_dir.clone());
    let _ = fs::create_dir_all(&tmp_dir);
    let file_path = tmp_dir.join("tx_safe.rs");
    let path_str = file_path.to_str().unwrap();

    let mut tx = WorkspaceTransaction::begin();
    tx.stage_file(path_str, "pub fn ok(x: i32) -> i32 { x }\n", Language::Rust)
        .unwrap();
    let first = tx.commit();
    assert!(first.passed_verification);
    assert_eq!(first.status, TransactionStatus::Committed);

    // Second commit on closed transaction must be rejected
    let second = tx.commit();
    assert!(!second.passed_verification);
    assert!(!second.violations.is_empty());

    // Rollback on already committed transaction must be rejected and keep Committed status
    let rb = tx.rollback();
    assert!(!rb.passed_verification);
    assert_eq!(tx.status, TransactionStatus::Committed);
}

// =========================================================================
// 6. MCP JSON-RPC 2.0 Protocol Compliance
// =========================================================================

#[test]
fn test_mcp_json_rpc_error_codes_compliance() {
    // 1. Malformed JSON syntax -> -32700 Parse error
    let parse_err: Value =
        serde_json::from_str(&handle_json_rpc_message("{not valid json").unwrap()).unwrap();
    assert_eq!(parse_err["error"]["code"], -32700);

    // 2. Valid JSON but non-object -> -32600 Invalid Request
    let non_obj: Value =
        serde_json::from_str(&handle_json_rpc_message("[1, 2, 3]").unwrap()).unwrap();
    assert_eq!(non_obj["error"]["code"], -32600);

    // 3. Wrong jsonrpc version -> -32600 Invalid Request
    let bad_ver: Value = serde_json::from_str(
        &handle_json_rpc_message(r#"{"jsonrpc":"1.0","id":1,"method":"ping"}"#).unwrap(),
    )
    .unwrap();
    assert_eq!(bad_ver["error"]["code"], -32600);

    // 4. tools/call missing params / name -> -32602 Invalid params
    let missing_name: Value = serde_json::from_str(
        &handle_json_rpc_message(r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{}}"#)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(missing_name["error"]["code"], -32602);

    // 5. Unknown tool -> isError: true without panicking
    let unknown_tool: Value = serde_json::from_str(
        &handle_json_rpc_message(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"does_not_exist","arguments":{}}}"#,
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(unknown_tool["result"]["isError"], true);
}

// =========================================================================
// 7. Per-Language Rule Applicability (Python vs JS/TS vs Rust)
// =========================================================================

#[test]
fn test_python_no_rust_or_js_false_positives() {
    let py_code = r#"
import inspect
import hmac

def unwrap_decorator(fn):
    # ratio = a / b in a Python comment must not fire DIV_BY_ZERO
    return inspect.unwrap(fn)

def copy_dict_entry(target, source, key):
    try:
        target[key] = source[key]
    except LookupError:
        return target
    return target

def verify_sig(signature, expected):
    return hmac.compare_digest(signature, expected)

def safe_div(a, b):
    assert b != 0
    return a / b
"#;
    assert!(
        InvariantsExtended::check_prototype_pollution(py_code).is_none(),
        "Python dict copy must not trigger JS PrototypePollution"
    );
    let rep = RuleRunner::verify_all(py_code);
    assert!(
        rep.passed,
        "Idiomatic Python (inspect.unwrap, # comments, dict copy, hmac.compare_digest, assert b != 0) must not trigger Rust/JS rules: {:?}",
        rep.violations
    );
}

#[test]
fn test_rust_and_js_real_violations_still_caught() {
    // Rust .unwrap() still caught
    let rust_unwrap = "pub fn f(x: Option<i32>) -> i32 { x.unwrap() }\n";
    let r1 = AstGuard::verify(rust_unwrap);
    assert_eq!(r1.violation, Some(ViolationKind::UnsafeUnwrap));

    // JS prototype pollution still caught
    let js_proto = "function merge(target, source, key) { target[key] = source[key]; }\n";
    let r2 = RuleRunner::verify_all(js_proto);
    assert!(
        !r2.passed
            && r2
                .violations
                .iter()
                .any(|v| v.contains("PROTOTYPE_POLLUTION")),
        "JS target[key] = source[key] must still trigger PrototypePollution: {:?}",
        r2.violations
    );
}
