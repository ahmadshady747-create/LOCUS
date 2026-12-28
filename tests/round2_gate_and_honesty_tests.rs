//! Round 2 integration tests:
//! - Rule 32 (`UNSAFE_BLOCK` / `LOCUS033`) positive & negative probes
//! - Severity tiers (`Strict`, `Balanced`, `Advisory`, per-rule overrides)
//! - Native baseline/diff mode (`DiffGateReport`) resilient to line shifts
//! - MCP `diff_check` and `check_safety_all` policy + baseline round-trips
//! - Single-source-of-truth drift checks (`Cargo.toml`, `package.json`, `README.md`, MCP)
//! - Honesty check: hardcoded fake benchmark scripts/JSONs are absent

use locus_engine::{
    AstGuard, GatePolicy, GateProfile, RuleMask, RuleRunner, RuleSeverity, ViolationKind,
};
use serde_json::Value;
use std::fs;
use std::path::Path;

// =========================================================================
// 1. UNSAFE_BLOCK (Rule 32 / LOCUS033)
// =========================================================================

#[test]
fn test_unsafe_block_raw_pointer_deref_blocked() {
    let code = "pub fn f(p: *const i32) -> i32 { unsafe { *p } }\n";
    let report = AstGuard::verify(code);
    assert!(
        !report.passed,
        "AstGuard must reject `unsafe {{ *p }}`, got: {:?}",
        report
    );
    assert_eq!(report.violation, Some(ViolationKind::UnsafeBlock));

    let all = RuleRunner::verify_all(code);
    assert!(!all.passed);
    assert!(all.violations.iter().any(|v| v.contains("UNSAFE_BLOCK")));
}

#[test]
fn test_unsafe_fn_impl_trait_extern_blocked() {
    let cases = [
        "pub unsafe fn deref_raw(p: *const u8) -> u8 { *p }",
        "unsafe impl Send for MyHandle {}",
        "pub unsafe trait RawMarker {}",
        "unsafe extern \"C\" { fn ext_call(); }",
    ];
    for code in cases {
        let report = AstGuard::verify(code);
        assert!(
            !report.passed && report.violation == Some(ViolationKind::UnsafeBlock),
            "Expected UNSAFE_BLOCK for `{}` but got: {:?}",
            code,
            report
        );
    }
}

#[test]
fn test_unsafe_block_skips_comments_strings_forbid_and_identifiers() {
    let safe_code = r#"
#![forbid(unsafe_code)]

// unsafe { *ptr } in a line comment is harmless
/* unsafe fn in_block_comment() {} */
pub fn describe_rule() -> &'static str {
    let unsafe_mode = false;
    let _is_unsafe = unsafe_mode;
    "unsafe { *p } inside a string literal"
}
"#;
    let report = AstGuard::verify(safe_code);
    assert!(
        report.passed,
        "Comments, strings, #![forbid(unsafe_code)], and identifiers must not trigger UNSAFE_BLOCK: {:?}",
        report.violations
    );
}

#[test]
fn test_unsafe_block_skips_cfg_test_section() {
    let code = r#"
pub fn safe_api(x: i32) -> i32 {
    x
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_only_helper() {
        let x = 1i32;
        let p = &x as *const i32;
        let _v = unsafe { *p };
    }
}
"#;
    let report = AstGuard::verify(code);
    assert!(
        report.passed,
        "#[cfg(test)] blocks should be excluded from UNSAFE_BLOCK: {:?}",
        report.violations
    );
}

// =========================================================================
// 2. Severity Tiers (Strict / Balanced / Advisory + Per-Rule Overrides)
// =========================================================================

