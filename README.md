# locus-engine 🦀⚡

> **Deterministic AST Safety Firewall, Symbolic Range Analysis, Loop Bounds & Guard Prover, Lossless CST Green-Red Tree, 33 Deterministic Invariants (with Severity Tiers & Native Baseline/Diff Mode), Inter-Procedural SSA Taint Engine, Vector Search, Multi-Agent Swarm OCC & 33-Tool Model Context Protocol Server in Safe Rust (`#![forbid(unsafe_code)]`).**

<p align="left">
  <a href="RELEASES.md"><img src="https://img.shields.io/badge/Release-v2.7.6-blue.svg" alt="Release" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-BSL%201.1-blue.svg" alt="License" /></a>
  <a href="src/mcp.rs"><img src="https://img.shields.io/badge/Protocol-MCP%20JSON--RPC%202.0-blueviolet.svg" alt="Protocol" /></a>
  <a href="src/"><img src="https://img.shields.io/badge/Memory%20Safety-forbid(unsafe__code)-success.svg" alt="Memory Safety" /></a>
  <a href="src/guard/interval.rs"><img src="https://img.shields.io/badge/Abstract%20Interpretation-Range%20Analysis-purple.svg" alt="Interval Analysis" /></a>
  <a href="src/guard/loop_bounds.rs"><img src="https://img.shields.io/badge/Loop%20Bounds-Guard%20Prover-orange.svg" alt="Loop Bounds" /></a>
  <a href="src/guard/fact_stack.rs"><img src="https://img.shields.io/badge/Fact%20Stack-Flow--Sensitive-teal.svg" alt="Fact Stack" /></a>
  <a href="src/cst/mod.rs"><img src="https://img.shields.io/badge/CST-Lossless%20Green--Red-purple.svg" alt="CST" /></a>
  <a href="src/guard.rs"><img src="https://img.shields.io/badge/Invariants-33%20Rules-success.svg" alt="Invariants" /></a>
  <a href="src/mcp.rs"><img src="https://img.shields.io/badge/MCP%20Tools-33%20Tools-blue.svg" alt="MCP Tools" /></a>
</p>

## Overview

`locus-engine` (v2.7.6) is a pure-Rust (`#![forbid(unsafe_code)]`) static safety firewall, context preparation engine, and 33-tool MCP server built for AI coding agents and multi-agent workflows. It compiles with 5 direct crates (`parking_lot`, `serde`, `serde_json`, `regex`, `thiserror`) and runs locally via CLI, Rust library, or stdio MCP JSON-RPC 2.0.

Key capabilities:
1. **33-Rule Deterministic Safety Firewall (`AstGuard` & `RuleRunner`)**: Scans Rust, Python, TypeScript, and JavaScript for delimiter balance, `unsafe` Rust blocks/items (`UNSAFE_BLOCK`), panic-inducing `.unwrap()`/`.expect()`, unguarded indexing (`ARRAY_OOB`), division by zero, async mutexes across `.await`, ReDoS, null dereferences, JSX/React invariants, and enterprise security rules (SQL injection, XSS, SSRF, path traversal, prototype pollution, dynamic `eval`, hardcoded secrets).
2. **Caller-Configurable Severity Tiers (`GatePolicy`)**:
   - `strict` (default): all 33 rules block, preserving strict Rust safety guarantees.
   - `balanced`: structural, Rust memory/panic safety (`UNSAFE_BLOCK`, `UNSAFE_UNWRAP`, `ASYNC_MUTEX_AWAIT`, `DIV_BY_ZERO`), and critical security rules remain blocking while context-sensitive/heuristic rules (`ARRAY_OOB`, polyglot heuristics) downgrade to non-blocking warnings.
   - `advisory`: all findings emit warnings without blocking.
   - Per-rule overrides (`warn_rules`, `block_rules`) allow surgical customization via Rust API or MCP.
3. **Native Baseline / Diff Mode (`DiffGateReport`)**: Compares `new_code` against a `base_source` snapshot using line-shift-resilient violation fingerprints so legacy pre-existing issues do not block unrelated edits, while genuinely new violations are caught immediately (`locus check <file> --baseline <base>`, MCP `diff_check`, or MCP `check_safety_all` with `baseline_code`/`baseline_path`).
4. **Full-File-Plus-LOCUS Context Preparation (`prepare_context`)**: Defaults to returning the complete verbatim source file alongside relevance-ranked symbols, exact verbatim focus excerpts, and structural skeletons when within token budget (default 12,000 tokens), falling back to `ExactVerbatimSlice` with an `exact_text_verified` substring guarantee when larger files exceed budget.
5. **Loop Bounds & Guard Prover (`LoopBoundTracker`)**: Recognizes canonical loops (`for i in 0..arr.len()`, `for i in range(len(arr)):`, `for (let i = 0; i < arr.length; i++)`, nested loops, two-pointer bounds), scoped truthiness and early-exit guards (`if xs:`, `if not xs: return`, `if !xs.is_empty()`, `if xs.is_empty() { return; }`, `if len(xs) < 2: return`), `try`/`except IndexError`, match guards, and known-size allocations (`vec![0; N]`, `[0] * N`).
6. **Lossless CST, Taint Engine, Hybrid Search, ACID Transactions & Swarm OCC**: Green-Red lossless CST (`query_cst`), inter-procedural SSA taint auditing (`audit_taint_path`), hybrid lexical/vector search, multi-file in-memory ACID shadow transactions (`begin_tx`/`stage_tx`/`commit_tx`/`rollback_tx`), and hierarchical symbol/subtree leases with OCC tokens.

