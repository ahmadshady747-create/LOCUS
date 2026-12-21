//! Multi-File ACID Workspace Transaction Coordinator.
//!
//! Guarantees transactional consistency across multi-file code transformations:
//! - All staged files are validated in-memory against AST invariants before any disk write.
//! - Inter-procedural SSA Taint & Data-Flow analysis rejects unsanitized security leaks.
//! - Atomic commit writes all files only if 100% of invariants and taint checks pass.
//! - On any violation, transaction automatically rolls back with zero disk mutation.

#![forbid(unsafe_code)]

use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use crate::guard::AstGuard;
use crate::path_guard;
use crate::taint::DataFlowTracker;
use crate::tx::shadow_buffer::ShadowBuffer;
use crate::types::{Language, RiskScore, TransactionId, TransactionReport, TransactionStatus};

/// Coordinator for multi-file ACID workspace transactions.
pub struct WorkspaceTransaction {
    pub id: TransactionId,
    pub status: TransactionStatus,
    buffer: ShadowBuffer,
}

impl Default for WorkspaceTransaction {
    fn default() -> Self {
        Self::begin()
    }
}

impl WorkspaceTransaction {
    /// Begin a new multi-file ACID transaction.
    pub fn begin() -> Self {
        Self {
            id: TransactionId::new(),
            status: TransactionStatus::Open,
            buffer: ShadowBuffer::new(),
        }
    }

    /// Stage a modified or new file within the transaction.
    pub fn stage_file(
        &mut self,
        path: &str,
        content: &str,
        language: Language,
    ) -> Result<(), String> {
        if matches!(
            self.status,
            TransactionStatus::Committed | TransactionStatus::RolledBack
        ) {
            return Err(format!(
                "Cannot stage in a closed transaction (status: {:?})",
                self.status
            ));
        }

        self.buffer.stage(path, content, language)?;
        self.status = TransactionStatus::Staged;
        Ok(())
    }

    /// Dry-run verification pass across all currently staged files (AST Invariants + Inter-Procedural Taint).
    pub fn dry_run_verify(&self) -> (bool, Vec<String>) {
        let mut violations = Vec::new();

        // 1. Single-file AST invariant verification
        for file in self.buffer.all_staged() {
            if file.language == Language::Unknown {
                continue;
            }
            let report = AstGuard::verify(&file.staged_content);
            if !report.passed {
                for v in report.violations {
                    violations.push(format!("[{}] {}", file.path, v));
                }
            }
        }

        // 2. Inter-procedural SSA Taint and Data-Flow verification across staged files
        let staged_files = self.buffer.all_staged();
        let taint_reports = DataFlowTracker::analyze_workspace_files(&staged_files);
        for tr in taint_reports {
            if !tr.is_sanitized
                && matches!(tr.violation_risk, RiskScore::High | RiskScore::Critical)
            {
                let sink_op = tr
                    .sinks
                    .first()
                    .map(|s| s.operation.as_str())
                    .unwrap_or("sensitive sink");
                let msg = format!(
                    "TAINT_FLOW_VIOLATION: Unsanitized taint flow detected from '{}' to '{}' along path: {}",
                    tr.source.variable,
                    sink_op,
                    tr.flow_path.join(" -> ")
                );
                violations.push(format!("[{}] {}", tr.source.file, msg));
            }
        }

        let passed = violations.is_empty();
        (passed, violations)
    }

