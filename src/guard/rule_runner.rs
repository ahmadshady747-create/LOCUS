//! High-Throughput Bitset-Driven Invariant Scanner (33 Deterministic Safety Rules).
//!
//! Executes deterministic invariant rules with:
//! - Configurable 32-bit `RuleMask` for surgical or comprehensive verification
//! - Caller-configurable severity tiers (`GateProfile` / `GatePolicy`: `Block` vs `Warn`)
//! - Native baseline/diff verification (`DiffGateReport`) resilient to line shifts

#![forbid(unsafe_code)]

use crate::guard::invariants_extended::InvariantsExtended;
use crate::guard::AstGuard;
use crate::sarif::rule_id_for_violation;
use crate::types::{VerificationReport, ViolationKind};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Instant;

/// 32-bit bitset representing active verification rules (Rules 0..31).
/// Rule 32 (`UnsafeBlock`) runs whenever `ALL_RULES` is set or bit 4 (`UnsafeUnwrap`) is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuleMask(pub u32);

impl RuleMask {
    pub const ALL_RULES: Self = Self(0xFFFFFFFF); // All rules (bits 0..31 + Rule 32 UnsafeBlock)
    pub const ALL_32: Self = Self::ALL_RULES; // Backwards-compatible alias
    pub const CORE_RULES: Self = Self(0x7FF); // Rules 0..10 (Core AST & JSX + UnsafeBlock)
    pub const EXTENDED_RULES: Self = Self(0xFFFFF800); // Rules 11..31 (Enterprise Security & Concurrency)

    pub fn all() -> Self {
        Self::ALL_RULES
    }

    pub fn core() -> Self {
        Self::CORE_RULES
    }

    pub fn extended() -> Self {
        Self::EXTENDED_RULES
    }

    pub fn with_rule(mut self, bit: u8) -> Self {
        if bit < 32 {
            self.0 |= 1 << bit;
        }
        self
    }

    pub fn without_rule(mut self, bit: u8) -> Self {
        if bit < 32 {
            self.0 &= !(1 << bit);
        }
        self
    }

    pub fn is_active(&self, bit: u8) -> bool {
        if bit < 32 {
            (self.0 & (1 << bit)) != 0
        } else {
            false
        }
    }
}

impl Default for RuleMask {
    fn default() -> Self {
        Self::ALL_RULES
    }
}

/// Severity assigned to a rule finding by a [`GatePolicy`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleSeverity {
    /// Fails the gate (`passed = false`).
    Block,
    /// Emitted as a non-blocking warning (`passed` remains `true` if no `Block` findings exist).
    Warn,
}

impl RuleSeverity {
    pub fn as_str(&self) -> &'static str {
        match self {
            RuleSeverity::Block => "block",
            RuleSeverity::Warn => "warn",
        }
    }
}

/// Preset severity profiles for the safety gate.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GateProfile {
    /// Default profile: every rule blocks. Preserves full Rust safe-resolved guarantees.
    #[default]
    Strict,
    /// High-confidence structural, Rust memory/panic safety, and critical security rules block;
    /// context-sensitive heuristic rules (such as `ARRAY_OOB` or polyglot style heuristics) warn.
    Balanced,
    /// Shadow/audit profile: all rules emit warnings without blocking.
    Advisory,
}

impl GateProfile {
    pub fn from_str_name(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "balanced" | "moderate" | "default_warn" => GateProfile::Balanced,
            "advisory" | "warn" | "shadow" | "audit" => GateProfile::Advisory,
            _ => GateProfile::Strict,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            GateProfile::Strict => "strict",
            GateProfile::Balanced => "balanced",
            GateProfile::Advisory => "advisory",
        }
    }
}

/// Caller-configurable gate policy combining a preset [`GateProfile`] with per-rule overrides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatePolicy {
    pub profile: GateProfile,
    #[serde(default)]
    pub overrides: HashMap<ViolationKind, RuleSeverity>,
}

impl Default for GatePolicy {
    fn default() -> Self {
        Self::strict()
    }
}

impl GatePolicy {
    pub fn strict() -> Self {
        Self {
            profile: GateProfile::Strict,
            overrides: HashMap::new(),
        }
    }