#[test]
fn test_severity_tiers_strict_balanced_advisory() {
    let oob_only = "pub fn first(xs: &[i32]) -> i32 { xs[0] }\n";

    // Strict blocks ARRAY_OOB
    let strict =
        RuleRunner::verify_with_policy(oob_only, RuleMask::ALL_RULES, &GatePolicy::strict());
    assert!(!strict.passed);
    assert_eq!(strict.profile, GateProfile::Strict);
    assert_eq!(strict.blocking_violations.len(), 1);
    assert!(strict.warnings.is_empty());

    // Balanced downgrades ARRAY_OOB to Warn (non-blocking)
    let balanced =
        RuleRunner::verify_with_policy(oob_only, RuleMask::ALL_RULES, &GatePolicy::balanced());
    assert!(balanced.passed);
    assert_eq!(balanced.profile, GateProfile::Balanced);
    assert!(balanced.blocking_violations.is_empty());
    assert_eq!(balanced.warnings.len(), 1);
    assert_eq!(balanced.warnings[0].kind, ViolationKind::ArrayOutOfBounds);
    assert_eq!(balanced.warnings[0].severity, RuleSeverity::Warn);

    // Advisory warns on everything, including unsafe blocks
    let unsafe_code = "pub fn f(p: *const i32) -> i32 { unsafe { *p } }\n";
    let advisory =
        RuleRunner::verify_with_policy(unsafe_code, RuleMask::ALL_RULES, &GatePolicy::advisory());
    assert!(advisory.passed);
    assert!(advisory.blocking_violations.is_empty());
    assert!(advisory
        .warnings
        .iter()
        .any(|w| w.kind == ViolationKind::UnsafeBlock));
}

#[test]
fn test_balanced_keeps_rust_safety_rules_blocking() {
    let rust_unwrap = "pub fn parse(x: Option<i32>) -> i32 { x.unwrap() }\n";
    let unwrap_rep =
        RuleRunner::verify_with_policy(rust_unwrap, RuleMask::ALL_RULES, &GatePolicy::balanced());
    assert!(
        !unwrap_rep.passed,
        "UNSAFE_UNWRAP must remain blocking in Balanced mode"
    );

    let rust_unsafe = "pub fn deref(p: *const i32) -> i32 { unsafe { *p } }\n";
    let unsafe_rep =
        RuleRunner::verify_with_policy(rust_unsafe, RuleMask::ALL_RULES, &GatePolicy::balanced());
    assert!(
        !unsafe_rep.passed,
        "UNSAFE_BLOCK must remain blocking in Balanced mode"
    );
}

#[test]
fn test_custom_per_rule_policy_overrides() {
    let code = "pub fn first(xs: &[i32]) -> i32 { xs[0] }\n";
    // Start from Strict, explicitly downgrade ARRAY_OOB to Warn
    let policy = GatePolicy::strict().with_warn_rules([ViolationKind::ArrayOutOfBounds]);
    let rep = RuleRunner::verify_with_policy(code, RuleMask::ALL_RULES, &policy);
    assert!(rep.passed);
    assert_eq!(rep.warnings.len(), 1);

    // Start from Advisory, explicitly promote ARRAY_OOB to Block
    let block_policy = GatePolicy::advisory().with_block_rules([ViolationKind::ArrayOutOfBounds]);
    let rep2 = RuleRunner::verify_with_policy(code, RuleMask::ALL_RULES, &block_policy);
    assert!(!rep2.passed);
    assert_eq!(rep2.blocking_violations.len(), 1);
}

// =========================================================================
// 3. Native Baseline / Diff Mode
// =========================================================================

