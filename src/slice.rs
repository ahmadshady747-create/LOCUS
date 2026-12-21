//! ContextSlicer — Intent-driven dependency traversal, exact-text context packaging,
//! relevance ranking, and token-budget-aware context construction.
//!
//! Design principle (v2.6.0): Context must NEVER make a solvable task unsolvable.
//! - Default `prepare_context` uses `FullFilePlusLocus` whenever the file fits within
//!   the caller's token budget: the complete verbatim source file is preserved alongside
//!   LOCUS's relevance-ranked symbol index, focus excerpt, and structural skeleton.
//! - When a file exceeds the token budget, `ExactVerbatimSlice` packs unmodified,
//!   indentation-preserving verbatim spans from `source` in relevance order, verified
//!   to be exact substrings of `source` so SEARCH/REPLACE patches always apply cleanly.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

use crate::diff::AstDiffEngine;
use crate::graph::SymbolGraph;
use crate::types::{Language, SymbolKind, SymbolNode};

/// Default token budget for `prepare_context` (covers full files up to ~48 KB verbatim).
pub const DEFAULT_CONTEXT_TOKEN_BUDGET: usize = 12_000;

/// Context assembly strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ContextMode {
    /// Complete verbatim file PLUS LOCUS structural map, focus excerpt, and relevance ranking.
    #[default]
    FullFilePlusLocus,
    /// Budget-constrained verbatim spans (imports + target + relevance-ranked neighbors)
    /// guaranteed to be exact substrings of the original file for SEARCH/REPLACE.
    ExactVerbatimSlice,
    /// Legacy minimal slice (target body + dependency signature stubs).
    MinimalSlice,
}

impl ContextMode {
    pub fn from_str_opt(s: Option<&str>) -> Self {
        match s.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
            Some("exact_slice") | Some("exact_verbatim_slice") | Some("slice") => {
                Self::ExactVerbatimSlice
            }
            Some("minimal") | Some("minimal_slice") | Some("skeleton_only") => Self::MinimalSlice,
            _ => Self::FullFilePlusLocus,
        }
    }
}

/// A symbol ranked by structural and lexical relevance to the target intent.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RankedSymbol {
    pub name: String,
    pub kind: SymbolKind,
    pub start_line: usize,
    pub end_line: usize,
    pub byte_start: usize,
    pub byte_end: usize,
    pub hop_distance: Option<usize>,
    pub relevance_score: f64,
    pub included_verbatim: bool,
}

/// High-density AST context slice containing symbols relevant to a specific target intent.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntentSlice {
    pub target_symbol: String,
    pub depth: usize,
    pub included_symbols: Vec<String>,
    pub sliced_code: String,
    pub token_reduction_percent: f64,
    pub latency_ms: f64,
    #[serde(default)]
    pub context_mode: ContextMode,
    #[serde(default)]
    pub exact_text_verified: bool,
    #[serde(default)]
    pub full_file_included: bool,
    #[serde(default)]
    pub estimated_tokens: usize,
    #[serde(default)]
    pub token_budget: Option<usize>,
    #[serde(default)]
    pub relevance_ranked_symbols: Vec<RankedSymbol>,
}

/// Complete context package returned by `ContextSlicer::prepare_context`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreparedContext {
    pub context_mode: ContextMode,
    pub full_file_included: bool,
    pub full_source: Option<String>,
    pub focus_excerpt: Option<String>,
    pub exact_text_verified: bool,
    pub estimated_tokens: usize,
    pub token_budget: usize,
    pub file_skeleton: String,
    pub token_savings_percent: f64,
    pub relevance_ranked_symbols: Vec<RankedSymbol>,
    pub latency_ms: f64,
}

pub struct ContextSlicer;

impl ContextSlicer {
    /// Fast deterministic token estimate (~4 bytes/token, matching standard BPE averages).
    pub fn estimate_tokens(text: &str) -> usize {
        text.len().div_ceil(4)
    }

    /// Clamps `idx` down to a valid UTF-8 character boundary within `s`.
    fn floor_char_boundary(s: &str, idx: usize) -> usize {
        let mut i = idx.min(s.len());
        while i > 0 && !s.is_char_boundary(i) {
            i -= 1;
        }
        i
    }