    pub fn balanced() -> Self {
        Self {
            profile: GateProfile::Balanced,
            overrides: HashMap::new(),
        }
    }

    pub fn advisory() -> Self {
        Self {
            profile: GateProfile::Advisory,
            overrides: HashMap::new(),
        }
    }

    pub fn from_profile_str(s: &str) -> Self {
        Self {
            profile: GateProfile::from_str_name(s),
            overrides: HashMap::new(),
        }
    }

    pub fn with_override(mut self, kind: ViolationKind, severity: RuleSeverity) -> Self {
        self.overrides.insert(kind, severity);
        self
    }

    pub fn with_warn_rules<I>(mut self, kinds: I) -> Self
    where
        I: IntoIterator<Item = ViolationKind>,
    {
        for k in kinds {
            self.overrides.insert(k, RuleSeverity::Warn);
        }
        self
    }

    pub fn with_block_rules<I>(mut self, kinds: I) -> Self
    where
        I: IntoIterator<Item = ViolationKind>,
    {
        for k in kinds {
            self.overrides.insert(k, RuleSeverity::Block);
        }
        self
    }

    /// Resolve effective severity for a rule under this policy.
    pub fn severity_for(&self, kind: &ViolationKind) -> RuleSeverity {
        if let Some(&sev) = self.overrides.get(kind) {
            return sev;
        }
        match self.profile {
            GateProfile::Strict => RuleSeverity::Block,
            GateProfile::Advisory => RuleSeverity::Warn,
            GateProfile::Balanced => match kind {
                // High-confidence structural, Rust safety, and critical security rules stay blocking.
                ViolationKind::UnbalancedDelimiters
                | ViolationKind::UnsafeBlock
                | ViolationKind::UnsafeUnwrap
                | ViolationKind::AsyncMutexAcrossAwait
                | ViolationKind::DivisionByZero
                | ViolationKind::SqlInjection
                | ViolationKind::DynamicCodeEval
                | ViolationKind::ClientSecretLeak
                | ViolationKind::UnsafeInnerHtml
                | ViolationKind::PathTraversal
                | ViolationKind::SsrfUnsafeFetch
                | ViolationKind::HardcodedKeyEntropy
                | ViolationKind::PrototypePollution
                | ViolationKind::CorsWildcardCredentials
                | ViolationKind::ReDoSPattern
                | ViolationKind::JsxTagMismatch => RuleSeverity::Block,
                // Context-sensitive / heuristic rules downgrade to Warn in Balanced mode.
                ViolationKind::ArrayOutOfBounds
                | ViolationKind::NullDereference
                | ViolationKind::ConditionalHookCall
                | ViolationKind::FloatingPromise
                | ViolationKind::ReactStateRace
                | ViolationKind::ListenerLeak
                | ViolationKind::InsecureRandomness
                | ViolationKind::UnboundedRegex
                | ViolationKind::UntypedUnionAccess
                | ViolationKind::CircularMemLeak
                | ViolationKind::AsyncCancellationSafety
                | ViolationKind::ConstantTimeCrypto
                | ViolationKind::ExhaustiveEnumNarrowing
                | ViolationKind::ResourceDescriptorLeak
                | ViolationKind::UnboundedChannelDeadlock
                | ViolationKind::UncheckedArithmeticOverflow
                | ViolationKind::AtomicStateMutation => RuleSeverity::Warn,
            },
        }
    }
}

/// Structured single finding produced by [`RuleRunner::verify_with_policy`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateFinding {
    pub kind: ViolationKind,
    pub rule_id: String,
    pub severity: RuleSeverity,
    pub detail: String,
    pub line: Option<usize>,
    pub column: Option<usize>,
    /// Line-shift-resilient deterministic fingerprint used by baseline/diff mode.
    pub fingerprint: String,
}

impl GateFinding {
    pub fn format_message(&self) -> String {
        format!("{}: {}", self.kind, self.detail)
    }
}

/// Policy-aware verification report separating blocking violations from warnings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateReport {
    /// True iff `blocking_violations` is empty. Warnings do not fail the gate.
    pub passed: bool,
    pub profile: GateProfile,
    pub blocking_violations: Vec<GateFinding>,
    pub warnings: Vec<GateFinding>,
    pub latency_ms: f64,
}