#[test]
fn test_baseline_diff_suppresses_shifted_legacy_and_tracks_resolved() {
    let base = "fn legacy(xs: &[i32]) -> i32 {\n    xs[0]\n}\n";
    let shifted = "// Added header comment\nfn helper(v: i32) -> i32 { v }\n\nfn legacy(xs: &[i32]) -> i32 {\n    xs[0]\n}\n";

    let diff_shifted = RuleRunner::verify_diff_with_policy(
        base,
        shifted,
        RuleMask::ALL_RULES,
        &GatePolicy::strict(),
    );
    assert!(diff_shifted.passed);
    assert!(diff_shifted.new_blocking_violations.is_empty());
    assert_eq!(diff_shifted.preexisting_violations.len(), 1);
    assert_eq!(diff_shifted.resolved_count, 0);

    // Fixing the legacy violation should report resolved_count == 1
    let fixed = "fn legacy(xs: &[i32]) -> i32 {\n    xs.first().copied().unwrap_or(0)\n}\n";
    let diff_fixed = RuleRunner::verify_diff_with_policy(
        base,
        fixed,
        RuleMask::ALL_RULES,
        &GatePolicy::strict(),
    );
    assert!(diff_fixed.passed);
    assert_eq!(diff_fixed.resolved_count, 1);
    assert!(diff_fixed.preexisting_violations.is_empty());
}

#[test]
fn test_baseline_diff_catches_new_violation_alongside_legacy() {
    let base = "fn legacy(xs: &[i32]) -> i32 {\n    xs[0]\n}\n";
    let new_code =
        "fn legacy(xs: &[i32]) -> i32 {\n    xs[0]\n}\nfn added(o: Option<i32>) -> i32 { o.unwrap() }\n";

    let diff = RuleRunner::verify_diff_with_policy(
        base,
        new_code,
        RuleMask::ALL_RULES,
        &GatePolicy::strict(),
    );
    assert!(!diff.passed);
    assert_eq!(diff.preexisting_violations.len(), 1);
    assert_eq!(diff.new_blocking_violations.len(), 1);
    assert_eq!(
        diff.new_blocking_violations[0].kind,
        ViolationKind::UnsafeUnwrap
    );
}

// =========================================================================
// 4. MCP Policy & Baseline/Diff Round-Trips
// =========================================================================