    /// Clamps `idx` up to a valid UTF-8 character boundary within `s`.
    fn ceil_char_boundary(s: &str, idx: usize) -> usize {
        let mut i = idx.min(s.len());
        while i < s.len() && !s.is_char_boundary(i) {
            i += 1;
        }
        i
    }

    /// Extracts an exact, indentation-preserving verbatim span of `node` from `source`
    /// starting at the beginning of `node`'s line so SEARCH/REPLACE blocks match verbatim.
    fn extract_verbatim_span<'a>(source: &'a str, node: &SymbolNode) -> &'a str {
        let start = Self::floor_char_boundary(source, node.byte_start);
        let line_start = source[..start].rfind('\n').map(|p| p + 1).unwrap_or(0);
        let end = Self::ceil_char_boundary(source, node.byte_end);
        let safe_end = end.max(line_start).min(source.len());
        source[line_start..safe_end].trim_end_matches(['\r', '\n'])
    }

    /// Truncates a verbatim span to at most `max_bytes` on a UTF-8 char boundary and line
    /// boundary (preserving at least the first line/char if `max_bytes` is smaller than line 1).
    /// Callers apply a 16-byte minimum-excerpt floor (`effective_budget.saturating_mul(4).max(16)`)
    /// so tiny token budgets (e.g. `budget = 1` or `3`) still emit a usable verbatim prefix
    /// rather than an empty or mid-identifier fragment. Always returns an exact substring of `source`.
    fn truncate_verbatim_to_budget(span_text: &str, max_bytes: usize) -> &str {
        if span_text.len() <= max_bytes {
            return span_text;
        }
        let boundary = Self::floor_char_boundary(span_text, max_bytes);
        if let Some(nl) = span_text[..boundary].rfind('\n') {
            span_text[..nl].trim_end_matches('\r')
        } else if boundary > 0 {
            &span_text[..boundary]
        } else {
            let first_char_end = span_text.chars().next().map(|c| c.len_utf8()).unwrap_or(0);
            &span_text[..first_char_end]
        }
    }

    /// Computes 1-indexed `(start_line, end_line)` for a byte span in `source`.
    fn byte_span_to_lines(source: &str, byte_start: usize, byte_end: usize) -> (usize, usize) {
        let s = Self::floor_char_boundary(source, byte_start);
        let e = Self::ceil_char_boundary(source, byte_end).max(s);
        let start_line = source[..s].bytes().filter(|&b| b == b'\n').count() + 1;
        let span_newlines = source[s..e]
            .trim_end_matches(['\r', '\n'])
            .bytes()
            .filter(|&b| b == b'\n')
            .count();
        (start_line, start_line + span_newlines)
    }

    /// Finds a target node in `graph` by exact name, or by unqualified suffix for qualified
    /// names such as `Blueprint.__init__` or `Engine::execute`.
    fn find_target_node<'a>(graph: &'a SymbolGraph, target_symbol: &str) -> Option<&'a SymbolNode> {
        if let Some(exact) = graph.nodes.values().find(|n| n.name == target_symbol) {
            return Some(exact);
        }
        let suffix = target_symbol
            .rsplit(['.', ':'])
            .next()
            .filter(|s| !s.is_empty() && *s != target_symbol)?;
        graph.nodes.values().find(|n| n.name == suffix)
    }

    /// Collects all top-level import/directive lines verbatim across the entire file
    /// (not limited to the first 15 lines, so files with long license headers or docstrings
    /// never lose their imports).
    fn extract_top_level_imports(source: &str) -> Vec<&str> {
        let mut imports = Vec::new();
        let mut in_triple_double = false;
        let mut in_triple_single = false;

        for line in source.lines() {
            let trimmed = line.trim();
            if in_triple_double {
                if trimmed.contains("\"\"\"") {
                    in_triple_double = false;
                }
                continue;
            }
            if in_triple_single {
                if trimmed.contains("'''") {
                    in_triple_single = false;
                }
                continue;
            }
            if trimmed.starts_with("\"\"\"") && trimmed.matches("\"\"\"").count() == 1 {
                in_triple_double = true;
                continue;
            }
            if trimmed.starts_with("'''") && trimmed.matches("'''").count() == 1 {
                in_triple_single = true;
                continue;
            }

            // Only top-level (unindented) import lines so we preserve exact verbatim lines
            let is_top_level = !line.starts_with(' ') && !line.starts_with('\t');
            if is_top_level
                && (trimmed.starts_with("import ")
                    || trimmed.starts_with("from ")
                    || trimmed.starts_with("use ")
                    || trimmed.starts_with("\"use client\"")
                    || trimmed.starts_with("'use client'"))
            {
                imports.push(line);
            }
        }
        imports
    }

    /// Computes BFS hop distances from `target_id` and ranks all symbols in `graph` by
    /// structural proximity + lexical affinity to `target_symbol`.
    fn rank_symbols(
        source: &str,
        graph: &SymbolGraph,
        target_symbol: Option<&str>,
        depth: usize,
    ) -> (Option<u64>, Vec<RankedSymbol>) {
        let target_node = target_symbol.and_then(|sym| Self::find_target_node(graph, sym));
        let target_id = target_node.map(|n| n.id);
        let mut distances: HashMap<u64, usize> = HashMap::new();

        if let Some(tid) = target_id {
            let mut queue: VecDeque<(u64, usize)> = VecDeque::new();
            distances.insert(tid, 0);
            queue.push_back((tid, 0));

            while let Some((curr_id, curr_depth)) = queue.pop_front() {
                if curr_depth >= depth {
                    continue;
                }
                for edge in &graph.edges {
                    let neighbor = if edge.from_id == curr_id {
                        Some(edge.to_id)
                    } else if edge.to_id == curr_id {
                        Some(edge.from_id)
                    } else {
                        None
                    };
                    if let Some(nid) = neighbor {
                        if let std::collections::hash_map::Entry::Vacant(e) = distances.entry(nid) {
                            e.insert(curr_depth + 1);
                            queue.push_back((nid, curr_depth + 1));
                        }
                    }
                }
            }
        }

        let target_lower = target_symbol.map(|s| s.to_ascii_lowercase());
        let target_span = target_node.map(|n| (n.byte_start, n.byte_end));

        let mut ranked: Vec<RankedSymbol> = graph
            .nodes
            .values()
            .map(|node| {
                let hop = distances.get(&node.id).copied();
                let mut score = match hop {
                    Some(0) => 1.0,
                    Some(1) => 0.75,
                    Some(2) => 0.50,
                    Some(d) => (0.40 / (d as f64)).max(0.10),
                    None => 0.05,
                };

                // Boost enclosing class/impl if it contains the target symbol
                if let Some((ts, te)) = target_span {
                    if node.byte_start <= ts && node.byte_end >= te && Some(node.id) != target_id {
                        score = score.max(0.85);
                    }
                }

                // Lexical affinity tie-breaker
                if let Some(ref tl) = target_lower {
                    let nl = node.name.to_ascii_lowercase();
                    if nl == *tl {
                        score = score.max(0.95);
                    } else if nl.contains(tl.as_str()) || tl.contains(nl.as_str()) {
                        score = (score + 0.15).min(0.94);
                    }
                }

                let (start_line, end_line) =
                    Self::byte_span_to_lines(source, node.byte_start, node.byte_end);

                RankedSymbol {
                    name: node.name.clone(),
                    kind: node.kind.clone(),
                    start_line,
                    end_line,
                    byte_start: node.byte_start,
                    byte_end: node.byte_end,
                    hop_distance: hop,
                    relevance_score: (score * 1000.0).round() / 1000.0,
                    included_verbatim: false,
                }
            })
            .collect();

        ranked.sort_by(|a, b| {
            b.relevance_score
                .partial_cmp(&a.relevance_score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.byte_start.cmp(&b.byte_start))
        });

        (target_id, ranked)
    }

    /// Redesigned context preparation pipeline (`FullFilePlusLocus` with budget-aware
    /// fallback to `ExactVerbatimSlice` and exact-text verification).
    ///
    /// Guarantees:
    /// 1. If the file fits within `token_budget` (and mode is `FullFilePlusLocus`), the
    ///    complete verbatim `source` is returned in `full_source` — no code is ever deleted.
    /// 2. If the file exceeds `token_budget` (or `ExactVerbatimSlice` is requested),
    ///    unmodified verbatim spans (imports + target + relevance-ranked neighbors) are
    ///    packed up to `token_budget`, and every emitted span is verified as an exact
    ///    substring of `source` (`exact_text_verified == true`).
    pub fn prepare_context(
        source: &str,
        target_symbol: Option<&str>,
        depth: usize,
        lang: Language,
        token_budget: usize,
        requested_mode: ContextMode,
    ) -> PreparedContext {
        let start = Instant::now();
        let effective_budget = if token_budget == 0 {
            DEFAULT_CONTEXT_TOKEN_BUDGET
        } else {
            token_budget
        };

        let mut graph = SymbolGraph::new();
        graph.index_file_content("target", source, lang);

        let skeleton = AstDiffEngine::skeletonize(source, lang);
        let token_savings = SymbolGraph::calculate_token_savings(source, &skeleton);
        let (target_id, mut ranked) = Self::rank_symbols(source, &graph, target_symbol, depth);

        let full_tokens = Self::estimate_tokens(source);

        // Mode 1: Full-file-plus-LOCUS when requested and within budget
        if requested_mode == ContextMode::FullFilePlusLocus && full_tokens <= effective_budget {
            let focus_excerpt = target_id
                .and_then(|tid| graph.nodes.get(&tid))
                .map(|node| Self::extract_verbatim_span(source, node).to_string());

            let excerpt_ok = focus_excerpt
                .as_ref()
                .map(|ex| source.contains(ex.as_str()))
                .unwrap_or(true);

            for sym in &mut ranked {
                sym.included_verbatim = true;
            }

            return PreparedContext {
                context_mode: ContextMode::FullFilePlusLocus,
                full_file_included: true,
                full_source: Some(source.to_string()),
                focus_excerpt,
                exact_text_verified: excerpt_ok,
                estimated_tokens: full_tokens,
                token_budget: effective_budget,
                file_skeleton: skeleton,
                token_savings_percent: token_savings,
                relevance_ranked_symbols: ranked,
                latency_ms: start.elapsed().as_secs_f64() * 1000.0,
            };
        }

        // Mode 2: Budget-constrained ExactVerbatimSlice (or explicit ExactVerbatimSlice)
        let mut selected_spans: Vec<(usize, usize, String)> = Vec::new();
        let mut used_tokens = 0usize;

        // Reserve budget for top-level imports only when budget can hold imports + target code
        let imports = Self::extract_top_level_imports(source);
        let raw_imports_block = imports.join("\n");
        let raw_imports_tokens = Self::estimate_tokens(&raw_imports_block);
        let imports_block =
            if !raw_imports_block.is_empty() && raw_imports_tokens + 4 < effective_budget {
                used_tokens += raw_imports_tokens;
                raw_imports_block
            } else {
                String::new()
            };

        // Greedily pack verbatim symbol spans in relevance order without exceeding budget
        let mut covered_ranges: Vec<(usize, usize)> = Vec::new();
        for sym in &mut ranked {
            // Skip spans already fully contained inside an already-selected enclosing span
            if covered_ranges
                .iter()
                .any(|&(s, e)| sym.byte_start >= s && sym.byte_end <= e)
            {
                sym.included_verbatim = true;
                continue;
            }
            if let Some(node) = graph
                .nodes
                .values()
                .find(|n| n.byte_start == sym.byte_start && n.name == sym.name)
            {
                let full_span_text = Self::extract_verbatim_span(source, node);
                let is_primary = Some(node.id) == target_id || selected_spans.is_empty();
                let remaining_tokens = effective_budget.saturating_sub(used_tokens);
                let span_text =
                    if is_primary && Self::estimate_tokens(full_span_text) > effective_budget {
                        let max_bytes = effective_budget.saturating_mul(4).max(16);
                        Self::truncate_verbatim_to_budget(full_span_text, max_bytes)
                    } else {
                        full_span_text
                    };
                let span_tokens = Self::estimate_tokens(span_text);
                if is_primary || span_tokens <= remaining_tokens {
                    selected_spans.push((sym.start_line, sym.end_line, span_text.to_string()));
                    covered_ranges.push((sym.byte_start, sym.byte_end));
                    used_tokens += span_tokens;
                    sym.included_verbatim = true;
                }
            }
        }

        // Sort selected spans in source order for natural reading
        selected_spans.sort_by_key(|(start_line, _, _)| *start_line);

        let mut exact_verified = true;
        let mut assembled = String::new();
        if !imports_block.is_empty() {
            assembled.push_str(&imports_block);
            assembled.push_str("\n\n");
        }

        if selected_spans.is_empty() {
            // Fallback when no symbols were indexed: take exact verbatim prefix up to budget on line boundary
            let max_bytes = effective_budget.saturating_mul(4).min(source.len());
            let boundary = Self::floor_char_boundary(source, max_bytes);
            let cut = source[..boundary].rfind('\n').unwrap_or(boundary);
            let prefix = source[..cut].trim_end_matches(['\r', '\n']);
            exact_verified = source.contains(prefix);
            assembled.push_str(prefix);
        } else {
            for (idx, (_s_line, _e_line, span_text)) in selected_spans.iter().enumerate() {
                if !source.contains(span_text.as_str()) {
                    exact_verified = false;
                }
                if idx > 0 {
                    assembled.push_str("\n\n");
                }
                assembled.push_str(span_text);
            }
        }

        let focus_excerpt = assembled.trim_end_matches(['\r', '\n']).to_string();
        if selected_spans.len() <= 1 && imports_block.is_empty() {
            exact_verified = exact_verified && source.contains(focus_excerpt.as_str());
        }
        let est_tokens = Self::estimate_tokens(&focus_excerpt);

        PreparedContext {
            context_mode: ContextMode::ExactVerbatimSlice,
            full_file_included: false,
            full_source: None,
            focus_excerpt: Some(focus_excerpt),
            exact_text_verified: exact_verified,
            estimated_tokens: est_tokens,
            token_budget: effective_budget,
            file_skeleton: skeleton,
            token_savings_percent: token_savings,
            relevance_ranked_symbols: ranked,
            latency_ms: start.elapsed().as_secs_f64() * 1000.0,
        }
    }

    /// Budget-aware intent slice extraction supporting `FullFilePlusLocus`,
    /// `ExactVerbatimSlice`, and `MinimalSlice` modes.
    pub fn slice_with_budget(
        source: &str,
        target_symbol: &str,
        depth: usize,
        lang: Language,
        token_budget: usize,
        mode: ContextMode,
    ) -> IntentSlice {
        if mode == ContextMode::MinimalSlice {
            return Self::slice_from_source(source, target_symbol, depth, lang);
        }

        let start = Instant::now();
        let pkg =
            Self::prepare_context(source, Some(target_symbol), depth, lang, token_budget, mode);

        let sliced_code = if pkg.full_file_included {
            pkg.full_source.unwrap_or_default()
        } else {
            pkg.focus_excerpt.unwrap_or_default()
        };

        let included_symbols: Vec<String> = pkg
            .relevance_ranked_symbols
            .iter()
            .filter(|s| s.included_verbatim)
            .map(|s| s.name.clone())
            .collect();

        let original_len = (source.len() as f64).max(1.0);
        let reduction = 100.0 * (1.0 - (sliced_code.len() as f64 / original_len)).max(0.0);

        IntentSlice {
            target_symbol: target_symbol.to_string(),
            depth,
            included_symbols,
            sliced_code,
            token_reduction_percent: reduction,
            latency_ms: start.elapsed().as_secs_f64() * 1000.0,
            context_mode: pkg.context_mode,
            exact_text_verified: pkg.exact_text_verified,
            full_file_included: pkg.full_file_included,
            estimated_tokens: pkg.estimated_tokens,
            token_budget: Some(pkg.token_budget),
            relevance_ranked_symbols: pkg.relevance_ranked_symbols,
        }
    }

    /// Extracts a context slice around `target_symbol` from a single source file.
    /// Preserves exact indentation of the target symbol span and scans all top-level imports.
    pub fn slice_from_source(
        source: &str,
        target_symbol: &str,
        depth: usize,
        lang: Language,
    ) -> IntentSlice {
        let start = Instant::now();

        let mut graph = SymbolGraph::new();
        graph.index_file_content("target", source, lang);

        let target_node = Self::find_target_node(&graph, target_symbol);
        let target = match target_node {
            Some(t) => t,
            None => {
                let skeleton = AstDiffEngine::skeletonize(source, lang);
                let latency_ms = start.elapsed().as_secs_f64() * 1000.0;
                let reduction = if source.is_empty() {
                    0.0
                } else {
                    let denom = (source.len() as f64).max(1.0);
                    100.0 * (1.0 - (skeleton.len() as f64 / denom)).max(0.0)
                };
                let est = Self::estimate_tokens(&skeleton);

                return IntentSlice {
                    target_symbol: target_symbol.to_string(),
                    depth,
                    included_symbols: Vec::new(),
                    sliced_code: skeleton,
                    token_reduction_percent: reduction,
                    latency_ms,
                    context_mode: ContextMode::MinimalSlice,
                    exact_text_verified: false,
                    full_file_included: false,
                    estimated_tokens: est,
                    token_budget: None,
                    relevance_ranked_symbols: Vec::new(),
                };
            }
        };
        let target_id = target.id;

        // BFS traversal over graph edges up to `depth`
        let mut visited: HashSet<u64> = HashSet::new();
        let mut queue: VecDeque<(u64, usize)> = VecDeque::new();

        visited.insert(target_id);
        queue.push_back((target_id, 0));

        while let Some((curr_id, curr_depth)) = queue.pop_front() {
            if curr_depth >= depth {
                continue;
            }

            for edge in &graph.edges {
                if edge.from_id == curr_id && !visited.contains(&edge.to_id) {
                    visited.insert(edge.to_id);
                    queue.push_back((edge.to_id, curr_depth + 1));
                } else if edge.to_id == curr_id && !visited.contains(&edge.from_id) {
                    visited.insert(edge.from_id);
                    queue.push_back((edge.from_id, curr_depth + 1));
                }
            }
        }

        // Collect relevant nodes
        let mut relevant_nodes: Vec<_> = graph
            .nodes
            .values()
            .filter(|n| visited.contains(&n.id))
            .collect();
        relevant_nodes.sort_by_key(|n| n.byte_start);

        let included_symbols: Vec<String> = relevant_nodes.iter().map(|n| n.name.clone()).collect();
        let (_, ranked) = Self::rank_symbols(source, &graph, Some(target_symbol), depth);

        // Build sliced code
        let comment_prefix = if lang == Language::Python { "#" } else { "//" };
        let mut slice = String::with_capacity(source.len() / 2);
        slice.push_str(&format!(
            "{} --- LOCUS Intent Slice for: '{}' (Depth: {}) ---\n",
            comment_prefix, target_symbol, depth
        ));

        // Preserve all top-level header imports/directives across the entire file
        for import_line in Self::extract_top_level_imports(source) {
            slice.push_str(import_line);
            slice.push('\n');
        }
        slice.push('\n');

        let mut target_exact_verified = false;
        for node in relevant_nodes {
            if node.id == target_id {
                // For target symbol, include its exact verbatim implementation (preserving indentation)
                let span = Self::extract_verbatim_span(source, node);
                target_exact_verified = source.contains(span);
                slice.push_str(span);
                slice.push_str("\n\n");
            } else {
                // For dependencies, include only signature / interface skeleton
                slice.push_str(&format!(
                    "{} [Dependency Signature: {:?}]\n",
                    comment_prefix, node.kind
                ));
                slice.push_str(&node.signature);
                if lang == Language::Rust {
                    if !node.signature.ends_with(';') {
                        slice.push_str(";\n\n");
                    } else {
                        slice.push_str("\n\n");
                    }
                } else if lang.is_frontend() {
                    slice.push_str(";\n\n");
                } else {
                    slice.push_str(":\n    ...\n\n");
                }
            }
        }

        let latency_ms = start.elapsed().as_secs_f64() * 1000.0;
        let original_len = (source.len() as f64).max(1.0);
        let final_code = slice.trim_end().to_string();
        let slice_len = final_code.len() as f64;
        let token_reduction_percent = 100.0 * (1.0 - (slice_len / original_len)).max(0.0);
        let est = Self::estimate_tokens(&final_code);

        IntentSlice {
            target_symbol: target_symbol.to_string(),
            depth,
            included_symbols,
            sliced_code: final_code,
            token_reduction_percent,
            latency_ms,
            context_mode: ContextMode::MinimalSlice,
            exact_text_verified: target_exact_verified,
            full_file_included: false,
            estimated_tokens: est,
            token_budget: None,
            relevance_ranked_symbols: ranked,
        }
    }

    /// Extracts a context slice across an entire multi-file `SymbolGraph`.
    pub fn slice_from_graph(graph: &SymbolGraph, target_symbol: &str, depth: usize) -> IntentSlice {
        let start = Instant::now();

        let target_node = Self::find_target_node(graph, target_symbol);
        let target = match target_node {
            Some(t) => t,
            None => {
                let latency_ms = start.elapsed().as_secs_f64() * 1000.0;
                let msg = format!(
                    "// Target symbol '{}' not found in SymbolGraph.",
                    target_symbol
                );
                let est = Self::estimate_tokens(&msg);
                return IntentSlice {
                    target_symbol: target_symbol.to_string(),
                    depth,
                    included_symbols: Vec::new(),
                    sliced_code: msg,
                    token_reduction_percent: 0.0,
                    latency_ms,
                    context_mode: ContextMode::MinimalSlice,
                    exact_text_verified: false,
                    full_file_included: false,
                    estimated_tokens: est,
                    token_budget: None,
                    relevance_ranked_symbols: Vec::new(),
                };
            }
        };
        let target_id = target.id;

        let mut visited: HashSet<u64> = HashSet::new();
        let mut queue: VecDeque<(u64, usize)> = VecDeque::new();

        visited.insert(target_id);
        queue.push_back((target_id, 0));

        while let Some((curr_id, curr_depth)) = queue.pop_front() {
            if curr_depth >= depth {
                continue;
            }

            for edge in &graph.edges {
                if edge.from_id == curr_id && !visited.contains(&edge.to_id) {
                    visited.insert(edge.to_id);
                    queue.push_back((edge.to_id, curr_depth + 1));
                } else if edge.to_id == curr_id && !visited.contains(&edge.from_id) {
                    visited.insert(edge.from_id);
                    queue.push_back((edge.from_id, curr_depth + 1));
                }
            }
        }

        let mut relevant_nodes: Vec<_> = graph
            .nodes
            .values()
            .filter(|n| visited.contains(&n.id))
            .collect();
        relevant_nodes.sort_by_key(|n| (&n.file, n.byte_start));

        let included_symbols: Vec<String> = relevant_nodes.iter().map(|n| n.name.clone()).collect();

        let mut slice = String::new();
        slice.push_str(&format!(
            "// --- LOCUS Multi-File Intent Slice: '{}' (Indexed Symbols: {}, Depth: {}) ---\n\n",
            target_symbol,
            included_symbols.len(),
            depth
        ));

        let mut current_file = "";
        for node in relevant_nodes {
            if node.file != current_file {
                current_file = &node.file;
                slice.push_str(&format!("// File: {}\n", current_file));
            }

            if node.id == target_id {
                slice.push_str(&format!(
                    "// [Target Symbol Definition]\n{}\n\n",
                    node.signature
                ));
            } else {
                slice.push_str(&format!(
                    "// [Dependency Signature: {:?}]\n{};\n\n",
                    node.kind, node.signature
                ));
            }
        }

        let latency_ms = start.elapsed().as_secs_f64() * 1000.0;
        let final_code = slice.trim_end().to_string();
        let total_nodes = graph.nodes.len().max(1) as f64;
        let reduction = 100.0 * (1.0 - (included_symbols.len() as f64 / total_nodes)).max(0.0);
        let est = Self::estimate_tokens(&final_code);

        IntentSlice {
            target_symbol: target_symbol.to_string(),
            depth,
            included_symbols,
            sliced_code: final_code,
            token_reduction_percent: reduction,
            latency_ms,
            context_mode: ContextMode::MinimalSlice,
            exact_text_verified: false,
            full_file_included: false,
            estimated_tokens: est,
            token_budget: None,
            relevance_ranked_symbols: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_slice_from_source_rust() {
        let code = r#"
use std::collections::HashMap;

pub struct Config {
    pub timeout: u64,
}

pub struct Engine {
    config: Config,
}

impl Engine {
    pub fn new(config: Config) -> Self {
        Self { config }
    }

    pub fn execute(&self) -> bool {
        self.config.timeout > 0
    }
}
"#;
        let slice = ContextSlicer::slice_from_source(code, "execute", 2, Language::Rust);
        assert_eq!(slice.target_symbol, "execute");
        assert!(slice.included_symbols.contains(&"execute".to_string()));
        assert!(slice.sliced_code.contains("pub fn execute(&self) -> bool"));
        assert!(slice.exact_text_verified);
        assert!(slice.latency_ms < 50.0);
    }

    #[test]
    fn test_slice_from_source_tsx() {
        let component = r#"
import React, { useState } from 'react';

export interface ButtonProps {
    label: string;
    onClick: () => void;
}

export function ActionButton({ label, onClick }: ButtonProps) {
    const handleClick = () => {
        onClick();
    };

    return <button onClick={handleClick}>{label}</button>;
}
"#;
        let slice = ContextSlicer::slice_from_source(component, "ActionButton", 1, Language::Tsx);
        assert_eq!(slice.target_symbol, "ActionButton");
        assert!(slice.sliced_code.contains("export function ActionButton"));
        assert!(slice.exact_text_verified);
        assert!(slice.latency_ms < 50.0);
    }

    #[test]
    fn test_slice_from_source_python() {
        let code = r#"import math

def helper_unrelated(x: int) -> int:
    return x * 100

def target_func(a: int) -> int:
    """This is the docstring of target func.
    It specifies the algorithmic invariant.
    """
    return a + 1
"#;
        let slice = ContextSlicer::slice_from_source(code, "target_func", 1, Language::Python);
        assert_eq!(slice.target_symbol, "target_func");
        assert!(slice.sliced_code.contains("import math"));
        assert!(slice
            .sliced_code
            .contains("def target_func(a: int) -> int:"));
        assert!(slice
            .sliced_code
            .contains("This is the docstring of target func."));
        assert!(slice
            .sliced_code
            .contains("It specifies the algorithmic invariant."));
        // Surrounding unrelated function must be pruned in MinimalSlice mode!
        assert!(!slice.sliced_code.contains("helper_unrelated"));
        assert!(!slice.sliced_code.contains("return x * 100"));
        assert!(slice.exact_text_verified);
        assert!(slice.latency_ms < 50.0);
    }

    #[test]
    fn test_prepare_context_full_file_plus_locus_exact_text() {
        let code = r#"# License line 1
# License line 2
# License line 3
# License line 4
# License line 5
# License line 6
# License line 7
# License line 8
# License line 9
# License line 10
# License line 11
# License line 12
# License line 13
# License line 14
# License line 15
# License line 16
import typing as t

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
"#;
        let pkg = ContextSlicer::prepare_context(
            code,
            Some("Blueprint.__init__"),
            2,
            Language::Python,
            DEFAULT_CONTEXT_TOKEN_BUDGET,
            ContextMode::FullFilePlusLocus,
        );
        assert_eq!(pkg.context_mode, ContextMode::FullFilePlusLocus);
        assert!(pkg.full_file_included);
        assert_eq!(pkg.full_source.as_deref(), Some(code));
        assert!(pkg.exact_text_verified);
        let excerpt = pkg.focus_excerpt.expect("focus excerpt expected");
        assert!(
            code.contains(&excerpt),
            "focus excerpt must be exact verbatim substring"
        );
        assert!(excerpt.contains("    def __init__("));
        assert!(excerpt.contains("raise ValueError"));
    }

    #[test]
    fn test_prepare_context_budget_constrained_exact_slice() {
        let mut code = String::from("import os\n\n");
        for i in 0..40 {
            code.push_str(&format!(
                "def filler_{i}(x: int) -> int:\n    return x + {i}\n\n"
            ));
        }
        code.push_str("def target_bug(items: list) -> int:\n    if not items:\n        return 0\n    return items[0]\n");

        let pkg = ContextSlicer::prepare_context(
            &code,
            Some("target_bug"),
            1,
            Language::Python,
            120, // tight budget forces ExactVerbatimSlice
            ContextMode::FullFilePlusLocus,
        );
        assert_eq!(pkg.context_mode, ContextMode::ExactVerbatimSlice);
        assert!(!pkg.full_file_included);
        assert!(pkg.exact_text_verified);
        let excerpt = pkg.focus_excerpt.expect("focus excerpt expected");
        assert!(excerpt.contains("import os"));
        assert!(excerpt.contains("def target_bug(items: list) -> int:"));
        assert!(excerpt.contains("return items[0]"));
        assert_eq!(pkg.relevance_ranked_symbols[0].name, "target_bug");
    }
}