impl GateReport {
    /// Convert back to legacy [`VerificationReport`] (reflecting blocking status).
    pub fn to_verification_report(&self) -> VerificationReport {
        let mut all_msgs: Vec<String> = self
            .blocking_violations
            .iter()
            .map(GateFinding::format_message)
            .collect();
        for w in &self.warnings {
            all_msgs.push(format!("[WARN] {}", w.format_message()));
        }
        let first = self.blocking_violations.first();
        VerificationReport {
            passed: self.passed,
            violation: first.map(|f| f.kind.clone()),
            detail: first.map(|f| f.detail.clone()),
            violations: all_msgs,
            latency_ms: self.latency_ms,
        }
    }
}

/// Native baseline/diff verification report comparing `new_source` against `base_source`.
///
/// Only NEW violations not present in `base_source` affect `passed`; pre-existing
/// violations are reported separately in `preexisting_violations` even if shifted to
/// different line numbers or byte offsets.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffGateReport {
    /// True iff `new_blocking_violations` is empty.
    pub passed: bool,
    pub profile: GateProfile,
    pub baseline_blocking_count: usize,
    pub baseline_warning_count: usize,
    pub new_blocking_violations: Vec<GateFinding>,
    pub new_warnings: Vec<GateFinding>,
    pub preexisting_violations: Vec<GateFinding>,
    pub resolved_count: usize,
    pub latency_ms: f64,
}

/// Parse `"byte N"` out of a rule detail string if present.
fn extract_byte_offset(detail: &str) -> Option<usize> {
    let idx = detail.find("byte ")? + 5;
    let rest = &detail[idx..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse().ok()
    }
}

/// Convert a byte offset in `source` to 1-based `(line, column)`.
fn byte_offset_to_line_col(source: &str, mut byte: usize) -> (usize, usize) {
    if byte > source.len() {
        byte = source.len();
    }
    while byte > 0 && !source.is_char_boundary(byte) {
        byte -= 1;
    }
    let prefix = &source[..byte];
    let line = prefix.matches('\n').count() + 1;
    let line_start = prefix.rfind('\n').map(|i| i + 1).unwrap_or(0);
    let col = prefix[line_start..].chars().count() + 1;
    (line, col)
}

/// Build a line-shift-resilient fingerprint for a finding by stripping volatile
/// byte/line position numbers (`at byte N`, `byte N`, `line N`) and collapsing whitespace.
fn compute_finding_fingerprint(kind: &ViolationKind, detail: &str) -> String {
    let mut normalized = String::with_capacity(detail.len());
    let tokens: Vec<&str> = detail.split_whitespace().collect();
    let mut i = 0;
    while i < tokens.len() {
        let tok = tokens[i];
        let lower = tok.to_ascii_lowercase();
        if (lower == "byte" || lower == "line") && i + 1 < tokens.len() {
            let next = tokens[i + 1];
            let trimmed = next.trim_end_matches(|c: char| !c.is_ascii_digit());
            if !trimmed.is_empty() && trimmed.chars().all(|c| c.is_ascii_digit()) {
                // Preserve any trailing punctuation (e.g. ':') after the number
                let suffix = &next[trimmed.len()..];
                if !normalized.is_empty() {
                    normalized.push(' ');
                }
                normalized.push_str(&lower);
                normalized.push_str(" <N>");
                normalized.push_str(suffix);
                i += 2;
                continue;
            }
        }
        if !normalized.is_empty() {
            normalized.push(' ');
        }
        normalized.push_str(tok);
        i += 1;
    }
    format!("{}::{}", kind, normalized)
}

/// Bitset-driven invariant rule runner.
pub struct RuleRunner;