#[test]
fn test_mcp_diff_check_and_check_safety_all_with_policy_and_baseline() {
    // 1. diff_check with shifted legacy violation -> passes
    let diff_req = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 201,
        "method": "tools/call",
        "params": {
            "name": "diff_check",
            "arguments": {
                "old_code": "fn legacy(xs: &[i32]) -> i32 { xs[0] }\n",
                "new_code": "fn safe_fn(x: i32) -> i32 { x }\nfn legacy(xs: &[i32]) -> i32 { xs[0] }\n",
                "policy": "strict"
            }
        }
    });
    let resp = locus_engine::mcp::handle_json_rpc_message(&diff_req.to_string()).unwrap();
    let parsed: Value = serde_json::from_str(&resp).unwrap();
    let body: Value =
        serde_json::from_str(parsed["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(body["passed"], true);
    assert_eq!(body["diff_passed"], true);
    assert_eq!(body["preexisting_violations"].as_array().unwrap().len(), 1);

    // 2. check_safety_all with balanced policy -> ARRAY_OOB warns, does not block
    let bal_req = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 202,
        "method": "tools/call",
        "params": {
            "name": "check_safety_all",
            "arguments": {
                "code": "fn f(xs: &[i32]) -> i32 { xs[0] }",
                "policy": "balanced"
            }
        }
    });
    let resp2 = locus_engine::mcp::handle_json_rpc_message(&bal_req.to_string()).unwrap();
    let parsed2: Value = serde_json::from_str(&resp2).unwrap();
    let body2: Value =
        serde_json::from_str(parsed2["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(body2["passed"], true);
    assert_eq!(body2["policy"], "balanced");
    assert_eq!(body2["blocking_count"], 0);
    assert_eq!(body2["warning_count"], 1);

    // 3. check_safety_all with baseline_code catches newly introduced unsafe block
    let base_req = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 203,
        "method": "tools/call",
        "params": {
            "name": "check_safety_all",
            "arguments": {
                "baseline_code": "fn legacy(xs: &[i32]) -> i32 { xs[0] }\n",
                "code": "fn legacy(xs: &[i32]) -> i32 { xs[0] }\npub fn raw(p: *const i32) -> i32 { unsafe { *p } }\n",
                "policy": "balanced"
            }
        }
    });
    let resp3 = locus_engine::mcp::handle_json_rpc_message(&base_req.to_string()).unwrap();
    let parsed3: Value = serde_json::from_str(&resp3).unwrap();
    let body3: Value =
        serde_json::from_str(parsed3["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(body3["passed"], false);
    assert_eq!(body3["baseline_mode"], true);
    assert_eq!(body3["blocking_count"], 1);
    assert_eq!(body3["preexisting_violations"].as_array().unwrap().len(), 1);
}

// =========================================================================
// 5. Single-Source-of-Truth Drift & Honesty Tests
// =========================================================================

#[test]
fn test_version_and_tool_count_single_source_no_drift() {
    let cargo_version = env!("CARGO_PKG_VERSION");

    // 1. MCP initialize serverInfo.version matches Cargo.toml
    let init_req = r#"{"jsonrpc":"2.0","id":301,"method":"initialize","params":{}}"#;
    let init_resp = locus_engine::mcp::handle_json_rpc_message(init_req).unwrap();
    let init_val: Value = serde_json::from_str(&init_resp).unwrap();
    assert_eq!(
        init_val["result"]["serverInfo"]["version"].as_str(),
        Some(cargo_version),
        "MCP serverInfo.version drifted from Cargo.toml"
    );

    // 2. MCP tools/list count
    let list_req = r#"{"jsonrpc":"2.0","id":302,"method":"tools/list","params":{}}"#;
    let list_resp = locus_engine::mcp::handle_json_rpc_message(list_req).unwrap();
    let list_val: Value = serde_json::from_str(&list_resp).unwrap();
    let tool_count = list_val["result"]["tools"].as_array().unwrap().len();
    assert_eq!(tool_count, 33, "Unexpected MCP tool count");

    // 3. package.json matches Cargo.toml version and BSL-1.1 license
    let pkg_raw = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("package.json"))
        .expect("package.json must exist");
    let pkg_val: Value = serde_json::from_str(&pkg_raw).expect("valid package.json");
    assert_eq!(
        pkg_val["version"].as_str(),
        Some(cargo_version),
        "package.json version drifted from Cargo.toml"
    );
    assert_eq!(
        pkg_val["license"].as_str(),
        Some("BSL-1.1"),
        "package.json license drifted from Cargo.toml"
    );

    // 4. README.md release badge & tool count match Cargo.toml and MCP tools/list
    let readme = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("README.md"))
        .expect("README.md must exist");
    let expected_badge = format!("Release-v{}-blue.svg", cargo_version);
    assert!(
        readme.contains(&expected_badge),
        "README.md release badge missing `{}`",
        expected_badge
    );
    let expected_tools_heading = format!("Complete MCP Tool Suite ({} Native Tools)", tool_count);
    assert!(
        readme.contains(&expected_tools_heading),
        "README.md tool count heading drifted; expected `{}`",
        expected_tools_heading
    );
    assert!(
        readme.contains("Invariants-33%20Rules"),
        "README.md rule count badge must report 33 Rules"
    );
}

#[test]
fn test_hardcoded_fake_benchmarks_removed_and_real_harness_present() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let removed = [
        "benchmark_comparative.py",
        "locus_comparative_benchmark_results.json",
        "locus_global_standard_benchmark.py",
        "locus_global_standard_benchmark_results.json",
        "locus_22_tools_benchmark_report.json",
    ];
    for file in removed {
        assert!(
            !root.join(file).exists(),
            "Hardcoded fake benchmark artifact `{}` must be removed",
            file
        );
    }
    assert!(
        root.join("scripts/run_gate_benchmark.py").is_file(),
        "Real runnable CLI benchmark harness `scripts/run_gate_benchmark.py` must exist"
    );
}