## CLI Usage

```bash
locus check <file_path> [--policy <strict|balanced|advisory>] [--baseline <base_file>] [--all]
locus slice <symbol_name> <file_path> [--depth <depth>] [--budget <tokens>] [--mode <full_plus_locus|exact_slice|minimal>]
locus skeleton <file_path>
locus contract <intent> [--lang <lang>] [--target <file_path>]
locus graph <directory_path>
locus impact <symbol_name> <file_or_dir> [--depth <depth>]
locus refs <symbol_name> <directory_path>
locus patch <file_path> --symbol <symbol_name> --with <new_code>
locus fix <file_path>
locus search <query> [<directory_path>]
locus taint <file_path> [<symbol_name>]
locus lease <acquire|release|list> ...
locus mcp
```

`locus check` runs a fast first-failure gate across all 33 invariant rules by default. Pass `--all` or `--policy <strict|balanced|advisory>` to collect all blocking violations and warnings, and `--baseline <base_file>` to fail only on newly introduced blocking violations.

## Verification & Measured Latency

- **Measured CLI Latency**: End-to-end `locus check` CLI invocations measure **3–23 ms** (process startup + file read + rule scan). In-process `AstGuard::verify` on 2,000-line inputs measures **3.68–10.42 ms** under parallel release test load (retuned release test budget: `25 ms`, see `src/guard.rs`).
- **Reproducible Gate Harness**: Run `python3 scripts/run_gate_benchmark.py` after `cargo build --release` to execute real guarded/unguarded/unsafe/diff probes against the compiled `locus` binary and measure live latency and accuracy. Hardcoded legacy benchmark scripts and synthetic JSON reports were removed in v2.6.1.
- **Version & Tool-Count Single Source of Truth**: `Cargo.toml` (`2.7.6`) drives CLI `--version`, CLI help, and MCP `serverInfo.version` via `env!("CARGO_PKG_VERSION")`. Integration tests in `tests/round2_gate_and_honesty_tests.rs` fail CI if `Cargo.toml`, `package.json`, `README.md`, or MCP `tools/list` drift.

## System Architecture

```mermaid
flowchart TD
    subgraph MultiAgentSwarm ["Multi-Agent Swarm & Developer"]
        AgentA["Agent Alpha (Worker)"]
        AgentB["Agent Beta (Reviewer)"]
    end

    subgraph Governance ["Swarm Consensus & OCC Governance"]
        LeaseReg["LeaseRegistry: Wildcard Subtree Locks"]
        OCC["OCC Monotonic Versioning & Deadlock Engine"]
    end

    subgraph Ingestion ["Ingestion, CST & Search"]
        CST["Lossless Green-Red Tree CST"]
        SIMD["Hybrid Lexical & Vector Search"]
    end

    subgraph StaticSafetyCore ["AstGuard & RuleRunner Safety Core"]
        Invariants["33 Deterministic Invariant Rules"]
        Policy["Severity Policy (Strict / Balanced / Advisory)"]
        DiffGate["Native Baseline / Diff Fingerprinting"]
        IntervalEngine["Interval Arithmetic & Range Analysis"]
        LoopBounds["Loop Bounds & Guard Prover"]
        FactStackEngine["Flow-Sensitive Scoped Fact Stack"]
        Taint["Inter-Procedural SSA Taint Engine"]
        AutoFix["AutoFixer: Deterministic AST Morphing"]
    end

    subgraph TransactionCoordinator ["ACID Workspace Transaction Coordinator"]
        ShadowBuf["ShadowBuffer: In-Memory Staging"]
        DiskCommit{"All Blocking Rules Pass?"}
        CommitOk["Atomic Disk Commit"]
        Rollback["Zero-Drift Rollback"]
    end

    subgraph RuntimeInterfaces ["Exposed Runtime Targets"]
        MCP["MCP Server (33 Native Tools)"]
        CLI["CLI Binary"]
        WASM["WebAssembly Bridge"]
        LIB["Safe Rust Crate"]
    end

    MultiAgentSwarm --> Governance
    Governance --> Ingestion
    Ingestion --> StaticSafetyCore
    StaticSafetyCore --> TransactionCoordinator
    TransactionCoordinator --> RuntimeInterfaces
```