impl RuleRunner {
    /// Collect raw `(ViolationKind, detail)` pairs for all active rules in `mask`.
    fn collect_raw_findings(source: &str, mask: RuleMask) -> Vec<(ViolationKind, String)> {
        let mut raw = Vec::new();
        let ext_source = if let Some(idx) = source.find("#[cfg(test)]") {
            &source[..idx]
        } else {
            source
        };

        macro_rules! check_pass {
            ($bit:expr, $kind:expr, $check_expr:expr) => {
                if mask.is_active($bit) {
                    if let Some(detail) = $check_expr {
                        raw.push(($kind, detail));
                    }
                }
            };
        }

        // Rule 0: Delimiter Balance
        if mask.is_active(0) && !AstGuard::check_delimiter_balance(source) {
            raw.push((
                ViolationKind::UnbalancedDelimiters,
                "Source contains unbalanced braces, brackets, or parentheses.".to_string(),
            ));
        }

        // Rule 32: Unsafe Rust Block/Item (active with ALL_RULES or CORE bit 4)
        if mask == RuleMask::ALL_RULES || mask.is_active(4) {
            if let Some(detail) = AstGuard::check_unsafe_block(source) {
                raw.push((ViolationKind::UnsafeBlock, detail));
            }
        }

        // Core rules (1..10)
        check_pass!(
            1,
            ViolationKind::AsyncMutexAcrossAwait,
            AstGuard::check_async_mutex(source)
        );
        check_pass!(
            2,
            ViolationKind::DivisionByZero,
            AstGuard::check_div_by_zero(source)
        );
        check_pass!(
            3,
            ViolationKind::ArrayOutOfBounds,
            AstGuard::check_array_bounds(source)
        );
        check_pass!(
            4,
            ViolationKind::UnsafeUnwrap,
            AstGuard::check_unsafe_unwrap(source)
        );
        check_pass!(
            5,
            ViolationKind::ReDoSPattern,
            AstGuard::check_redos(source)
        );
        check_pass!(
            6,
            ViolationKind::NullDereference,
            AstGuard::check_null_deref(source)
        );
        check_pass!(
            7,
            ViolationKind::ConditionalHookCall,
            AstGuard::check_conditional_hooks(source)
        );
        check_pass!(
            8,
            ViolationKind::ClientSecretLeak,
            AstGuard::check_client_secret_leak(source)
        );
        check_pass!(
            9,
            ViolationKind::UnsafeInnerHtml,
            AstGuard::check_unsafe_inner_html(source)
        );
        check_pass!(
            10,
            ViolationKind::JsxTagMismatch,
            AstGuard::check_jsx_tags(source)
        );

        // Extended rules (11..19) — scanned against non-test source
        check_pass!(
            11,
            ViolationKind::SqlInjection,
            InvariantsExtended::check_sql_injection(ext_source)
        );
        check_pass!(
            12,
            ViolationKind::FloatingPromise,
            InvariantsExtended::check_floating_promise(ext_source)
        );
        check_pass!(
            13,
            ViolationKind::ReactStateRace,
            InvariantsExtended::check_react_state_race(ext_source)
        );
        check_pass!(
            14,
            ViolationKind::ListenerLeak,
            InvariantsExtended::check_listener_leak(ext_source)
        );
        check_pass!(
            15,
            ViolationKind::InsecureRandomness,
            InvariantsExtended::check_insecure_randomness(ext_source)
        );
        check_pass!(
            16,
            ViolationKind::PathTraversal,
            InvariantsExtended::check_path_traversal(ext_source)
        );
        check_pass!(
            17,
            ViolationKind::UnboundedRegex,
            InvariantsExtended::check_unbounded_regex(ext_source)
        );
        check_pass!(
            18,
            ViolationKind::DynamicCodeEval,
            InvariantsExtended::check_dynamic_code_eval(ext_source)
        );
        check_pass!(
            19,
            ViolationKind::UntypedUnionAccess,
            InvariantsExtended::check_untyped_union_access(ext_source)
        );

        // Enterprise & Concurrency Invariants (20..31)
        check_pass!(
            20,
            ViolationKind::CircularMemLeak,
            InvariantsExtended::check_circular_mem_leak(ext_source)
        );
        check_pass!(
            21,
            ViolationKind::AsyncCancellationSafety,
            InvariantsExtended::check_async_cancellation_safety(ext_source)
        );
        check_pass!(
            22,
            ViolationKind::ConstantTimeCrypto,
            InvariantsExtended::check_constant_time_crypto(ext_source)
        );
        check_pass!(
            23,
            ViolationKind::ExhaustiveEnumNarrowing,
            InvariantsExtended::check_exhaustive_enum_narrowing(ext_source)
        );
        check_pass!(
            24,
            ViolationKind::ResourceDescriptorLeak,
            InvariantsExtended::check_resource_descriptor_leak(ext_source)
        );
        check_pass!(
            25,
            ViolationKind::SsrfUnsafeFetch,
            InvariantsExtended::check_ssrf_unsafe_fetch(ext_source)
        );
        check_pass!(
            26,
            ViolationKind::UnboundedChannelDeadlock,
            InvariantsExtended::check_unbounded_channel_deadlock(ext_source)
        );
        check_pass!(
            27,
            ViolationKind::PrototypePollution,
            InvariantsExtended::check_prototype_pollution(ext_source)
        );
        check_pass!(
            28,
            ViolationKind::CorsWildcardCredentials,
            InvariantsExtended::check_cors_wildcard_credentials(ext_source)
        );
        check_pass!(
            29,
            ViolationKind::HardcodedKeyEntropy,
            InvariantsExtended::check_hardcoded_key_entropy(ext_source)
        );
        check_pass!(
            30,
            ViolationKind::UncheckedArithmeticOverflow,
            InvariantsExtended::check_unchecked_arithmetic_overflow(ext_source)
        );
        check_pass!(
            31,
            ViolationKind::AtomicStateMutation,
            InvariantsExtended::check_atomic_state_mutation(ext_source)
        );

        raw
    }