    /// Atomically commit all staged files to disk if and only if AST verification passes for ALL files.
    pub fn commit(&mut self) -> TransactionReport {
        let start = Instant::now();
        let total_staged = self.buffer.len();

        if matches!(
            self.status,
            TransactionStatus::Committed | TransactionStatus::RolledBack
        ) {
            let latency_ms = start.elapsed().as_secs_f64() * 1000.0;
            return TransactionReport {
                tx_id: self.id.clone(),
                status: self.status.clone(),
                total_staged_files: total_staged,
                passed_verification: false,
                violations: vec![format!(
                    "Cannot commit a closed transaction (status: {:?})",
                    self.status
                )],
                committed_files: Vec::new(),
                latency_ms,
            };
        }

        if self.buffer.is_empty() {
            let latency_ms = start.elapsed().as_secs_f64() * 1000.0;
            self.status = TransactionStatus::Committed;
            return TransactionReport {
                tx_id: self.id.clone(),
                status: self.status.clone(),
                total_staged_files: 0,
                passed_verification: true,
                violations: Vec::new(),
                committed_files: Vec::new(),
                latency_ms,
            };
        }

        // 1. In-Memory Validation Pass across ALL staged files (Invariants + Taint)
        let (passed, violations) = self.dry_run_verify();

        if !passed {
            self.status =
                TransactionStatus::Failed("Invariant violation in staged files".to_string());
            let latency_ms = start.elapsed().as_secs_f64() * 1000.0;
            return TransactionReport {
                tx_id: self.id.clone(),
                status: self.status.clone(),
                total_staged_files: total_staged,
                passed_verification: false,
                violations,
                committed_files: Vec::new(),
                latency_ms,
            };
        }

        // 2. Re-validate all staged write targets before touching disk
        let mut resolved_targets: Vec<(String, PathBuf, &crate::types::TxStagedFile)> =
            Vec::with_capacity(total_staged);
        for file in self.buffer.all_staged() {
            match path_guard::resolve_write_target(&file.path) {
                Ok(resolved) => resolved_targets.push((file.path.clone(), resolved, file)),
                Err(e) => {
                    let msg = format!("Path validation failed for '{}': {}", file.path, e);
                    self.status = TransactionStatus::Failed(msg.clone());
                    let latency_ms = start.elapsed().as_secs_f64() * 1000.0;
                    return TransactionReport {
                        tx_id: self.id.clone(),
                        status: self.status.clone(),
                        total_staged_files: total_staged,
                        passed_verification: false,
                        violations: vec![msg],
                        committed_files: Vec::new(),
                        latency_ms,
                    };
                }
            }
        }

        // 3. Atomic Disk Commit Phase
        let mut committed_entries: Vec<(String, PathBuf)> = Vec::new();
        for (orig_path, resolved_path, file) in resolved_targets {
            if let Some(parent) = resolved_path.parent() {
                if !parent.as_os_str().is_empty() {
                    if let Err(e) = fs::create_dir_all(parent) {
                        let rollback_errors = self.rollback_written(&committed_entries);
                        let mut violations = vec![format!(
                            "Failed to create parent directory '{}' for '{}': {}",
                            parent.display(),
                            orig_path,
                            e
                        )];
                        let status_msg = if rollback_errors.is_empty() {
                            violations[0].clone()
                        } else {
                            for re in &rollback_errors {
                                violations.push(format!("Rollback error: {}", re));
                            }
                            format!(
                                "{} (rollback incomplete: {})",
                                violations[0],
                                rollback_errors.join("; ")
                            )
                        };
                        self.status = TransactionStatus::Failed(status_msg);
                        let latency_ms = start.elapsed().as_secs_f64() * 1000.0;
                        return TransactionReport {
                            tx_id: self.id.clone(),
                            status: self.status.clone(),
                            total_staged_files: total_staged,
                            passed_verification: true,
                            violations,
                            committed_files: Vec::new(),
                            latency_ms,
                        };
                    }
                }
            }

            if let Err(e) = path_guard::atomic_write(&resolved_path, file.staged_content.as_bytes())
            {
                // atomic_write uses temp file + rename, so a failure on this target does not
                // partially overwrite it; restore only already committed entries.
                let rollback_errors = self.rollback_written(&committed_entries);
                let mut violations = vec![format!("Disk write error on '{}': {}", orig_path, e)];
                let status_msg = if rollback_errors.is_empty() {
                    violations[0].clone()
                } else {
                    for re in &rollback_errors {
                        violations.push(format!("Rollback error: {}", re));
                    }
                    format!(
                        "{} (rollback incomplete: {})",
                        violations[0],
                        rollback_errors.join("; ")
                    )
                };
                self.status = TransactionStatus::Failed(status_msg);
                let latency_ms = start.elapsed().as_secs_f64() * 1000.0;
                return TransactionReport {
                    tx_id: self.id.clone(),
                    status: self.status.clone(),
                    total_staged_files: total_staged,
                    passed_verification: true,
                    violations,
                    committed_files: Vec::new(),
                    latency_ms,
                };
            }
            committed_entries.push((orig_path, resolved_path));
        }

        let committed_files: Vec<String> = committed_entries.into_iter().map(|(p, _)| p).collect();

        self.status = TransactionStatus::Committed;
        let latency_ms = start.elapsed().as_secs_f64() * 1000.0;

        TransactionReport {
            tx_id: self.id.clone(),
            status: self.status.clone(),
            total_staged_files: total_staged,
            passed_verification: true,
            violations: Vec::new(),
            committed_files,
            latency_ms,
        }
    }

    /// Rollback the transaction and clear staged buffer without committing changes.
    pub fn rollback(&mut self) -> TransactionReport {
        let start = Instant::now();
        let total_staged = self.buffer.len();
        if matches!(self.status, TransactionStatus::Committed) {
            let latency_ms = start.elapsed().as_secs_f64() * 1000.0;
            return TransactionReport {
                tx_id: self.id.clone(),
                status: self.status.clone(),
                total_staged_files: total_staged,
                passed_verification: false,
                violations: vec!["Cannot rollback an already committed transaction".to_string()],
                committed_files: Vec::new(),
                latency_ms,
            };
        }
        self.buffer.clear();
        self.status = TransactionStatus::RolledBack;
        let latency_ms = start.elapsed().as_secs_f64() * 1000.0;

        TransactionReport {
            tx_id: self.id.clone(),
            status: self.status.clone(),
            total_staged_files: total_staged,
            passed_verification: true,
            violations: Vec::new(),
            committed_files: Vec::new(),
            latency_ms,
        }
    }

    fn rollback_written(&self, written_entries: &[(String, PathBuf)]) -> Vec<String> {
        let mut errors = Vec::new();
        for (orig_path, _prev_resolved) in written_entries.iter().rev() {
            if let Some(file) = self.buffer.get_staged(orig_path) {
                let safe_path = match path_guard::resolve_write_target(orig_path) {
                    Ok(p) => p,
                    Err(e) => {
                        errors.push(format!(
                            "Failed to re-validate '{}' during rollback: {}",
                            orig_path, e
                        ));
                        continue;
                    }
                };
                if let Some(orig) = &file.original_content {
                    if let Err(e) = path_guard::atomic_write(&safe_path, orig.as_bytes()) {
                        errors.push(format!("Failed to restore '{}': {}", orig_path, e));
                    }
                } else if let Err(e) = fs::remove_file(&safe_path) {
                    if e.kind() != std::io::ErrorKind::NotFound {
                        errors.push(format!(
                            "Failed to remove newly created file '{}': {}",
                            orig_path, e
                        ));
                    }
                }
            }
        }
        errors
    }
}