## Complete MCP Tool Suite (33 Native Tools)

When `LOCUS_WORKSPACE_ROOT` is unset or empty, MCP tools confine file-path arguments to the server's canonicalized current working directory; set `LOCUS_WORKSPACE_ROOT` to explicitly configure the allowed workspace root directory for MCP file reads, patches, and transactions.

| Tool Name | Description | Subsystem |
| :--- | :--- | :--- |
| `check_safety` | Fast first-failure gate across all 33 invariant rules | Safety Core |
| `verified_patch` | Atomic pre-check -> in-memory patch -> post-check -> disk commit | Safety Core |
| `synthesize_contract` | Generates type scaffolding and deterministic invariant contracts | Synthesis |
| `verify_contract` | Verifies generated code against synthesized formal contracts | Synthesis |
| `extract_intent_slice` | Extracts verbatim token-budgeted AST slices matching user intent | Analysis |
| `prepare_context` | Full-file-plus-LOCUS or exact verbatim budget-aware context assembly | Analysis |
| `get_blast_radius` | Computes downstream caller dependency graph and breaking risks | Semantic Graph |
| `resolve_symbol` | Resolves symbol definitions, types, and cross-file references | Semantic Graph |
| `find_references` | Finds all usage sites of a symbol across the workspace | Semantic Graph |
| `index_graph` | Re-indexes workspace semantic and call dependency graphs | Semantic Graph |
| `skeletonize` | Generates lightweight structural AST skeleton of a file | Analysis |
| `patch_symbol` | Surgically replaces a specific function or struct AST node | Patching |
| `begin_tx` | Initiates a multi-file ACID workspace transaction | ACID Transactions |
| `stage_tx` | Stages file modifications into transactional shadow buffer | ACID Transactions |
| `commit_tx` | Atomically validates and commits staged workspace changes | ACID Transactions |
| `rollback_tx` | Aborts transaction and discards shadow staging | ACID Transactions |
| `auto_remediate` | Automatically applies deterministic fixes for AST errors | Self-Healing |
| `morph_ast` | Deterministic AST transformations (JSX repair, hook hoisting) | Self-Healing |
| `acquire_symbol_lease` | Locks a specific symbol with TTL for agent concurrency | Swarm OCC |
| `release_symbol_lease` | Releases an acquired symbol lock | Swarm OCC |
| `renew_symbol_lease` | Extends the TTL of an active symbol lease | Swarm OCC |
| `acquire_subtree_lease` | Acquires hierarchical wildcard directory/module lease | Swarm OCC |
| `verify_occ_token` | Validates optimistic concurrency version tokens | Swarm OCC |
| `trace_taint_flow` | Traces SSA dataflow taint propagation | Taint Engine |
| `audit_taint_path` | Generates SHA-256 cryptographic audit certificates | Taint Engine |
| `query_cst` | Performs lossless queries against Green-Red syntax trees | CST |
| `simd_vector_search` | Quantized embedding dot-product search | Search |
| `hybrid_search` | Hybrid lexical (BM25) and vector similarity search | Search |
| `semantic_analyze` | Semantic analysis of control flow and side effects | Semantic Graph |
| `verify_proof` | Weakest-precondition proof verification | Formal Verification |
| `explain_violation` | Structured violation report: rule, line/column, snippet, and fix pattern | Safety Core |
| `diff_check` | Native baseline/diff gate with line-shift-resilient fingerprinting and severity policy | Safety Core |
| `check_safety_all` | Runs all 33 invariant rules with configurable severity policy and optional baseline diff | Safety Core |

## Related Projects

- **[ProCraft](https://procraft-9lw.pages.dev)** — 55 free web tools that run entirely in your browser: JSON, text, encoding, colors, developer tools and more. No server, no tracking, no sign-in.

## License & Commercial Rights

`locus-engine` is published under the **Business Source License 1.1 (BSL 1.1)**.

- **Non-Commercial & Evaluation Use:** Free for open-source development, academic research, personal projects, and non-commercial evaluation under BSL 1.1 terms.
- **Commercial & Enterprise Deployments:** Any use in proprietary production environments, commercial SaaS platforms, enterprise multi-agent deployments, or revenue-generating software requires a commercial license agreement from the author.
- **Inquiries:** For commercial licensing terms, bespoke integrations, or enterprise support, please contact the author (**Ahmed Shadi / Ahmad Shady**) via [GitHub](https://github.com/ahmadshady747-create/LOCUS).