    /// Execute configured rule suite on source string (legacy strict report).
    pub fn verify_with_mask(source: &str, mask: RuleMask) -> VerificationReport {
        let start = Instant::now();
        let raw = Self::collect_raw_findings(source, mask);
        let latency_ms = start.elapsed().as_secs_f64() * 1000.0;

        if raw.is_empty() {
            VerificationReport::passed(latency_ms)
        } else {
            let first_violation = Some(raw[0].0.clone());
            let first_detail = Some(raw[0].1.clone());
            let violations = raw
                .into_iter()
                .map(|(k, d)| format!("{}: {}", k, d))
                .collect();
            VerificationReport {
                passed: false,
                violation: first_violation,
                detail: first_detail,
                violations,
                latency_ms,
            }
        }
    }

    /// Run all 33 rules on source code string (strict).
    pub fn verify_all(source: &str) -> VerificationReport {
        Self::verify_with_mask(source, RuleMask::ALL_RULES)
    }

    /// Run configured rules with a caller-specified severity [`GatePolicy`].
    pub fn verify_with_policy(source: &str, mask: RuleMask, policy: &GatePolicy) -> GateReport {
        let start = Instant::now();
        let raw = Self::collect_raw_findings(source, mask);
        let mut blocking_violations = Vec::new();
        let mut warnings = Vec::new();

        for (kind, detail) in raw {
            let severity = policy.severity_for(&kind);
            let (line, column) = extract_byte_offset(&detail)
                .map(|b| byte_offset_to_line_col(source, b))
                .map(|(l, c)| (Some(l), Some(c)))
                .unwrap_or((None, None));
            let fingerprint = compute_finding_fingerprint(&kind, &detail);
            let finding = GateFinding {
                rule_id: rule_id_for_violation(&kind).to_string(),
                kind,
                severity,
                detail,
                line,
                column,
                fingerprint,
            };
            match severity {
                RuleSeverity::Block => blocking_violations.push(finding),
                RuleSeverity::Warn => warnings.push(finding),
            }
        }

        let latency_ms = start.elapsed().as_secs_f64() * 1000.0;
        GateReport {
            passed: blocking_violations.is_empty(),
            profile: policy.profile,
            blocking_violations,
            warnings,
            latency_ms,
        }
    }

    /// Native baseline/diff verification: compares `new_source` against `base_source`
    /// under `policy` and reports only NEW violations as gate failures.
    pub fn verify_diff_with_policy(
        base_source: &str,
        new_source: &str,
        mask: RuleMask,
        policy: &GatePolicy,
    ) -> DiffGateReport {
        let start = Instant::now();
        let base_report = Self::verify_with_policy(base_source, mask, policy);
        let new_report = Self::verify_with_policy(new_source, mask, policy);

        let mut base_counts: HashMap<String, usize> = HashMap::new();
        for f in base_report
            .blocking_violations
            .iter()
            .chain(base_report.warnings.iter())
        {
            *base_counts.entry(f.fingerprint.clone()).or_insert(0) += 1;
        }

        let mut new_blocking_violations = Vec::new();
        let mut new_warnings = Vec::new();
        let mut preexisting_violations = Vec::new();

        for f in new_report
            .blocking_violations
            .into_iter()
            .chain(new_report.warnings)
        {
            if let Some(cnt) = base_counts.get_mut(&f.fingerprint) {
                if *cnt > 0 {
                    *cnt -= 1;
                    preexisting_violations.push(f);
                    continue;
                }
            }
            match f.severity {
                RuleSeverity::Block => new_blocking_violations.push(f),
                RuleSeverity::Warn => new_warnings.push(f),
            }
        }

        let resolved_count: usize = base_counts.values().sum();
        let latency_ms = start.elapsed().as_secs_f64() * 1000.0;

        DiffGateReport {
            passed: new_blocking_violations.is_empty(),
            profile: policy.profile,
            baseline_blocking_count: base_report.blocking_violations.len(),
            baseline_warning_count: base_report.warnings.len(),
            new_blocking_violations,
            new_warnings,
            preexisting_violations,
            resolved_count,
            latency_ms,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_strict_vs_balanced_policy_on_oob_and_unsafe() {
        let oob_code = "fn get(xs: &[i32]) -> i32 { xs[0] }";
        let strict =
            RuleRunner::verify_with_policy(oob_code, RuleMask::ALL_RULES, &GatePolicy::strict());
        assert!(!strict.passed);
        assert_eq!(strict.blocking_violations.len(), 1);
        assert!(strict.warnings.is_empty());

        let balanced =
            RuleRunner::verify_with_policy(oob_code, RuleMask::ALL_RULES, &GatePolicy::balanced());
        assert!(
            balanced.passed,
            "ARRAY_OOB should warn (not block) in Balanced profile"
        );
        assert!(balanced.blocking_violations.is_empty());
        assert_eq!(balanced.warnings.len(), 1);
        assert_eq!(balanced.warnings[0].kind, ViolationKind::ArrayOutOfBounds);

        // Rust unsafe block must STILL block in Balanced profile.
        let unsafe_code = "pub fn f(p: *const i32) -> i32 { unsafe { *p } }";
        let balanced_unsafe = RuleRunner::verify_with_policy(
            unsafe_code,
            RuleMask::ALL_RULES,
            &GatePolicy::balanced(),
        );
        assert!(
            !balanced_unsafe.passed,
            "UNSAFE_BLOCK must block in Balanced profile"
        );
        assert!(balanced_unsafe
            .blocking_violations
            .iter()
            .any(|f| f.kind == ViolationKind::UnsafeBlock));
    }

    #[test]
    fn test_diff_mode_suppresses_shifted_legacy_violation_and_catches_new() {
        let base = "fn legacy(xs: &[i32]) -> i32 {\n    xs[0]\n}\n";
        // Shift legacy function down by adding a safe helper above it.
        let shifted_only = "fn helper(a: i32) -> i32 {\n    a\n}\n\nfn legacy(xs: &[i32]) -> i32 {\n    xs[0]\n}\n";
        let diff_clean = RuleRunner::verify_diff_with_policy(
            base,
            shifted_only,
            RuleMask::ALL_RULES,
            &GatePolicy::strict(),
        );
        assert!(
            diff_clean.passed,
            "Shifted pre-existing violation must not fail diff gate"
        );
        assert!(diff_clean.new_blocking_violations.is_empty());
        assert_eq!(diff_clean.preexisting_violations.len(), 1);

        // Now introduce a genuinely new violation (unsafe block).
        let with_new = "pub fn bad(p: *const i32) -> i32 { unsafe { *p } }\n\nfn legacy(xs: &[i32]) -> i32 {\n    xs[0]\n}\n";
        let diff_new = RuleRunner::verify_diff_with_policy(
            base,
            with_new,
            RuleMask::ALL_RULES,
            &GatePolicy::strict(),
        );
        assert!(!diff_new.passed);
        assert_eq!(diff_new.new_blocking_violations.len(), 1);
        assert_eq!(
            diff_new.new_blocking_violations[0].kind,
            ViolationKind::UnsafeBlock
        );
        assert_eq!(diff_new.preexisting_violations.len(), 1);
    }
}
