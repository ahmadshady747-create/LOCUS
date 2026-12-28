//! Canonical Loop Bounds & Guard-Aware Array Bounds Prover.
//!
//! Performs scoped, syntax-aware guard recognition across Rust, TypeScript/JavaScript,
//! and Python to prove `0 <= idx < target.len()` (or `min_len(target) > const_idx`)
//! without weakening detection of genuinely unguarded array indexing:
//! - Canonical loops (JS/TS `for`/`while`, Rust `for .. in 0..len`/`while`, Python `for .. in range(len(..))`/`while`)
//! - Length aliases (`let n = arr.len()`, `const n = arr.length`, `n = len(arr)`)
//! - Nested loops (checks all enclosing loop invariants, not only the innermost)
//! - Conditional truthiness & length guards (`if xs:`, `if !xs.is_empty()`, `if len(xs) > k`, `if i < xs.len()`)
//! - Early-return / early-exit dominance guards (`if not xs: return`, `if xs.is_empty() { return; }`, `if n <= 2 { return ...; }`)
//! - Exception-handling guards (Python `try: ... except IndexError:`, JS/TS `try { ... } catch`)
//! - Match arm guards and non-empty match arms
//! - Known-size constructions (`vec![v; N]`, `vec![v; n]` with lower-bounded `n`, `[v] * N`, array literals)
//! - Two-pointer loops (`while left < right` with `right = target.len() - 1`)

#![forbid(unsafe_code)]

use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

/// Active induction variable invariant within a lexical loop scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoopInvariant {
    pub target: String,
    pub induction_var: String,
    pub body_start: usize,
    pub body_end: usize,
}

/// Scoped lower-bound proof on a collection's length: `target.len() >= min_len` within `[start, end]`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MinLenGuard {
    target: String,
    min_len: usize,
    start: usize,
    end: usize,
}

/// Scoped lower-bound proof on an integer variable: `var >= min_val` within `[start, end]`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ScalarLowerBound {
    var: String,
    min_val: usize,
    start: usize,
    end: usize,
}

/// Scoped dynamic index guard: `index < target.len()` within `[start, end]`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct IndexGuard {
    target: String,
    index_var: String,
    start: usize,
    end: usize,
}

/// Scoped positive-offset index guard: `index_var + min_offset < target.len()` within `[start, end]`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct OffsetGuard {
    target: String,
    index_var: String,
    min_offset: usize,
    start: usize,
    end: usize,
}

/// Scoped `try`/`except IndexError` (Python) or `try`/`catch` (JS/TS) region.
#[derive(Debug, Clone, PartialEq, Eq)]
struct TryGuardSpan {
    start: usize,
    end: usize,
}

/// Length alias: `alias == target.len()` within `[start, end]`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LenAlias {
    alias: String,
    target: String,
    start: usize,
    end: usize,
}

// ---------------------------------------------------------------------------
// Compiled Pattern Regexes
// ---------------------------------------------------------------------------

/// Matches JS/TS `for (let/var/const i = 0; i < target.length; ...)` or `i < alias`.
static RE_FOR_CANONICAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)\bfor\s*\(\s*(?:let|var|const)\s+([a-zA-Z_$][a-zA-Z0-9_$]*)\s*=\s*\d+\s*;\s*([a-zA-Z_$][a-zA-Z0-9_$]*)\s*<\s*([a-zA-Z_$][a-zA-Z0-9_$]*)(?:\s*\.\s*(?:length|byteLength|size|len\s*\(\s*\)))?\s*;[^)]*\)").unwrap()
});

/// Matches `while (i < arr.length)` / `while i < arr.len()` / `while i < len(arr)` / `while i < n`.
static RE_WHILE_PROP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bwhile\s*\(?\s*([a-zA-Z_$][a-zA-Z0-9_$]*)\s*<\s*(?:[a-zA-Z_$][a-zA-Z0-9_$]*\.)*([a-zA-Z_$][a-zA-Z0-9_$]*)\s*\.\s*(?:length|byteLength|size|len\s*\(\s*\))").unwrap()
});

static RE_WHILE_PY_LEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\bwhile\s*\(?\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*<\s*len\s*\(\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\)",
    )
    .unwrap()
});

static RE_WHILE_ALIAS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bwhile\s*\(?\s*([a-zA-Z_$][a-zA-Z0-9_$]*)\s*<\s*([a-zA-Z_$][a-zA-Z0-9_$]*)")
        .unwrap()
});

/// Matches Rust `for i in 0..arr.len()` / `for i in start..arr.len()` / `for i in (0..arr.len()).rev()`.
static RE_RUST_FOR_RANGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bfor\s+([a-zA-Z_][a-zA-Z0-9_]*)\s+in\s+\(?\s*[a-zA-Z0-9_+ \t]*\.\.\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\.\s*(?:len\s*\(\s*\)|length)\s*\)?(?:\.rev\s*\(\s*\))?").unwrap()
});

/// Matches Rust `for i in 0..n` / `for i in start..n` where `n` is a length alias.
static RE_RUST_FOR_ALIAS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bfor\s+([a-zA-Z_][a-zA-Z0-9_]*)\s+in\s+\(?\s*[a-zA-Z0-9_+ \t]*\.\.\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\)?(?:\.rev\s*\(\s*\))?\s*\{").unwrap()
});

/// Matches Python `for i in range(len(arr)):` or `for i in range(start, len(arr)[, step]):`.
static RE_PY_FOR_RANGE_LEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bfor\s+([a-zA-Z_][a-zA-Z0-9_]*)\s+in\s+range\s*\(\s*(?:[^,()]+,\s*)?len\s*\(\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\)\s*(?:,[^)]*)?\)\s*:").unwrap()
});

/// Matches Python `for i in range(n):` or `for i in range(start, n[, step]):` where `n` is a length alias.
static RE_PY_FOR_RANGE_ALIAS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bfor\s+([a-zA-Z_][a-zA-Z0-9_]*)\s+in\s+range\s*\(\s*(?:[^,()]+,\s*)?([a-zA-Z_][a-zA-Z0-9_]*)\s*(?:,[^)]*)?\)\s*:").unwrap()
});

/// Matches length alias assignments: `let n = arr.len()`, `const n = arr.length`, `n = len(arr)`.
static RE_LEN_ALIAS_PROP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:let\s+(?:mut\s+)?|const\s+|var\s+)?([a-zA-Z_$][a-zA-Z0-9_$]*)\s*(?::[^=;\n(){}]+)?=\s*([a-zA-Z_$][a-zA-Z0-9_$]*)\s*\.\s*(?:len\s*\(\s*\)|(?:length|byteLength|size)\b)").unwrap()
});

static RE_LEN_ALIAS_PY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b([a-zA-Z_][a-zA-Z0-9_]*)\s*(?::[^=\n(){}]+)?=\s*len\s*\(\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\)").unwrap()
});

/// Matches two-pointer right bound: `let mut right = arr.len() - 1;` or `right = len(arr) - 1`.
static RE_RIGHT_BOUND_PROP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:let\s+(?:mut\s+)?|const\s+|var\s+)?([a-zA-Z_$][a-zA-Z0-9_$]*)\s*=\s*([a-zA-Z_$][a-zA-Z0-9_$]*)\s*\.\s*(?:len\s*\(\s*\)|length)\s*-\s*1\b").unwrap()
});

static RE_RIGHT_BOUND_ALIAS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:let\s+(?:mut\s+)?|const\s+|var\s+)?([a-zA-Z_$][a-zA-Z0-9_$]*)\s*=\s*([a-zA-Z_$][a-zA-Z0-9_$]*)\s*-\s*1\b").unwrap()
});

static RE_RIGHT_BOUND_PY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b([a-zA-Z_][a-zA-Z0-9_]*)\s*=\s*len\s*\(\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\)\s*-\s*1\b",
    )
    .unwrap()
});

/// Matches `if` headers for Python truthiness: `if xs:` or `if xs and ...:`.
static RE_PY_IF_TRUTHY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^([ \t]*)if\s+([a-zA-Z_][a-zA-Z0-9_]*)\s*(?::|and\b[^:\n]*:)").unwrap()
});

/// Matches Python early exit on empty: `if not xs: return/raise/continue/break`.
static RE_PY_IF_NOT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^([ \t]*)if\s+not\s+([a-zA-Z_][a-zA-Z0-9_]*)\s*:").unwrap());

/// Matches Python `if len(xs) <op> K:` or `if len(xs) == 0:`.
static RE_PY_IF_LEN_CONST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^([ \t]*)if\s+len\s*\(\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\)\s*(>=|>|<=|<|==|!=)\s*(\d+)\s*(?::|and\b[^:\n]*:)").unwrap()
});

/// Matches Python `if i < len(xs)` or `if 0 <= i < len(xs)` or `if len(xs) > i` or `if i >= len(xs)`.
static RE_PY_IF_IDX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^([ \t]*)if\s+(?:\d+\s*<=\s*)?([a-zA-Z_][a-zA-Z0-9_]*)\s*(<|>=)\s*len\s*\(\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\)").unwrap()
});

static RE_PY_IF_LEN_GT_IDX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^([ \t]*)if\s+len\s*\(\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\)\s*(>|<=)\s*([a-zA-Z_][a-zA-Z0-9_]*)").unwrap()
});

/// Matches Rust/JS/TS `if !xs.is_empty()` or `if xs.is_empty()`.
static RE_BRACE_IS_EMPTY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bif\s*\(?\s*(!)?\s*(?:[a-zA-Z_$][a-zA-Z0-9_$]*\.)*([a-zA-Z_$][a-zA-Z0-9_$]*)\s*\.\s*is_empty\s*\(\s*\)").unwrap()
});

/// Matches Rust/JS/TS `if xs.len() <op> K` / `if (xs.length <op> K)`.
static RE_BRACE_LEN_CONST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bif\s*\(?\s*([a-zA-Z_$][a-zA-Z0-9_$]*)\s*(?:\?\.|\.)\s*(?:len\s*\(\s*\)|length|byteLength|size)\s*(>=|>|<=|<|===|==|!==|!=)\s*(\d+)").unwrap()
});

/// Matches reversed Rust/JS/TS `if (0 === xs.length)` / `if (1 > xs.length)` / `if (2 <= xs.len())`.
static RE_BRACE_CONST_LEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bif\s*\(?\s*(\d+)\s*(===|==|!==|!=|>=|>|<=|<)\s*([a-zA-Z_$][a-zA-Z0-9_$]*)\s*(?:\?\.|\.)\s*(?:len\s*\(\s*\)|length|byteLength|size)").unwrap()
});

/// Matches single-assignment collection aliases in Rust/JS/TS (works both single-line and multi-line):
/// `let ys = xs;`, `let ys = &mut xs;`, `const ys = xs;`.
static RE_SIMPLE_ALIAS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:let\s+(?:mut\s+)?|const\s+|var\s+)([a-zA-Z_$][a-zA-Z0-9_$]*)\s*(?::[^=;\n(){}]+)?=\s*(?:&mut\s+|&\s*)?([a-zA-Z_$][a-zA-Z0-9_$]*)(?:\s*\.\s*(?:to_vec|clone)\s*\(\s*\))?\s*;").unwrap()
});

/// Matches bare Python single-assignment collection aliases: `ys = xs` or `ys = xs; ...`.
static RE_PY_SIMPLE_ALIAS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^[ \t]*([a-zA-Z_][a-zA-Z0-9_]*)[ \t]*(?::[^=;\n]+)?=[ \t]*([a-zA-Z_][a-zA-Z0-9_]*)[ \t]*(?:;|(?:#[^\n]*)?$)").unwrap()
});

/// Matches `if i < len` / `if i >= len` where `len` is a tracked length alias (`let len = bytes.len()`).
static RE_BRACE_IDX_ALIAS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bif\s*\(?\s*([a-zA-Z_$][a-zA-Z0-9_$]*)\s*(<|>=)\s*([a-zA-Z_$][a-zA-Z0-9_$]*)\b")
        .unwrap()
});

/// Matches `if len > i` / `if len <= i` where `len` is a tracked length alias.
static RE_BRACE_LEN_ALIAS_GT_IDX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bif\s*\(?\s*([a-zA-Z_$][a-zA-Z0-9_$]*)\s*(>|<=)\s*([a-zA-Z_$][a-zA-Z0-9_$]*)\b")
        .unwrap()
});

/// Matches Python ternary truthiness guard: `<expr> if xs else <alt>`.
static RE_PY_TERNARY_TRUTHY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)([^\n]+?)\bif\s+([a-zA-Z_][a-zA-Z0-9_]*)\s+else\b").unwrap());

/// Matches Python ternary length guard: `<expr> if len(xs) > 0 else <alt>`.
static RE_PY_TERNARY_LEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?m)([^\n]+?)\bif\s+len\s*\(\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\)\s*(>=|>)\s*(\d+)\s+else\b",
    )
    .unwrap()
});

/// Matches Python ternary index guard: `<expr> if i < len(xs) else <alt>`.
static RE_PY_TERNARY_IDX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)([^\n]+?)\bif\s+(?:\d+\s*<=\s*)?([a-zA-Z_][a-zA-Z0-9_]*)\s*<\s*len\s*\(\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\)\s+else\b").unwrap()
});

/// Matches JS/TS ternary truthiness guard: `xs.length ? <then> : <else>`.
static RE_JS_TERNARY_TRUTHY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b([a-zA-Z_$][a-zA-Z0-9_$]*)\s*(?:\?\.|\.)\s*length\s*\?([^:\n]+):").unwrap()
});

/// Matches JS/TS ternary length guard: `xs.length > 0 ? <then> : <else>`.
static RE_JS_TERNARY_LEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b([a-zA-Z_$][a-zA-Z0-9_$]*)\s*(?:\?\.|\.)\s*length\s*(>=|>)\s*(\d+)\s*\?([^:\n]+):",
    )
    .unwrap()
});

/// Matches JS/TS ternary index guard: `i < xs.length ? <then> : <else>`.
static RE_JS_TERNARY_IDX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b([a-zA-Z_$][a-zA-Z0-9_$]*)\s*<\s*([a-zA-Z_$][a-zA-Z0-9_$]*)\s*(?:\?\.|\.)\s*length\s*\?([^:\n]+):").unwrap()
});

/// Matches Rust fixed-size array type annotations (`let mut h: [u32; 8] = ...`, `buf: &[u8; 24]`).
static RE_RUST_TYPED_ARRAY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b([a-zA-Z_][a-zA-Z0-9_]*)\s*:\s*(?:&(?:mut\s+)?)?\[\s*[a-zA-Z0-9_:<>]+\s*;\s*(\d+)\s*\]",
    )
    .unwrap()
});

/// Matches Rust integer `const NAME: <int> = N;` declarations for symbolic length guard resolution.
static RE_RUST_CONST_INT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\bconst\s+([A-Z][A-Z0-9_]*)\s*:\s*(?:usize|u8|u16|u32|u64|isize|i32|i64)\s*=\s*(\d+)\s*;",
    )
    .unwrap()
});

/// Matches `if bytes.len() < Self::HEADER_SIZE` / `if bytes.len() >= N as usize`.
static RE_BRACE_LEN_NAMED_CONST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bif\s*\(?\s*([a-zA-Z_$][a-zA-Z0-9_$]*)\s*\.\s*len\s*\(\s*\)\s*(>=|>|<|<=)\s*(?:Self::)?([A-Z][A-Z0-9_]*)(?:\s+as\s+usize)?\b").unwrap()
});

/// Matches Rust `for (i, x) in xs.iter().enumerate() {` (and `iter_mut`/`into_iter`/`chars`/`bytes`).
static RE_RUST_FOR_ENUMERATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bfor\s*\(\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*,[^)]+\)\s+in\s+(?:&(?:mut\s+)?)?([a-zA-Z_][a-zA-Z0-9_]*)\s*\.\s*(?:iter(?:_mut)?|into_iter|chars|bytes)\s*\(\s*\)\s*\.\s*enumerate\s*\(\s*\)\s*\{").unwrap()
});

/// Matches JS/TS array destructuring (including nested `const [[a]] = xs`) from a bare identifier.
static RE_JS_DESTRUCTURE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b(?:const|let|var)\s*\[([^\n;=]+)\]\s*=\s*([a-zA-Z_$][a-zA-Z0-9_$]*)\s*(?:;|//|$)",
    )
    .unwrap()
});

/// Matches positive-offset array indexing: `xs[i + 1]`, `bytes[i + 2]`.
static RE_ARRAY_INDEX_OFFSET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"([a-zA-Z_$][a-zA-Z0-9_$]*)\s*\[\s*([a-zA-Z_$][a-zA-Z0-9_$]*)\s*\+\s*(\d+)\s*\]")
        .unwrap()
});

/// Matches constant-upper-bound slice-range indexing: `xs[..2]`, `xs[0..8]`, `xs[..=2]`.
static RE_SLICE_RANGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"([a-zA-Z_$][a-zA-Z0-9_$]*)\s*\[\s*(\d*)\s*\.\.(=)?\s*(\d+)\s*\]").unwrap()
});

/// Matches Python starred sequence unpacking from a bare identifier: `a, *rest = xs`, `def f(xs): a, *rest = xs; ...`.
static RE_PY_STAR_DESTRUCTURE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)(?:^|[:;])[ \t]*([a-zA-Z_][a-zA-Z0-9_]*(?:\s*,\s*[a-zA-Z_][a-zA-Z0-9_]*)*)\s*,\s*\*[a-zA-Z_][a-zA-Z0-9_]*\s*=\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*(?:;|#[^\n]*|$)").unwrap()
});

/// Matches Python unstarred tuple/sequence unpacking (flat and nested) from a bare identifier:
/// `a, b = xs`, `a, (b, c) = xs`, `def f(xs): a, (b, c) = xs; return c`.
static RE_PY_TUPLE_DESTRUCTURE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)(?:^|[:;])[ \t]*([a-zA-Z_(][a-zA-Z0-9_, \t()\[\]]*,[a-zA-Z0-9_, \t()\[\]]*)[ \t]*=[ \t]*([a-zA-Z_][a-zA-Z0-9_]*)[ \t]*(?:;|#[^\n]*|$)").unwrap()
});

/// Matches Rust bounded-lookahead loops: `for k in (i + 1)..len.min(i + 4) {` or `for k in start..tokens.len().min(expr) {`.
static RE_RUST_FOR_MIN_ALIAS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bfor\s+([a-zA-Z_][a-zA-Z0-9_]*)\s+in\s+[^\{\n]+?\.\.\s*(?:([a-zA-Z_][a-zA-Z0-9_]*)\s*\.\s*len\s*\(\s*\)|([a-zA-Z_][a-zA-Z0-9_]*))\s*\.\s*min\s*\([^\{\n]+\)\s*\{").unwrap()
});

/// Matches Python `while xs:` / `while xs and ...:` truthiness loops.
static RE_PY_WHILE_TRUTHY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^([ \t]*)while\s+([a-zA-Z_][a-zA-Z0-9_]*)\s*(?::|and\b[^:\n]*:)").unwrap()
});

/// Matches Python `xs.pop()` or `xs.pop(K)` (single integer index; excludes dict `d.pop(k, default)`).
static RE_PY_POP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b([a-zA-Z_][a-zA-Z0-9_]*)\s*\.\s*pop\s*\(\s*(-?\d+)?\s*\)").unwrap()
});

/// Matches JS/TS optional-chaining indexing `xs?.[0]` / `xs?.[i]`.
static RE_JS_OPT_CHAIN_IDX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"([a-zA-Z_$][a-zA-Z0-9_$]*)\s*\?\.\s*\[\s*(-?\d+|[a-zA-Z_$][a-zA-Z0-9_$]*)\s*\]")
        .unwrap()
});

/// Matches `let min_len = a.len().min(b.len())` (bounded length alias for both `a` and `b`).
static RE_LEN_ALIAS_MIN_PAIR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\blet\s+(?:mut\s+)?([a-zA-Z_][a-zA-Z0-9_]*)\s*(?::[^=;\n]+)?=\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\.\s*len\s*\(\s*\)\s*\.\s*min\s*\(\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\.\s*len\s*\(\s*\)\s*\)").unwrap()
});

/// Matches `let end = <expr>.min(target.len())` or `let end = <expr>.min(len_alias)`.
static RE_LEN_ALIAS_MIN_EXPR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\blet\s+(?:mut\s+)?([a-zA-Z_][a-zA-Z0-9_]*)\s*(?::[^=;\n]+)?=[^;\n]*\.\s*min\s*\(\s*([a-zA-Z_][a-zA-Z0-9_]*)(?:\s*\.\s*len\s*\(\s*\))?\s*\)").unwrap()
});

/// Matches `for i in 0..a.len().min(b.len()) {`.
static RE_RUST_FOR_MIN_LEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bfor\s+([a-zA-Z_][a-zA-Z0-9_]*)\s+in\s+[a-zA-Z0-9_+ \t]*\.\.\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\.\s*len\s*\(\s*\)\s*\.\s*min\s*\(\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\.\s*len\s*\(\s*\)\s*\)\s*\{").unwrap()
});

/// Matches Rust sub-range loops `for j in start..=upper {` / `for j in start..upper {`.
static RE_RUST_FOR_SUBRANGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bfor\s+([a-zA-Z_][a-zA-Z0-9_]*)\s+in\s+\(?[a-zA-Z0-9_.()]+\s*\.\.=?\s*([a-zA-Z_][a-zA-Z0-9_]*)\)?(?:\s*\.\s*rev\s*\(\s*\))?\s*\{").unwrap()
});

/// Matches Rust `if let Some(pos) = target.iter().position(...)` / `rposition(...)`.
static RE_RUST_ITER_POSITION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bif\s+let\s+Some\s*\(\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\)\s*=\s*(?:[a-zA-Z_][a-zA-Z0-9_]*\.)*([a-zA-Z_][a-zA-Z0-9_]*)\s*\.\s*iter(?:_mut)?\s*\(\s*\)\s*\.\s*r?position\s*\(").unwrap()
});

/// Matches bitmask-bounded index assignments: `let idx = (... & 0xFF) as usize;`.
static RE_BITMASK_ASSIGN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:let\s+(?:mut\s+)?|const\s+|var\s+)?([a-zA-Z_$][a-zA-Z0-9_$]*)\s*(?::[^=;\n]+)?=\s*([^;\n]+)[;\n]").unwrap()
});

/// Matches `let [mut] a_chunks = expr.chunks_exact(N);`.
static RE_RUST_CHUNKS_EXACT_BIND: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\blet\s+(?:mut\s+)?([a-zA-Z_][a-zA-Z0-9_]*)\s*(?::[^=;\n]+)?=[^;\n]*\.\s*chunks_exact\s*\(\s*(\d+)\s*\)").unwrap()
});

/// Matches `for c in expr.chunks_exact(N) {`.
static RE_RUST_FOR_CHUNKS_DIRECT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\bfor\s+([a-zA-Z_][a-zA-Z0-9_]*)\s+in\s+[^\{\n]*\.\s*chunks_exact\s*\(\s*(\d+)\s*\)\s*\{",
    )
    .unwrap()
});

/// Matches `for (ac, bc) in a_chunks.zip(b_chunks) {`.
static RE_RUST_FOR_ZIP_CHUNKS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bfor\s*\(\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*,\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\)\s+in\s+([a-zA-Z_][a-zA-Z0-9_]*)\s*\.\s*zip\s*\(\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\)\s*\{").unwrap()
});

/// Matches `while let (Some(ca), Some(cb)) = (a_chunks.next(), b_chunks.next()) {`.
static RE_RUST_WHILE_LET_ZIP_CHUNKS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bwhile\s+let\s*\(\s*Some\s*\(\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\)\s*,\s*Some\s*\(\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\)\s*\)\s*=\s*\(\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\.\s*next\s*\(\s*\)\s*,\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\.\s*next\s*\(\s*\)\s*\)\s*\{").unwrap()
});

/// Matches `while let Some(c) = a_chunks.next() {`.
static RE_RUST_WHILE_LET_CHUNK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bwhile\s+let\s+Some\s*\(\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\)\s*=\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\.\s*next\s*\(\s*\)\s*\{").unwrap()
});

/// Matches `if alias < Self::CONST` where `alias` is a length alias of a collection.
static RE_BRACE_ALIAS_NAMED_CONST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bif\s*\(?\s*([a-zA-Z_$][a-zA-Z0-9_$]*)\s*(>=|>|<|<=)\s*(?:Self::)?([A-Z][A-Z0-9_]*)(?:\s+as\s+usize)?\b").unwrap()
});

/// Matches numeric literal arms inside `match xs.len() { 8 => ... }` (single-line and multi-line).
static RE_MATCH_NUM_ARM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[{,\n])[ \t]*(\d+)\s*=>").unwrap());

/// Matches `while ... var + K < (obj.)?target.len()` or `while ... var + K < len_alias`.
static RE_OFFSET_GUARD_WHILE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bwhile\b[^\{\n]*\b([a-zA-Z_][a-zA-Z0-9_]*)\s*\+\s*(\d+)\s*<\s*(?:(?:[a-zA-Z_][a-zA-Z0-9_]*\.)*([a-zA-Z_][a-zA-Z0-9_]*)\s*\.\s*(?:len\s*\(\s*\)|length)|([a-zA-Z_][a-zA-Z0-9_]*)\b)").unwrap()
});

/// Matches `if ... var + K < (obj.)?target.len()` / `if ... var + K >= (obj.)?target.len()`.
static RE_OFFSET_GUARD_IF: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bif\b[^\{\n]*\b([a-zA-Z_][a-zA-Z0-9_]*)\s*\+\s*(\d+)\s*(<|>=)\s*(?:(?:[a-zA-Z_][a-zA-Z0-9_]*\.)*([a-zA-Z_][a-zA-Z0-9_]*)\s*\.\s*(?:len\s*\(\s*\)|length)|([a-zA-Z_][a-zA-Z0-9_]*)\b)").unwrap()
});

/// Matches JS/TS `if (...)` header for chained nested length checks (`xs.length && xs[0].length`, `!xs.length || !xs[0].length`).
static RE_JS_IF_COND: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bif\s*\(([^\)\n]+)\)").unwrap());

/// Matches a single JS/TS length term inside an `if (...)` condition:
/// `(!)? target([idx])?.length (>=|> K)?`.
static RE_JS_LEN_TERM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(!)?\s*([a-zA-Z_$][a-zA-Z0-9_$]*(?:\[\d+\])?)\s*(?:\?\.|\.)\s*length(?:\s*(>=|>)\s*(\d+))?$").unwrap()
});

/// Matches Rust `xs.split_at(K)` / `xs.split_at_mut(K)` with constant `K > 0`.
static RE_RUST_SPLIT_AT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b([a-zA-Z_][a-zA-Z0-9_]*)\s*\.\s*split_at(?:_mut)?\s*\(\s*(\d+)\s*\)").unwrap()
});

/// Matches Rust constant-bounded `for i in A..K {` loops (proved against known-size arrays with `min_len >= K`).
static RE_RUST_FOR_CONST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bfor\s+([a-zA-Z_][a-zA-Z0-9_]*)\s+in\s+\d+\s*\.\.\s*(\d+)\s*\{").unwrap()
});

/// Matches JS/TS `if (!xs.length)` or `if (xs.length)`.
static RE_JS_IF_TRUTHY_LEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bif\s*\(\s*(!)?\s*([a-zA-Z_$][a-zA-Z0-9_$]*)\s*(?:\?\.|\.)\s*length\s*\)")
        .unwrap()
});

/// Matches Rust/JS/TS `if i < xs.len()` / `if (i < xs.length)` / `if i >= xs.len()`.
static RE_BRACE_IDX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bif\s*\(?\s*([a-zA-Z_$][a-zA-Z0-9_$]*)\s*(<|>=)\s*(?:[a-zA-Z_$][a-zA-Z0-9_$]*\.)*([a-zA-Z_$][a-zA-Z0-9_$]*)\s*(?:\?\.|\.)\s*(?:len\s*\(\s*\)|length|byteLength|size)").unwrap()
});

/// Matches Rust/JS/TS `if xs.len() > i` / `if (xs.length > i)`.
static RE_BRACE_LEN_GT_IDX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bif\s*\(?\s*([a-zA-Z_$][a-zA-Z0-9_$]*)\s*(?:\?\.|\.)\s*(?:len\s*\(\s*\)|length|byteLength|size)\s*(>|<=)\s*([a-zA-Z_$][a-zA-Z0-9_$]*)").unwrap()
});

/// Matches scalar lower-bound guards like `if n <= 2 { return ...; }` or `if n < 3: return ...` or `if n > 2 { ... }`.
static RE_SCALAR_GUARD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bif\s*\(?\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*(<=|<|>=|>)\s*(\d+)\s*\)?").unwrap()
});

/// Matches `assert!` / `assert` bounds checks.
static RE_ASSERT_LEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bassert!?\s*\(?\s*(?:!\s*([a-zA-Z_$][a-zA-Z0-9_$]*)\s*\.\s*is_empty\s*\(\s*\)|([a-zA-Z_$][a-zA-Z0-9_$]*)\s*\.\s*(?:len\s*\(\s*\)|length)\s*(>=|>)\s*(\d+)|len\s*\(\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\)\s*(>=|>)\s*(\d+))").unwrap()
});

static RE_ASSERT_IDX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bassert!?\s*\(?\s*([a-zA-Z_$][a-zA-Z0-9_$]*)\s*<\s*(?:([a-zA-Z_$][a-zA-Z0-9_$]*)\s*\.\s*(?:len\s*\(\s*\)|length)|len\s*\(\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\))").unwrap()
});

/// Matches match arm guards: `if i < xs.len() =>`, `if !xs.is_empty() =>`, `if xs.len() > K =>`.
static RE_MATCH_GUARD_IDX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bif\s+([a-zA-Z_][a-zA-Z0-9_]*)\s*<\s*(?:([a-zA-Z_][a-zA-Z0-9_]*)\s*\.\s*len\s*\(\s*\)|len\s*\(\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\))\s*(?:=>|:)").unwrap()
});

static RE_MATCH_GUARD_NONEMPTY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bif\s+(?:!\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\.\s*is_empty\s*\(\s*\)|([a-zA-Z_][a-zA-Z0-9_]*)\s*\.\s*len\s*\(\s*\)\s*(>=|>)\s*(\d+)|len\s*\(\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\)\s*(>=|>)\s*(\d+))\s*(?:=>|:)").unwrap()
});

/// Matches `match xs.len() { 0 => ..., _ => ... }` or `match xs { [] => ..., _ => ... }`.
static RE_MATCH_NONEMPTY_ARM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bmatch\s+([a-zA-Z_][a-zA-Z0-9_]*)(?:\s*\.\s*len\s*\(\s*\))?\s*\{").unwrap()
});

/// Matches known-size constructions:
/// Rust `let [mut] v = vec![expr; size];` or `[expr; size]`
static RE_RUST_REPEAT_INIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\blet\s+(?:mut\s+)?([a-zA-Z_][a-zA-Z0-9_]*)\s*(?::[^=;]+)?=\s*(?:vec!)?\[\s*[^;\[\]]+;\s*([^\]\n]+)\]").unwrap()
});

/// Python `v = [expr] * size`
static RE_PY_REPEAT_INIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^[ \t]*([a-zA-Z_][a-zA-Z0-9_]*)[ \t]*(?::[^=\n]+)?=[ \t]*\[[ \t]*[^\[\]\n]+\][ \t]*\*[ \t]*\(?[ \t]*([a-zA-Z0-9_+ \t]+?)[ \t]*\)?[ \t]*(?:#[^\n]*)?$").unwrap()
});

/// JS/TS `const/let/var v = new Array(N)` / `new Float32Array(N)` etc.
static RE_JS_NEW_ARRAY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:const|let|var)\s+([a-zA-Z_$][a-zA-Z0-9_$]*)\s*(?::[^=]+)?=\s*new\s+(?:Array|Float32Array|Float64Array|Int8Array|Uint8Array|Int16Array|Uint16Array|Int32Array|Uint32Array)\s*\(\s*(\d+)\s*\)").unwrap()
});

/// Array / Vec / List literal initialization: `let v = [1, 2, 3]`, `v = [1, 2, 3]`, `let v = vec![1, 2, 3]`.
static RE_LITERAL_INIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:let\s+(?:mut\s+)?|const\s+|var\s+)?([a-zA-Z_$][a-zA-Z0-9_$]*)\s*(?::[^=;\n]+)?=\s*(?:&(?:mut\s+)?|vec!)?\[([^\[\];\n]+)\]").unwrap()
});

/// Python `try:` header
static RE_PY_TRY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^([ \t]*)try\s*:").unwrap());

/// JS/TS `try {` header
static RE_JS_TRY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\btry\s*\{").unwrap());

/// Matches array indexing: `arr[i]`, `arr[0]`, `arr[-1]`.
static RE_ARRAY_INDEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"([a-zA-Z_$][a-zA-Z0-9_$]*)\s*\[\s*(-?\d+|[a-zA-Z_$][a-zA-Z0-9_$]*)\s*\]").unwrap()
});

/// Known Python / TypeScript generic type constructors that use `[...]` syntax for types,
/// not runtime array indexing.
const TYPE_GENERIC_CONSTRUCTORS: &[&str] = &[
    "list",
    "dict",
    "tuple",
    "set",
    "frozenset",
    "type",
    "List",
    "Dict",
    "Tuple",
    "Set",
    "FrozenSet",
    "Optional",
    "Union",
    "Callable",
    "Sequence",
    "MutableSequence",
    "Mapping",
    "MutableMapping",
    "Iterable",
    "Iterator",
    "Generator",
    "AsyncGenerator",
    "AsyncIterable",
    "AsyncIterator",
    "Awaitable",
    "Coroutine",
    "Type",
    "ClassVar",
    "Final",
    "Annotated",
    "Literal",
    "Generic",
    "Protocol",
    "Deque",
    "DefaultDict",
    "OrderedDict",
    "Counter",
    "ChainMap",
    "Pattern",
    "Match",
    "IO",
    "TextIO",
    "BinaryIO",
    "NDArray",
    "Array",
    "ReadonlyArray",
    "Record",
    // Rust / JS keywords that can precede `[T]` in type or control-flow syntax (`&mut [f32]`, `return [1, 2]`)
    "mut",
    "ref",
    "in",
    "return",
    "else",
    "match",
    "if",
    "while",
    "for",
    "let",
    "const",
    "static",
    "pub",
    "type",
    "where",
    "as",
    "yield",
    "await",
];

/// Tracker for canonical loop induction variables and scoped bounds guards.
#[derive(Debug, Default, Clone)]
pub struct LoopBoundTracker {
    invariants: Vec<LoopInvariant>,
    min_len_guards: Vec<MinLenGuard>,
    scalar_bounds: Vec<ScalarLowerBound>,
    index_guards: Vec<IndexGuard>,
    offset_guards: Vec<OffsetGuard>,
    try_guards: Vec<TryGuardSpan>,
    try_unpack_guards: Vec<TryGuardSpan>,
    len_aliases: Vec<LenAlias>,
    aliases: std::collections::HashMap<String, Vec<String>>,
    /// Constant-bounded loops (`for i in 0..K { ... }`): `(var, upper_exclusive, body_start, body_end)`.
    const_for_bounds: Vec<(String, usize, usize, usize)>,
    /// Bitmask-bounded indices (`let idx = (... & 0xFF) as usize;`): `(var, max_inclusive, start, end)`.
    bitmask_upper_bounds: Vec<(String, usize, usize, usize)>,
    /// Named `const NAME: usize = N;` declarations for symbolic length guard resolution.
    const_usizes: std::collections::HashMap<String, usize>,
    multiline_ignored_spans: Vec<(usize, usize)>,
}

impl LoopBoundTracker {
    /// Constructs tracker and extracts all loop invariants and bounds guards from `source`.
    pub fn analyze(source: &str) -> Self {
        let mut tracker = Self::default();
        let len = source.len();

        // Phase 0: Extract single-assignment collection aliases, const usize values & length aliases
        tracker.extract_simple_aliases(source);
        tracker.extract_const_usizes(source);
        tracker.extract_len_aliases(source);

        // Phase 1: Extract scalar lower bounds (`if n <= 2 { return ...; }`, `if n > 2 { ... }`)
        tracker.extract_scalar_bounds(source);

        // Phase 2: Extract loop invariants (JS/TS, Rust, Python, and alias-based loops)
        tracker.extract_loop_invariants(source, len);

        // Phase 3: Extract two-pointer loop invariants (`while left < right` with `right = arr.len() - 1`)
        tracker.extract_two_pointer_invariants(source, len);

        // Phase 4: Extract conditional, early-return, assert, and match guards
        tracker.extract_conditional_guards(source);
        tracker.extract_subrange_from_index_guards(source);
        tracker.extract_assert_and_match_guards(source);

        // Phase 5: Extract known-size constructions (`vec![v; N]`, `[v] * N`, array literals)
        tracker.extract_known_size_constructions(source);
        tracker.extract_bitmask_bounds(source);

        // Phase 6: Extract `try`/`except IndexError` and `try`/`catch` spans
        tracker.extract_try_guards(source);

        // Precompute multiline comment / docstring spans in a single O(N) pass
        tracker.multiline_ignored_spans = Self::compute_multiline_ignored_spans(source);

        // Keep invariants sorted by body_start for deterministic lookup
        tracker
            .invariants
            .sort_by_key(|inv| (inv.body_start, inv.body_end));

        tracker
    }

    fn resolve_alias(&self, name: &str, offset: usize) -> Option<String> {
        self.len_aliases
            .iter()
            .rev()
            .find(|a| a.alias == name && offset >= a.start && offset <= a.end)
            .map(|a| a.target.clone())
    }

    /// Resolves a length alias `name` at `offset` only if the underlying target (or any alias)
    /// has NOT undergone a shrinking mutation between the alias binding and `offset`.
    fn resolve_alias_checked(&self, source: &str, name: &str, offset: usize) -> Option<String> {
        let a = self
            .len_aliases
            .iter()
            .rev()
            .find(|a| a.alias == name && offset >= a.start && offset <= a.end)?;
        if self.has_shrinking_mutation_with_aliases(source, &a.target, a.start, offset) {
            return None;
        }
        Some(a.target.clone())
    }

    /// Resolves ALL non-stale targets bound to length alias `name` at `offset` (e.g. `min_len = a.len().min(b.len())`).
    fn resolve_all_aliases_checked(&self, source: &str, name: &str, offset: usize) -> Vec<String> {
        let mut out = Vec::new();
        for a in self.len_aliases.iter().rev() {
            if a.alias == name
                && offset >= a.start
                && offset <= a.end
                && !self.has_shrinking_mutation_with_aliases(source, &a.target, a.start, offset)
                && !out.iter().any(|t| t == &a.target)
            {
                out.push(a.target.clone());
            }
        }
        out
    }

    fn condition_has_unsound_or(cond: &str) -> bool {
        cond.contains("||") || cond.contains(" or ")
    }

    fn condition_has_unsound_and(cond: &str) -> bool {
        cond.contains("&&") || cond.contains(" and ")
    }

    fn scalar_lower_bound_at(&self, var: &str, offset: usize) -> usize {
        self.scalar_bounds
            .iter()
            .filter(|b| b.var == var && offset >= b.start && offset <= b.end)
            .map(|b| b.min_val)
            .max()
            .unwrap_or(0)
    }

    fn extract_const_usizes(&mut self, source: &str) {
        if !source.contains("const ") {
            return;
        }
        for cap in RE_RUST_CONST_INT.captures_iter(source) {
            if let (Some(name_m), Some(num_m)) = (cap.get(1), cap.get(2)) {
                if let Ok(val) = num_m.as_str().parse::<usize>() {
                    self.const_usizes.insert(name_m.as_str().to_string(), val);
                }
            }
        }
    }

    fn extract_len_aliases(&mut self, source: &str) {
        for cap in RE_LEN_ALIAS_PROP.captures_iter(source) {
            if let (Some(m), Some(alias), Some(target)) = (cap.get(0), cap.get(1), cap.get(2)) {
                let scope_end = Self::find_enclosing_scope_end(source, m.end());
                self.len_aliases.push(LenAlias {
                    alias: alias.as_str().to_string(),
                    target: target.as_str().to_string(),
                    start: m.end(),
                    end: scope_end,
                });
            }
        }
        for cap in RE_LEN_ALIAS_PY.captures_iter(source) {
            if let (Some(m), Some(alias), Some(target)) = (cap.get(0), cap.get(1), cap.get(2)) {
                let scope_end = Self::find_enclosing_scope_end(source, m.end());
                self.len_aliases.push(LenAlias {
                    alias: alias.as_str().to_string(),
                    target: target.as_str().to_string(),
                    start: m.end(),
                    end: scope_end,
                });
            }
        }
        if source.contains(".min(") {
            for cap in RE_LEN_ALIAS_MIN_PAIR.captures_iter(source) {
                if let (Some(m), Some(alias), Some(t1), Some(t2)) =
                    (cap.get(0), cap.get(1), cap.get(2), cap.get(3))
                {
                    let scope_end = Self::find_enclosing_scope_end(source, m.end());
                    for t in [t1.as_str(), t2.as_str()] {
                        self.len_aliases.push(LenAlias {
                            alias: alias.as_str().to_string(),
                            target: t.to_string(),
                            start: m.end(),
                            end: scope_end,
                        });
                    }
                }
            }
            for cap in RE_LEN_ALIAS_MIN_EXPR.captures_iter(source) {
                if let (Some(m), Some(alias), Some(bound_m)) = (cap.get(0), cap.get(1), cap.get(2))
                {
                    let scope_end = Self::find_enclosing_scope_end(source, m.end());
                    let bound = bound_m.as_str();
                    let full = m.as_str();
                    if full.contains(".len()") {
                        self.len_aliases.push(LenAlias {
                            alias: alias.as_str().to_string(),
                            target: bound.to_string(),
                            start: m.end(),
                            end: scope_end,
                        });
                    } else {
                        let resolved: Vec<String> = self
                            .len_aliases
                            .iter()
                            .filter(|a| {
                                a.alias == bound && m.start() >= a.start && m.start() <= a.end
                            })
                            .map(|a| a.target.clone())
                            .collect();
                        for tgt in resolved {
                            self.len_aliases.push(LenAlias {
                                alias: alias.as_str().to_string(),
                                target: tgt,
                                start: m.end(),
                                end: scope_end,
                            });
                        }
                    }
                }
            }
        }
    }

    fn extract_scalar_bounds(&mut self, source: &str) {
        for cap in RE_SCALAR_GUARD.captures_iter(source) {
            if let (Some(m), Some(var_m), Some(op_m), Some(num_m)) =
                (cap.get(0), cap.get(1), cap.get(2), cap.get(3))
            {
                let var = var_m.as_str();
                if matches!(var, "len" | "if" | "while" | "for" | "return") {
                    continue;
                }
                let val: usize = match num_m.as_str().parse() {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                let (body_start, body_end) =
                    Self::find_control_body_span(source, m.start(), m.end());
                let body = source.get(body_start..body_end).unwrap_or("");
                match op_m.as_str() {
                    ">" => {
                        self.scalar_bounds.push(ScalarLowerBound {
                            var: var.to_string(),
                            min_val: val.saturating_add(1),
                            start: body_start,
                            end: body_end,
                        });
                    }
                    ">=" => {
                        self.scalar_bounds.push(ScalarLowerBound {
                            var: var.to_string(),
                            min_val: val,
                            start: body_start,
                            end: body_end,
                        });
                    }
                    "<=" if Self::body_always_exits(body) => {
                        let scope_end = Self::find_enclosing_scope_end(source, body_end);
                        self.scalar_bounds.push(ScalarLowerBound {
                            var: var.to_string(),
                            min_val: val.saturating_add(1),
                            start: body_end,
                            end: scope_end,
                        });
                    }
                    "<" if Self::body_always_exits(body) => {
                        let scope_end = Self::find_enclosing_scope_end(source, body_end);
                        self.scalar_bounds.push(ScalarLowerBound {
                            var: var.to_string(),
                            min_val: val,
                            start: body_end,
                            end: scope_end,
                        });
                    }
                    _ => {}
                }
            }
        }
    }

    fn extract_loop_invariants(&mut self, source: &str, len: usize) {
        // 1. JS/TS for-loops (direct .length/.len() or length alias)
        for cap in RE_FOR_CANONICAL.captures_iter(source) {
            if let (Some(m_full), Some(id1_m), Some(id2_m), Some(target_m)) =
                (cap.get(0), cap.get(1), cap.get(2), cap.get(3))
            {
                if id1_m.as_str() == id2_m.as_str() {
                    let full = m_full.as_str();
                    let raw_target = target_m.as_str();
                    let target = if full.contains(".length")
                        || full.contains(".byteLength")
                        || full.contains(".size")
                        || full.contains(".len(")
                    {
                        Some(raw_target.to_string())
                    } else {
                        self.resolve_alias(raw_target, m_full.start())
                    };
                    if let Some(target) = target {
                        let (body_start, body_end) =
                            Self::find_body_span(source, m_full.end(), len);
                        self.invariants.push(LoopInvariant {
                            target,
                            induction_var: id1_m.as_str().to_string(),
                            body_start,
                            body_end,
                        });
                    }
                }
            }
        }

        // 2. While-loops with `.length` / `.len()`
        for cap in RE_WHILE_PROP.captures_iter(source) {
            if let (Some(m_full), Some(id_m), Some(target_m)) = (cap.get(0), cap.get(1), cap.get(2))
            {
                let (body_start, body_end) =
                    Self::find_control_body_span(source, m_full.start(), m_full.end());
                let cond_slice = source.get(m_full.start()..body_start).unwrap_or("");
                if Self::condition_has_unsound_or(cond_slice) {
                    continue;
                }
                self.invariants.push(LoopInvariant {
                    target: target_m.as_str().to_string(),
                    induction_var: id_m.as_str().to_string(),
                    body_start: m_full.end(),
                    body_end,
                });
            }
        }

        // 3. Python while-loops with `len(arr)`
        for cap in RE_WHILE_PY_LEN.captures_iter(source) {
            if let (Some(m_full), Some(id_m), Some(target_m)) = (cap.get(0), cap.get(1), cap.get(2))
            {
                let (body_start, body_end) =
                    Self::find_control_body_span(source, m_full.start(), m_full.end());
                let cond_slice = source.get(m_full.start()..body_start).unwrap_or("");
                if Self::condition_has_unsound_or(cond_slice) {
                    continue;
                }
                self.invariants.push(LoopInvariant {
                    target: target_m.as_str().to_string(),
                    induction_var: id_m.as_str().to_string(),
                    body_start: m_full.end(),
                    body_end,
                });
            }
        }

        // 4. While-loops with length alias (`while i < n`)
        for cap in RE_WHILE_ALIAS.captures_iter(source) {
            if let (Some(m_full), Some(id_m), Some(alias_m)) = (cap.get(0), cap.get(1), cap.get(2))
            {
                if let Some(target) = self.resolve_alias(alias_m.as_str(), m_full.start()) {
                    let (_, body_end) =
                        Self::find_control_body_span(source, m_full.start(), m_full.end());
                    self.invariants.push(LoopInvariant {
                        target,
                        induction_var: id_m.as_str().to_string(),
                        body_start: m_full.end(),
                        body_end,
                    });
                }
            }
        }

        // 5. Rust for-in loops with `.len()`
        for cap in RE_RUST_FOR_RANGE.captures_iter(source) {
            if let (Some(m_full), Some(id_m), Some(target_m)) = (cap.get(0), cap.get(1), cap.get(2))
            {
                let (body_start, body_end) = Self::find_body_span(source, m_full.end(), len);
                self.invariants.push(LoopInvariant {
                    target: target_m.as_str().to_string(),
                    induction_var: id_m.as_str().to_string(),
                    body_start,
                    body_end,
                });
            }
        }

        // 6. Rust for-in loops with length alias (`for i in 0..n {`, `for check_idx in idx..end_look {`)
        for cap in RE_RUST_FOR_ALIAS.captures_iter(source) {
            if let (Some(m_full), Some(id_m), Some(alias_m)) = (cap.get(0), cap.get(1), cap.get(2))
            {
                let targets =
                    self.resolve_all_aliases_checked(source, alias_m.as_str(), m_full.start());
                if !targets.is_empty() {
                    let brace_pos = m_full.end().saturating_sub(1);
                    let (body_start, body_end) = Self::find_body_span(source, brace_pos, len);
                    for target in targets {
                        self.invariants.push(LoopInvariant {
                            target,
                            induction_var: id_m.as_str().to_string(),
                            body_start,
                            body_end,
                        });
                    }
                }
            }
        }

        // 6b. Rust constant-bounded `for i in A..K {` (checked against known-size arrays with min_len >= K)
        for cap in RE_RUST_FOR_CONST.captures_iter(source) {
            if let (Some(m_full), Some(id_m), Some(upper_m)) = (cap.get(0), cap.get(1), cap.get(2))
            {
                if let Ok(upper_k) = upper_m.as_str().parse::<usize>() {
                    let brace_pos = m_full.end().saturating_sub(1);
                    let (body_start, body_end) = Self::find_body_span(source, brace_pos, len);
                    self.const_for_bounds.push((
                        id_m.as_str().to_string(),
                        upper_k,
                        body_start,
                        body_end,
                    ));
                }
            }
        }

        // 6c. Rust `for (i, x) in xs.iter().enumerate() {`
        if source.contains("enumerate") {
            for cap in RE_RUST_FOR_ENUMERATE.captures_iter(source) {
                if let (Some(m_full), Some(var_m), Some(target_m)) =
                    (cap.get(0), cap.get(1), cap.get(2))
                {
                    let brace_pos = m_full.end().saturating_sub(1);
                    let (body_start, body_end) = Self::find_body_span(source, brace_pos, len);
                    self.invariants.push(LoopInvariant {
                        induction_var: var_m.as_str().to_string(),
                        target: target_m.as_str().to_string(),
                        body_start,
                        body_end,
                    });
                }
            }
        }

        // 6d. Rust `for i in 0..a.len().min(b.len()) {`
        if source.contains(".min(") {
            for cap in RE_RUST_FOR_MIN_LEN.captures_iter(source) {
                if let (Some(m_full), Some(id_m), Some(t1), Some(t2)) =
                    (cap.get(0), cap.get(1), cap.get(2), cap.get(3))
                {
                    let brace_pos = m_full.end().saturating_sub(1);
                    let (body_start, body_end) = Self::find_body_span(source, brace_pos, len);
                    for t in [t1.as_str(), t2.as_str()] {
                        self.invariants.push(LoopInvariant {
                            target: t.to_string(),
                            induction_var: id_m.as_str().to_string(),
                            body_start,
                            body_end,
                        });
                    }
                }
            }
        }

        // 6d2. Rust bounded-lookahead loops (`for k in (i + 1)..len.min(i + 4) {` / `..tokens.len().min(...)`)
        if source.contains(".min(") {
            for cap in RE_RUST_FOR_MIN_ALIAS.captures_iter(source) {
                if let (Some(m_full), Some(id_m)) = (cap.get(0), cap.get(1)) {
                    let targets = if let Some(tgt_m) = cap.get(2) {
                        vec![tgt_m.as_str().to_string()]
                    } else if let Some(alias_m) = cap.get(3) {
                        self.resolve_all_aliases_checked(source, alias_m.as_str(), m_full.start())
                    } else {
                        Vec::new()
                    };
                    if !targets.is_empty() {
                        let brace_pos = m_full.end().saturating_sub(1);
                        let (body_start, body_end) = Self::find_body_span(source, brace_pos, len);
                        for target in targets {
                            self.invariants.push(LoopInvariant {
                                target,
                                induction_var: id_m.as_str().to_string(),
                                body_start,
                                body_end,
                            });
                        }
                    }
                }
            }
        }

        // 6e. Rust sub-range loops bounded by an active loop invariant (`for j in start..=idx {`)
        if source.contains("..") && !self.invariants.is_empty() {
            let mut extra = Vec::new();
            for cap in RE_RUST_FOR_SUBRANGE.captures_iter(source) {
                if let (Some(m_full), Some(id_m), Some(upper_m)) =
                    (cap.get(0), cap.get(1), cap.get(2))
                {
                    let upper = upper_m.as_str();
                    let pos = m_full.start();
                    let brace_pos = m_full.end().saturating_sub(1);
                    let (body_start, body_end) = Self::find_body_span(source, brace_pos, len);
                    for inv in &self.invariants {
                        if inv.induction_var == upper
                            && pos >= inv.body_start
                            && pos <= inv.body_end
                        {
                            extra.push(LoopInvariant {
                                target: inv.target.clone(),
                                induction_var: id_m.as_str().to_string(),
                                body_start,
                                body_end,
                            });
                        }
                    }
                }
            }
            self.invariants.extend(extra);
        }

        // 7. Python `for i in range([start,] len(arr)[, step]):`
        for cap in RE_PY_FOR_RANGE_LEN.captures_iter(source) {
            if let (Some(m_full), Some(id_m), Some(target_m)) = (cap.get(0), cap.get(1), cap.get(2))
            {
                let (body_start, body_end) =
                    Self::find_py_body_span(source, m_full.start(), m_full.end());
                self.invariants.push(LoopInvariant {
                    target: target_m.as_str().to_string(),
                    induction_var: id_m.as_str().to_string(),
                    body_start,
                    body_end,
                });
            }
        }

        // 8. Python `for i in range([start,] n[, step]):` where `n` is a length alias
        for cap in RE_PY_FOR_RANGE_ALIAS.captures_iter(source) {
            if let (Some(m_full), Some(id_m), Some(alias_m)) = (cap.get(0), cap.get(1), cap.get(2))
            {
                if let Some(target) = self.resolve_alias(alias_m.as_str(), m_full.start()) {
                    let (body_start, body_end) =
                        Self::find_py_body_span(source, m_full.start(), m_full.end());
                    self.invariants.push(LoopInvariant {
                        target,
                        induction_var: id_m.as_str().to_string(),
                        body_start,
                        body_end,
                    });
                }
            }
        }
    }

    /// Recognizes classic two-pointer loops (`right = arr.len() - 1; while left < right { ... }`)
    /// where `left < right <= arr.len() - 1 < arr.len()`.
    fn extract_two_pointer_invariants(&mut self, source: &str, _len: usize) {
        let mut right_vars: HashMap<String, Vec<(String, usize, usize)>> = HashMap::new();

        for cap in RE_RIGHT_BOUND_PROP.captures_iter(source) {
            if let (Some(m), Some(rv), Some(target)) = (cap.get(0), cap.get(1), cap.get(2)) {
                let scope_end = Self::find_enclosing_scope_end(source, m.end());
                right_vars
                    .entry(rv.as_str().to_string())
                    .or_default()
                    .push((target.as_str().to_string(), m.end(), scope_end));
            }
        }
        for cap in RE_RIGHT_BOUND_PY.captures_iter(source) {
            if let (Some(m), Some(rv), Some(target)) = (cap.get(0), cap.get(1), cap.get(2)) {
                let scope_end = Self::find_enclosing_scope_end(source, m.end());
                right_vars
                    .entry(rv.as_str().to_string())
                    .or_default()
                    .push((target.as_str().to_string(), m.end(), scope_end));
            }
        }
        for cap in RE_RIGHT_BOUND_ALIAS.captures_iter(source) {
            if let (Some(m), Some(rv), Some(alias)) = (cap.get(0), cap.get(1), cap.get(2)) {
                if let Some(target) = self.resolve_alias(alias.as_str(), m.start()) {
                    let scope_end = Self::find_enclosing_scope_end(source, m.end());
                    right_vars
                        .entry(rv.as_str().to_string())
                        .or_default()
                        .push((target, m.end(), scope_end));
                }
            }
        }

        if right_vars.is_empty() {
            return;
        }

        for cap in RE_WHILE_ALIAS.captures_iter(source) {
            if let (Some(m_full), Some(left_m), Some(right_m)) =
                (cap.get(0), cap.get(1), cap.get(2))
            {
                let right_name = right_m.as_str();
                if let Some(entries) = right_vars.get(right_name) {
                    if let Some((target, _, _)) = entries
                        .iter()
                        .rev()
                        .find(|(_, s, e)| m_full.start() >= *s && m_full.start() <= *e)
                    {
                        let (_, body_end) =
                            Self::find_control_body_span(source, m_full.start(), m_full.end());
                        self.invariants.push(LoopInvariant {
                            target: target.clone(),
                            induction_var: left_m.as_str().to_string(),
                            body_start: m_full.end(),
                            body_end,
                        });
                        self.invariants.push(LoopInvariant {
                            target: target.clone(),
                            induction_var: right_name.to_string(),
                            body_start: m_full.end(),
                            body_end,
                        });
                    }
                }
            }
        }
    }

    fn extract_conditional_guards(&mut self, source: &str) {
        // 1. Python `if xs:` / `if xs and ...:`
        for cap in RE_PY_IF_TRUTHY.captures_iter(source) {
            if let (Some(m), Some(target_m)) = (cap.get(0), cap.get(2)) {
                let target = target_m.as_str();
                if matches!(target, "not" | "len" | "True" | "False" | "None") {
                    continue;
                }
                let (body_start, body_end) = Self::find_py_body_span(source, m.start(), m.end());
                // Include rest of condition line (for `if xs and xs[0] == ...:`) and body
                let start = target_m.end();
                self.min_len_guards.push(MinLenGuard {
                    target: target.to_string(),
                    min_len: 1,
                    start,
                    end: body_end.max(body_start),
                });
            }
        }

        // 2. Python `if not xs: return/raise/continue/break`
        for cap in RE_PY_IF_NOT.captures_iter(source) {
            if let (Some(m), Some(target_m)) = (cap.get(0), cap.get(2)) {
                let (body_start, body_end) = Self::find_py_body_span(source, m.start(), m.end());
                let body = source.get(body_start..body_end).unwrap_or("");
                if Self::body_always_exits(body) {
                    let scope_end =
                        Self::find_enclosing_scope_end_from(source, m.start(), body_end);
                    self.min_len_guards.push(MinLenGuard {
                        target: target_m.as_str().to_string(),
                        min_len: 1,
                        start: body_end,
                        end: scope_end,
                    });
                }
            }
        }

        // 3. Python `if len(xs) <op> K:`
        for cap in RE_PY_IF_LEN_CONST.captures_iter(source) {
            if let (Some(m), Some(target_m), Some(op_m), Some(num_m)) =
                (cap.get(0), cap.get(2), cap.get(3), cap.get(4))
            {
                let k: usize = match num_m.as_str().parse() {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                let (body_start, body_end) = Self::find_py_body_span(source, m.start(), m.end());
                let cond_slice = source.get(m.start()..m.end()).unwrap_or("");
                let body = source.get(body_start..body_end).unwrap_or("");
                match op_m.as_str() {
                    ">" if !Self::condition_has_unsound_or(cond_slice) => {
                        self.min_len_guards.push(MinLenGuard {
                            target: target_m.as_str().to_string(),
                            min_len: k.saturating_add(1),
                            start: num_m.end(),
                            end: body_end,
                        })
                    }
                    ">=" => self.min_len_guards.push(MinLenGuard {
                        target: target_m.as_str().to_string(),
                        min_len: k,
                        start: num_m.end(),
                        end: body_end,
                    }),
                    "!=" if k == 0 => self.min_len_guards.push(MinLenGuard {
                        target: target_m.as_str().to_string(),
                        min_len: 1,
                        start: num_m.end(),
                        end: body_end,
                    }),
                    "!=" if k > 0
                        && !Self::condition_has_unsound_and(cond_slice)
                        && Self::body_always_exits(body) =>
                    {
                        let scope_end =
                            Self::find_enclosing_scope_end_from(source, m.start(), body_end);
                        self.min_len_guards.push(MinLenGuard {
                            target: target_m.as_str().to_string(),
                            min_len: k,
                            start: body_end,
                            end: scope_end,
                        });
                    }
                    "==" if k > 0 => self.min_len_guards.push(MinLenGuard {
                        target: target_m.as_str().to_string(),
                        min_len: k,
                        start: num_m.end(),
                        end: body_end,
                    }),
                    "==" if k == 0
                        && !Self::condition_has_unsound_and(cond_slice)
                        && Self::body_always_exits(body) =>
                    {
                        let scope_end =
                            Self::find_enclosing_scope_end_from(source, m.start(), body_end);
                        self.min_len_guards.push(MinLenGuard {
                            target: target_m.as_str().to_string(),
                            min_len: 1,
                            start: body_end,
                            end: scope_end,
                        });
                    }
                    "<" if !Self::condition_has_unsound_and(cond_slice)
                        && Self::body_always_exits(body) =>
                    {
                        let scope_end =
                            Self::find_enclosing_scope_end_from(source, m.start(), body_end);
                        self.min_len_guards.push(MinLenGuard {
                            target: target_m.as_str().to_string(),
                            min_len: k,
                            start: body_end,
                            end: scope_end,
                        });
                    }
                    "<=" if !Self::condition_has_unsound_and(cond_slice)
                        && Self::body_always_exits(body) =>
                    {
                        let scope_end =
                            Self::find_enclosing_scope_end_from(source, m.start(), body_end);
                        self.min_len_guards.push(MinLenGuard {
                            target: target_m.as_str().to_string(),
                            min_len: k.saturating_add(1),
                            start: body_end,
                            end: scope_end,
                        });
                    }
                    _ => {}
                }
            }
        }

        // 4. Python `if i < len(xs):` / `if i >= len(xs): return`
        for cap in RE_PY_IF_IDX.captures_iter(source) {
            if let (Some(m), Some(idx_m), Some(op_m), Some(target_m)) =
                (cap.get(0), cap.get(2), cap.get(3), cap.get(4))
            {
                let (body_start, body_end) = Self::find_py_body_span(source, m.start(), m.end());
                let body = source.get(body_start..body_end).unwrap_or("");
                if op_m.as_str() == "<" {
                    self.index_guards.push(IndexGuard {
                        target: target_m.as_str().to_string(),
                        index_var: idx_m.as_str().to_string(),
                        start: m.end(),
                        end: body_end,
                    });
                } else if op_m.as_str() == ">=" && Self::body_always_exits(body) {
                    let scope_end =
                        Self::find_enclosing_scope_end_from(source, m.start(), body_end);
                    self.index_guards.push(IndexGuard {
                        target: target_m.as_str().to_string(),
                        index_var: idx_m.as_str().to_string(),
                        start: body_end,
                        end: scope_end,
                    });
                }
            }
        }

        // 5. Python `if len(xs) > i:` / `if len(xs) <= i: return`
        for cap in RE_PY_IF_LEN_GT_IDX.captures_iter(source) {
            if let (Some(m), Some(target_m), Some(op_m), Some(idx_m)) =
                (cap.get(0), cap.get(2), cap.get(3), cap.get(4))
            {
                let (body_start, body_end) = Self::find_py_body_span(source, m.start(), m.end());
                let body = source.get(body_start..body_end).unwrap_or("");
                if op_m.as_str() == ">" {
                    self.index_guards.push(IndexGuard {
                        target: target_m.as_str().to_string(),
                        index_var: idx_m.as_str().to_string(),
                        start: m.end(),
                        end: body_end,
                    });
                } else if op_m.as_str() == "<=" && Self::body_always_exits(body) {
                    let scope_end =
                        Self::find_enclosing_scope_end_from(source, m.start(), body_end);
                    self.index_guards.push(IndexGuard {
                        target: target_m.as_str().to_string(),
                        index_var: idx_m.as_str().to_string(),
                        start: body_end,
                        end: scope_end,
                    });
                }
            }
        }

        // 6. Rust/JS/TS `if !xs.is_empty()` / `if xs.is_empty() { return; }` / `if xs.is_empty() { ... } else { ... }`
        for cap in RE_BRACE_IS_EMPTY.captures_iter(source) {
            if let (Some(m), Some(target_m)) = (cap.get(0), cap.get(2)) {
                let negated = cap.get(1).is_some();
                let (body_start, body_end) =
                    Self::find_control_body_span(source, m.start(), m.end());
                let cond_slice = source.get(m.start()..body_start).unwrap_or("");
                let body = source.get(body_start..body_end).unwrap_or("");
                if negated {
                    if !Self::condition_has_unsound_or(cond_slice) {
                        self.min_len_guards.push(MinLenGuard {
                            target: target_m.as_str().to_string(),
                            min_len: 1,
                            start: m.end(),
                            end: body_end,
                        });
                    }
                } else if !Self::condition_has_unsound_and(cond_slice)
                    && Self::body_always_exits(body)
                {
                    let scope_end = Self::find_enclosing_scope_end(source, body_end);
                    self.min_len_guards.push(MinLenGuard {
                        target: target_m.as_str().to_string(),
                        min_len: 1,
                        start: body_end,
                        end: scope_end,
                    });
                } else if !Self::condition_has_unsound_and(cond_slice) {
                    if let Some((else_start, else_end)) =
                        Self::find_else_chain_span(source, body_end)
                    {
                        self.min_len_guards.push(MinLenGuard {
                            target: target_m.as_str().to_string(),
                            min_len: 1,
                            start: else_start,
                            end: else_end,
                        });
                    }
                }
            }
        }

        // 7. Rust/JS/TS `if xs.len() <op> K` / `if (xs.length <op> K)`
        for cap in RE_BRACE_LEN_CONST.captures_iter(source) {
            if let (Some(m), Some(target_m), Some(op_m), Some(num_m)) =
                (cap.get(0), cap.get(1), cap.get(2), cap.get(3))
            {
                let k: usize = match num_m.as_str().parse() {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                let (body_start, body_end) =
                    Self::find_control_body_span(source, m.start(), m.end());
                let cond_slice = source.get(m.start()..body_start).unwrap_or("");
                let body = source.get(body_start..body_end).unwrap_or("");
                match op_m.as_str() {
                    ">" if !Self::condition_has_unsound_or(cond_slice) => {
                        self.min_len_guards.push(MinLenGuard {
                            target: target_m.as_str().to_string(),
                            min_len: k.saturating_add(1),
                            start: m.end(),
                            end: body_end,
                        })
                    }
                    ">=" if !Self::condition_has_unsound_or(cond_slice) => {
                        self.min_len_guards.push(MinLenGuard {
                            target: target_m.as_str().to_string(),
                            min_len: k,
                            start: m.end(),
                            end: body_end,
                        })
                    }
                    "!=" | "!==" if k == 0 && !Self::condition_has_unsound_or(cond_slice) => {
                        self.min_len_guards.push(MinLenGuard {
                            target: target_m.as_str().to_string(),
                            min_len: 1,
                            start: m.end(),
                            end: body_end,
                        })
                    }
                    "==" | "==="
                        if k == 0
                            && !Self::condition_has_unsound_and(cond_slice)
                            && Self::body_always_exits(body) =>
                    {
                        let scope_end = Self::find_enclosing_scope_end(source, body_end);
                        self.min_len_guards.push(MinLenGuard {
                            target: target_m.as_str().to_string(),
                            min_len: 1,
                            start: body_end,
                            end: scope_end,
                        });
                    }
                    "<" if !Self::condition_has_unsound_and(cond_slice)
                        && Self::body_always_exits(body) =>
                    {
                        let scope_end = Self::find_enclosing_scope_end(source, body_end);
                        self.min_len_guards.push(MinLenGuard {
                            target: target_m.as_str().to_string(),
                            min_len: k,
                            start: body_end,
                            end: scope_end,
                        });
                    }
                    "<=" if !Self::condition_has_unsound_and(cond_slice)
                        && Self::body_always_exits(body) =>
                    {
                        let scope_end = Self::find_enclosing_scope_end(source, body_end);
                        self.min_len_guards.push(MinLenGuard {
                            target: target_m.as_str().to_string(),
                            min_len: k.saturating_add(1),
                            start: body_end,
                            end: scope_end,
                        });
                    }
                    _ => {}
                }
            }
        }

        // 7b. Reversed Rust/JS/TS `if (0 === xs.length)` / `if (1 > xs.length)`
        for cap in RE_BRACE_CONST_LEN.captures_iter(source) {
            if let (Some(m), Some(num_m), Some(op_m), Some(target_m)) =
                (cap.get(0), cap.get(1), cap.get(2), cap.get(3))
            {
                let k: usize = match num_m.as_str().parse() {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                let (body_start, body_end) =
                    Self::find_control_body_span(source, m.start(), m.end());
                let body = source.get(body_start..body_end).unwrap_or("");
                match op_m.as_str() {
                    "<" => self.min_len_guards.push(MinLenGuard {
                        target: target_m.as_str().to_string(),
                        min_len: k.saturating_add(1),
                        start: body_start,
                        end: body_end,
                    }),
                    "<=" => self.min_len_guards.push(MinLenGuard {
                        target: target_m.as_str().to_string(),
                        min_len: k,
                        start: body_start,
                        end: body_end,
                    }),
                    "!=" | "!==" if k == 0 => self.min_len_guards.push(MinLenGuard {
                        target: target_m.as_str().to_string(),
                        min_len: 1,
                        start: body_start,
                        end: body_end,
                    }),
                    "==" | "===" if k == 0 && Self::body_always_exits(body) => {
                        let scope_end = Self::find_enclosing_scope_end(source, body_end);
                        self.min_len_guards.push(MinLenGuard {
                            target: target_m.as_str().to_string(),
                            min_len: 1,
                            start: body_end,
                            end: scope_end,
                        });
                    }
                    ">" if Self::body_always_exits(body) => {
                        let scope_end = Self::find_enclosing_scope_end(source, body_end);
                        self.min_len_guards.push(MinLenGuard {
                            target: target_m.as_str().to_string(),
                            min_len: k,
                            start: body_end,
                            end: scope_end,
                        });
                    }
                    ">=" if Self::body_always_exits(body) => {
                        let scope_end = Self::find_enclosing_scope_end(source, body_end);
                        self.min_len_guards.push(MinLenGuard {
                            target: target_m.as_str().to_string(),
                            min_len: k.saturating_add(1),
                            start: body_end,
                            end: scope_end,
                        });
                    }
                    _ => {}
                }
            }
        }

        // 7b. Python `while xs:` truthiness loop (guards `xs.pop()` / `xs[0]` inside loop body)
        if source.contains("while ") {
            for cap in RE_PY_WHILE_TRUTHY.captures_iter(source) {
                if let (Some(m), Some(target_m)) = (cap.get(0), cap.get(2)) {
                    let (body_start, body_end) =
                        Self::find_py_body_span(source, m.start(), m.end());
                    self.min_len_guards.push(MinLenGuard {
                        target: target_m.as_str().to_string(),
                        min_len: 1,
                        start: body_start,
                        end: body_end,
                    });
                }
            }
        }

        // 8. JS/TS `if (xs.length)` / `if (!xs.length) { return; }`
        for cap in RE_JS_IF_TRUTHY_LEN.captures_iter(source) {
            if let (Some(m), Some(target_m)) = (cap.get(0), cap.get(2)) {
                let negated = cap.get(1).is_some();
                let (body_start, body_end) =
                    Self::find_control_body_span(source, m.start(), m.end());
                let body = source.get(body_start..body_end).unwrap_or("");
                if !negated {
                    self.min_len_guards.push(MinLenGuard {
                        target: target_m.as_str().to_string(),
                        min_len: 1,
                        start: m.end(),
                        end: body_end,
                    });
                } else if Self::body_always_exits(body) {
                    let scope_end = Self::find_enclosing_scope_end(source, body_end);
                    self.min_len_guards.push(MinLenGuard {
                        target: target_m.as_str().to_string(),
                        min_len: 1,
                        start: body_end,
                        end: scope_end,
                    });
                }
            }
        }

        // 8b. JS/TS chained conjunction/disjunction length guards (including nested `xs[0].length`)
        if source.contains(".length") && (source.contains("&&") || source.contains("||")) {
            for cap in RE_JS_IF_COND.captures_iter(source) {
                let (Some(m), Some(cond_m)) = (cap.get(0), cap.get(1)) else {
                    continue;
                };
                let cond = cond_m.as_str();
                if !cond.contains(".length") {
                    continue;
                }
                let has_and = cond.contains("&&");
                let has_or = cond.contains("||");
                if has_and && has_or {
                    continue; // Mixed boolean ops: do not assume soundness
                }
                let (body_start, body_end) =
                    Self::find_control_body_span(source, m.start(), m.end());
                let body = source.get(body_start..body_end).unwrap_or("");
                if has_and {
                    // Positive conjunction: all non-negated `.length` terms hold in `then` body
                    // AND hold for subsequent terms in the same `&&` condition (short-circuit).
                    let mut search_from = 0usize;
                    for part in cond.split("&&") {
                        let trimmed = part.trim();
                        let part_rel = cond[search_from..]
                            .find(trimmed)
                            .map(|p| search_from + p)
                            .unwrap_or(search_from);
                        let part_end_abs = cond_m.start() + part_rel + trimmed.len();
                        search_from = part_rel + trimmed.len();
                        if let Some(tcap) = RE_JS_LEN_TERM.captures(trimmed) {
                            if tcap.get(1).is_some() {
                                continue; // negated term in &&
                            }
                            let Some(tgt_m) = tcap.get(2) else { continue };
                            let min_len = match (tcap.get(3), tcap.get(4)) {
                                (Some(op), Some(num)) => {
                                    let k = num.as_str().parse::<usize>().unwrap_or(0);
                                    if op.as_str() == ">" {
                                        k.saturating_add(1)
                                    } else {
                                        k
                                    }
                                }
                                _ => 1,
                            };
                            if min_len > 0 {
                                self.min_len_guards.push(MinLenGuard {
                                    target: tgt_m.as_str().to_string(),
                                    min_len,
                                    start: part_end_abs,
                                    end: body_end,
                                });
                            }
                        }
                    }
                } else if has_or && Self::body_always_exits(body) {
                    // Negated disjunction early-exit: `if (!xs.length || !xs[0].length) return;`
                    // After exit, ALL negated terms are guaranteed non-empty; also within the `if`
                    // condition itself, `!xs.length ||` guarantees `xs` non-empty for later terms.
                    let scope_end = Self::find_enclosing_scope_end(source, body_end);
                    let mut search_from = 0usize;
                    for part in cond.split("||") {
                        let trimmed = part.trim();
                        let part_rel = cond[search_from..]
                            .find(trimmed)
                            .map(|p| search_from + p)
                            .unwrap_or(search_from);
                        let part_end_abs = cond_m.start() + part_rel + trimmed.len();
                        search_from = part_rel + trimmed.len();
                        if let Some(tcap) = RE_JS_LEN_TERM.captures(trimmed) {
                            if tcap.get(1).is_none() || tcap.get(3).is_some() {
                                continue; // require bare `!target.length`
                            }
                            let Some(tgt_m) = tcap.get(2) else { continue };
                            // Guard remaining condition terms (`xs[0]` inside `!xs[0].length`)
                            self.min_len_guards.push(MinLenGuard {
                                target: tgt_m.as_str().to_string(),
                                min_len: 1,
                                start: part_end_abs,
                                end: cond_m.end(),
                            });
                            // Guard post-early-exit scope
                            self.min_len_guards.push(MinLenGuard {
                                target: tgt_m.as_str().to_string(),
                                min_len: 1,
                                start: body_end,
                                end: scope_end,
                            });
                        }
                    }
                }
            }
        }

        // 9. Rust/JS/TS `if i < xs.len()` / `if i >= xs.len() { return; }`
        for cap in RE_BRACE_IDX.captures_iter(source) {
            if let (Some(m), Some(idx_m), Some(op_m), Some(target_m)) =
                (cap.get(0), cap.get(1), cap.get(2), cap.get(3))
            {
                let (body_start, body_end) =
                    Self::find_control_body_span(source, m.start(), m.end());
                let cond_slice = source.get(m.start()..body_start).unwrap_or("");
                let body = source.get(body_start..body_end).unwrap_or("");
                if op_m.as_str() == "<" && !Self::condition_has_unsound_or(cond_slice) {
                    self.index_guards.push(IndexGuard {
                        target: target_m.as_str().to_string(),
                        index_var: idx_m.as_str().to_string(),
                        start: m.end(),
                        end: body_end,
                    });
                } else if op_m.as_str() == ">="
                    && !Self::condition_has_unsound_and(cond_slice)
                    && Self::body_always_exits(body)
                {
                    let scope_end = Self::find_enclosing_scope_end(source, body_end);
                    self.index_guards.push(IndexGuard {
                        target: target_m.as_str().to_string(),
                        index_var: idx_m.as_str().to_string(),
                        start: body_end,
                        end: scope_end,
                    });
                }
            }
        }

        // 9a2. Rust `if bytes.len() < Self::HEADER_SIZE { return Err(...); }` / `if bytes.len() >= CONST { ... }`
        if !self.const_usizes.is_empty() {
            for cap in RE_BRACE_LEN_NAMED_CONST.captures_iter(source) {
                if let (Some(m), Some(target_m), Some(op_m), Some(const_m)) =
                    (cap.get(0), cap.get(1), cap.get(2), cap.get(3))
                {
                    if let Some(&k) = self.const_usizes.get(const_m.as_str()) {
                        let (body_start, body_end) =
                            Self::find_control_body_span(source, m.start(), m.end());
                        let body = source.get(body_start..body_end).unwrap_or("");
                        let target = target_m.as_str().to_string();
                        match op_m.as_str() {
                            ">=" => {
                                if k > 0 {
                                    self.min_len_guards.push(MinLenGuard {
                                        target,
                                        min_len: k,
                                        start: body_start,
                                        end: body_end,
                                    });
                                }
                            }
                            ">" => {
                                self.min_len_guards.push(MinLenGuard {
                                    target,
                                    min_len: k.saturating_add(1),
                                    start: body_start,
                                    end: body_end,
                                });
                            }
                            "<" if Self::body_always_exits(body) => {
                                if k > 0 {
                                    let scope_end =
                                        Self::find_enclosing_scope_end(source, body_end);
                                    self.min_len_guards.push(MinLenGuard {
                                        target,
                                        min_len: k,
                                        start: body_end,
                                        end: scope_end,
                                    });
                                }
                            }
                            "<=" if Self::body_always_exits(body) => {
                                let scope_end = Self::find_enclosing_scope_end(source, body_end);
                                self.min_len_guards.push(MinLenGuard {
                                    target,
                                    min_len: k.saturating_add(1),
                                    start: body_end,
                                    end: scope_end,
                                });
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        // 9a3. Rust `if available < Self::MIN_FRAME_SIZE { return Err(...); }` where `available` is a length alias
        if !self.const_usizes.is_empty() && !self.len_aliases.is_empty() {
            for cap in RE_BRACE_ALIAS_NAMED_CONST.captures_iter(source) {
                if let (Some(m), Some(alias_m), Some(op_m), Some(const_m)) =
                    (cap.get(0), cap.get(1), cap.get(2), cap.get(3))
                {
                    if let Some(&k) = self.const_usizes.get(const_m.as_str()) {
                        let targets =
                            self.resolve_all_aliases_checked(source, alias_m.as_str(), m.start());
                        if targets.is_empty() {
                            continue;
                        }
                        let (body_start, body_end) =
                            Self::find_control_body_span(source, m.start(), m.end());
                        let body = source.get(body_start..body_end).unwrap_or("");
                        for target in targets {
                            match op_m.as_str() {
                                ">=" if k > 0 => self.min_len_guards.push(MinLenGuard {
                                    target,
                                    min_len: k,
                                    start: body_start,
                                    end: body_end,
                                }),
                                ">" => self.min_len_guards.push(MinLenGuard {
                                    target,
                                    min_len: k.saturating_add(1),
                                    start: body_start,
                                    end: body_end,
                                }),
                                "<" if k > 0 && Self::body_always_exits(body) => {
                                    let scope_end =
                                        Self::find_enclosing_scope_end(source, body_end);
                                    self.min_len_guards.push(MinLenGuard {
                                        target,
                                        min_len: k,
                                        start: body_end,
                                        end: scope_end,
                                    });
                                }
                                "<=" if Self::body_always_exits(body) => {
                                    let scope_end =
                                        Self::find_enclosing_scope_end(source, body_end);
                                    self.min_len_guards.push(MinLenGuard {
                                        target,
                                        min_len: k.saturating_add(1),
                                        start: body_end,
                                        end: scope_end,
                                    });
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
        }

        // 9a4. Scoped positive-offset guards: `while k + 1 < len { ... }`, `if i + 1 < xs.len() { ... }`,
        // and early-exit `if idx + 1 >= args.len() { return/exit; }`
        if source.contains('+') {
            if source.contains("while ") {
                for cap in RE_OFFSET_GUARD_WHILE.captures_iter(source) {
                    let (Some(m), Some(var_m), Some(k_m)) = (cap.get(0), cap.get(1), cap.get(2))
                    else {
                        continue;
                    };
                    let Ok(k) = k_m.as_str().parse::<usize>() else {
                        continue;
                    };
                    if k == 0 {
                        continue;
                    }
                    let targets = if let Some(tgt_m) = cap.get(3) {
                        vec![tgt_m.as_str().to_string()]
                    } else if let Some(alias_m) = cap.get(4) {
                        self.resolve_all_aliases_checked(source, alias_m.as_str(), m.start())
                    } else {
                        continue;
                    };
                    if targets.is_empty() {
                        continue;
                    }
                    let (body_start, body_end) =
                        Self::find_control_body_span(source, m.start(), m.end());
                    let cond_slice = source.get(m.start()..body_start).unwrap_or("");
                    if cond_slice.contains("||") {
                        continue;
                    }
                    for target in targets {
                        self.invariants.push(LoopInvariant {
                            target: target.clone(),
                            induction_var: var_m.as_str().to_string(),
                            body_start: m.end(),
                            body_end,
                        });
                        self.offset_guards.push(OffsetGuard {
                            target,
                            index_var: var_m.as_str().to_string(),
                            min_offset: k,
                            start: m.end(),
                            end: body_end,
                        });
                    }
                }
            }
            if source.contains("if ") {
                for cap in RE_OFFSET_GUARD_IF.captures_iter(source) {
                    let (Some(m), Some(var_m), Some(k_m), Some(op_m)) =
                        (cap.get(0), cap.get(1), cap.get(2), cap.get(3))
                    else {
                        continue;
                    };
                    let Ok(k) = k_m.as_str().parse::<usize>() else {
                        continue;
                    };
                    if k == 0 {
                        continue;
                    }
                    let targets = if let Some(tgt_m) = cap.get(4) {
                        vec![tgt_m.as_str().to_string()]
                    } else if let Some(alias_m) = cap.get(5) {
                        let resolved =
                            self.resolve_all_aliases_checked(source, alias_m.as_str(), m.start());
                        if !resolved.is_empty() {
                            resolved
                        } else {
                            // Transitive bound: `if p + K < i` where `i` is an active LoopInvariant for `target`
                            let upper_var = alias_m.as_str();
                            self.invariants
                                .iter()
                                .filter(|inv| {
                                    inv.induction_var == upper_var
                                        && m.start() >= inv.body_start
                                        && m.start() <= inv.body_end
                                })
                                .map(|inv| inv.target.clone())
                                .collect()
                        }
                    } else {
                        continue;
                    };
                    if targets.is_empty() {
                        continue;
                    }
                    let (body_start, body_end) =
                        Self::find_control_body_span(source, m.start(), m.end());
                    let cond_slice = source.get(m.start()..body_start).unwrap_or("");
                    let body = source.get(body_start..body_end).unwrap_or("");
                    match op_m.as_str() {
                        "<" if !Self::condition_has_unsound_or(cond_slice) => {
                            for target in targets {
                                self.index_guards.push(IndexGuard {
                                    target: target.clone(),
                                    index_var: var_m.as_str().to_string(),
                                    start: m.end(),
                                    end: body_end,
                                });
                                self.offset_guards.push(OffsetGuard {
                                    target,
                                    index_var: var_m.as_str().to_string(),
                                    min_offset: k,
                                    start: m.end(),
                                    end: body_end,
                                });
                            }
                        }
                        ">=" if !Self::condition_has_unsound_and(cond_slice)
                            && Self::body_always_exits(body) =>
                        {
                            let scope_end = Self::find_enclosing_scope_end(source, body_end);
                            for target in targets {
                                self.index_guards.push(IndexGuard {
                                    target: target.clone(),
                                    index_var: var_m.as_str().to_string(),
                                    start: body_end,
                                    end: scope_end,
                                });
                                self.offset_guards.push(OffsetGuard {
                                    target,
                                    index_var: var_m.as_str().to_string(),
                                    min_offset: k,
                                    start: body_end,
                                    end: scope_end,
                                });
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        // 9b. Rust/JS/TS `if i < len` / `if i >= len { return; }` where `len` is a non-stale length alias
        for cap in RE_BRACE_IDX_ALIAS.captures_iter(source) {
            if let (Some(m), Some(idx_m), Some(op_m), Some(alias_m)) =
                (cap.get(0), cap.get(1), cap.get(2), cap.get(3))
            {
                if let Some(target) =
                    self.resolve_alias_checked(source, alias_m.as_str(), m.start())
                {
                    let (body_start, body_end) =
                        Self::find_control_body_span(source, m.start(), m.end());
                    let cond_slice = source.get(m.start()..body_start).unwrap_or("");
                    let body = source.get(body_start..body_end).unwrap_or("");
                    match op_m.as_str() {
                        "<" if !Self::condition_has_unsound_or(cond_slice) => {
                            self.index_guards.push(IndexGuard {
                                target,
                                index_var: idx_m.as_str().to_string(),
                                start: m.end(),
                                end: body_end,
                            })
                        }
                        ">=" if !Self::condition_has_unsound_and(cond_slice)
                            && Self::body_always_exits(body) =>
                        {
                            let scope_end = Self::find_enclosing_scope_end(source, body_end);
                            self.index_guards.push(IndexGuard {
                                target,
                                index_var: idx_m.as_str().to_string(),
                                start: body_end,
                                end: scope_end,
                            });
                        }
                        _ => {}
                    }
                }
            }
        }

        // 9c. Rust/JS/TS `if len > i` / `if len <= i { return; }` where `len` is a non-stale length alias
        for cap in RE_BRACE_LEN_ALIAS_GT_IDX.captures_iter(source) {
            if let (Some(m), Some(alias_m), Some(op_m), Some(idx_m)) =
                (cap.get(0), cap.get(1), cap.get(2), cap.get(3))
            {
                if let Some(target) =
                    self.resolve_alias_checked(source, alias_m.as_str(), m.start())
                {
                    let (body_start, body_end) =
                        Self::find_control_body_span(source, m.start(), m.end());
                    let body = source.get(body_start..body_end).unwrap_or("");
                    match op_m.as_str() {
                        ">" => self.index_guards.push(IndexGuard {
                            target,
                            index_var: idx_m.as_str().to_string(),
                            start: m.end(),
                            end: body_end,
                        }),
                        "<=" if Self::body_always_exits(body) => {
                            let scope_end = Self::find_enclosing_scope_end(source, body_end);
                            self.index_guards.push(IndexGuard {
                                target,
                                index_var: idx_m.as_str().to_string(),
                                start: body_end,
                                end: scope_end,
                            });
                        }
                        _ => {}
                    }
                }
            }
        }

        // 9d. Python & JS/TS ternary / conditional-expression guards
        for cap in RE_PY_TERNARY_TRUTHY.captures_iter(source) {
            if let (Some(prefix_m), Some(target_m)) = (cap.get(1), cap.get(2)) {
                let prefix_trim = prefix_m.as_str().trim();
                if !prefix_trim.is_empty()
                    && !prefix_trim.starts_with('#')
                    && !prefix_trim.starts_with("//")
                {
                    self.min_len_guards.push(MinLenGuard {
                        target: target_m.as_str().to_string(),
                        min_len: 1,
                        start: prefix_m.start(),
                        end: prefix_m.end(),
                    });
                }
            }
        }
        for cap in RE_PY_TERNARY_LEN.captures_iter(source) {
            if let (Some(prefix_m), Some(target_m), Some(op_m), Some(num_m)) =
                (cap.get(1), cap.get(2), cap.get(3), cap.get(4))
            {
                let prefix_trim = prefix_m.as_str().trim();
                if !prefix_trim.is_empty()
                    && !prefix_trim.starts_with('#')
                    && !prefix_trim.starts_with("//")
                {
                    if let Ok(n) = num_m.as_str().parse::<usize>() {
                        let min_len = if op_m.as_str() == ">" { n + 1 } else { n };
                        if min_len > 0 {
                            self.min_len_guards.push(MinLenGuard {
                                target: target_m.as_str().to_string(),
                                min_len,
                                start: prefix_m.start(),
                                end: prefix_m.end(),
                            });
                        }
                    }
                }
            }
        }
        for cap in RE_PY_TERNARY_IDX.captures_iter(source) {
            if let (Some(prefix_m), Some(idx_m), Some(target_m)) =
                (cap.get(1), cap.get(2), cap.get(3))
            {
                let prefix_trim = prefix_m.as_str().trim();
                if !prefix_trim.is_empty()
                    && !prefix_trim.starts_with('#')
                    && !prefix_trim.starts_with("//")
                {
                    self.index_guards.push(IndexGuard {
                        target: target_m.as_str().to_string(),
                        index_var: idx_m.as_str().to_string(),
                        start: prefix_m.start(),
                        end: prefix_m.end(),
                    });
                }
            }
        }
        for cap in RE_JS_TERNARY_TRUTHY.captures_iter(source) {
            if let (Some(target_m), Some(then_m)) = (cap.get(1), cap.get(2)) {
                self.min_len_guards.push(MinLenGuard {
                    target: target_m.as_str().to_string(),
                    min_len: 1,
                    start: then_m.start(),
                    end: then_m.end(),
                });
            }
        }
        for cap in RE_JS_TERNARY_LEN.captures_iter(source) {
            if let (Some(target_m), Some(op_m), Some(num_m), Some(then_m)) =
                (cap.get(1), cap.get(2), cap.get(3), cap.get(4))
            {
                if let Ok(n) = num_m.as_str().parse::<usize>() {
                    let min_len = if op_m.as_str() == ">" { n + 1 } else { n };
                    if min_len > 0 {
                        self.min_len_guards.push(MinLenGuard {
                            target: target_m.as_str().to_string(),
                            min_len,
                            start: then_m.start(),
                            end: then_m.end(),
                        });
                    }
                }
            }
        }
        for cap in RE_JS_TERNARY_IDX.captures_iter(source) {
            if let (Some(idx_m), Some(target_m), Some(then_m)) =
                (cap.get(1), cap.get(2), cap.get(3))
            {
                self.index_guards.push(IndexGuard {
                    target: target_m.as_str().to_string(),
                    index_var: idx_m.as_str().to_string(),
                    start: then_m.start(),
                    end: then_m.end(),
                });
            }
        }

        // 10. Rust/JS/TS `if xs.len() > i` / `if xs.len() <= i { return; }`
        for cap in RE_BRACE_LEN_GT_IDX.captures_iter(source) {
            if let (Some(m), Some(target_m), Some(op_m), Some(idx_m)) =
                (cap.get(0), cap.get(1), cap.get(2), cap.get(3))
            {
                let (body_start, body_end) =
                    Self::find_control_body_span(source, m.start(), m.end());
                let body = source.get(body_start..body_end).unwrap_or("");
                if op_m.as_str() == ">" {
                    self.index_guards.push(IndexGuard {
                        target: target_m.as_str().to_string(),
                        index_var: idx_m.as_str().to_string(),
                        start: m.end(),
                        end: body_end,
                    });
                } else if op_m.as_str() == "<=" && Self::body_always_exits(body) {
                    let scope_end = Self::find_enclosing_scope_end(source, body_end);
                    self.index_guards.push(IndexGuard {
                        target: target_m.as_str().to_string(),
                        index_var: idx_m.as_str().to_string(),
                        start: body_end,
                        end: scope_end,
                    });
                }
            }
        }
    }

    fn extract_subrange_from_index_guards(&mut self, source: &str) {
        let len = source.len();
        // 1. Rust `if let Some(pos) = target.iter().position(...)` / `rposition(...)`
        if source.contains("position(") {
            for cap in RE_RUST_ITER_POSITION.captures_iter(source) {
                if let (Some(m), Some(pos_m), Some(target_m)) = (cap.get(0), cap.get(1), cap.get(2))
                {
                    let (body_start, body_end) =
                        Self::find_control_body_span(source, m.start(), m.end());
                    if body_end > body_start {
                        self.index_guards.push(IndexGuard {
                            target: target_m.as_str().to_string(),
                            index_var: pos_m.as_str().to_string(),
                            start: body_start,
                            end: body_end,
                        });
                    }
                }
            }
        }

        // 2. Rust sub-range loops bounded by an active IndexGuard (`if paren_idx < len { for k in (i..paren_idx).rev() { ... } }`)
        if source.contains("..") && !self.index_guards.is_empty() {
            let mut extra = Vec::new();
            for cap in RE_RUST_FOR_SUBRANGE.captures_iter(source) {
                if let (Some(m_full), Some(id_m), Some(upper_m)) =
                    (cap.get(0), cap.get(1), cap.get(2))
                {
                    let upper = upper_m.as_str();
                    let pos = m_full.start();
                    let brace_pos = m_full.end().saturating_sub(1);
                    let (body_start, body_end) = Self::find_body_span(source, brace_pos, len);
                    for g in &self.index_guards {
                        if g.index_var == upper && pos >= g.start && pos <= g.end {
                            extra.push(LoopInvariant {
                                target: g.target.clone(),
                                induction_var: id_m.as_str().to_string(),
                                body_start,
                                body_end,
                            });
                        }
                    }
                }
            }
            self.invariants.extend(extra);
        }
    }

    fn parse_top_level_bitmask_upper(rhs: &str) -> Option<usize> {
        let mut s = rhs.trim();
        if let Some(stripped) = s.strip_suffix("as usize") {
            s = stripped.trim();
        }
        while s.len() >= 2 && s.starts_with('(') && s.ends_with(')') {
            let bytes = s.as_bytes();
            let mut depth = 0i32;
            let mut wraps_all = true;
            for (i, &b) in bytes.iter().enumerate() {
                if b == b'(' {
                    depth = depth.saturating_add(1);
                } else if b == b')' {
                    depth = depth.saturating_sub(1);
                    if depth == 0 && i + 1 < bytes.len() {
                        wraps_all = false;
                        break;
                    }
                }
            }
            if wraps_all {
                s = s[1..bytes.len() - 1].trim();
            } else {
                break;
            }
        }
        let bytes = s.as_bytes();
        let mut depth = 0i32;
        let mut amp_pos: Option<usize> = None;
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth = (depth - 1).max(0),
                b'&' if depth == 0 => {
                    if i + 1 < bytes.len() && bytes[i + 1] == b'&' {
                        return None;
                    }
                    amp_pos = Some(i);
                }
                b'|' | b'+' | b'-' | b'*' if depth == 0 => {
                    return None;
                }
                _ => {}
            }
            i += 1;
        }
        let pos = amp_pos?;
        let mask_clean = s[pos + 1..].trim();
        let parsed = if let Some(hex) = mask_clean
            .strip_prefix("0x")
            .or_else(|| mask_clean.strip_prefix("0X"))
        {
            let hex_digits = hex
                .trim_end_matches(|c: char| !c.is_ascii_hexdigit() && c != '_')
                .replace('_', "");
            usize::from_str_radix(&hex_digits, 16).ok()
        } else {
            let dec_digits = mask_clean
                .trim_end_matches(|c: char| !c.is_ascii_digit() && c != '_')
                .replace('_', "");
            dec_digits.parse::<usize>().ok()
        };
        parsed.filter(|&v| v <= 65536)
    }

    fn extract_bitmask_bounds(&mut self, source: &str) {
        if !source.contains('&') {
            return;
        }
        for cap in RE_BITMASK_ASSIGN.captures_iter(source) {
            if let (Some(m), Some(var_m), Some(rhs_m)) = (cap.get(0), cap.get(1), cap.get(2)) {
                let rhs = rhs_m.as_str();
                if !rhs.contains('&') {
                    continue;
                }
                if let Some(mask) = Self::parse_top_level_bitmask_upper(rhs) {
                    let scope_end = Self::find_enclosing_scope_end(source, m.end());
                    self.bitmask_upper_bounds.push((
                        var_m.as_str().to_string(),
                        mask,
                        m.end(),
                        scope_end,
                    ));
                }
            }
        }
    }

    fn extract_assert_and_match_guards(&mut self, source: &str) {
        // 1. Assert length guards
        for cap in RE_ASSERT_LEN.captures_iter(source) {
            let m = match cap.get(0) {
                Some(m) => m,
                None => continue,
            };
            let scope_end = Self::find_enclosing_scope_end(source, m.end());
            if let Some(t) = cap.get(1) {
                self.min_len_guards.push(MinLenGuard {
                    target: t.as_str().to_string(),
                    min_len: 1,
                    start: m.end(),
                    end: scope_end,
                });
            } else if let (Some(t), Some(op), Some(num)) = (cap.get(2), cap.get(3), cap.get(4)) {
                if let Ok(k) = num.as_str().parse::<usize>() {
                    let min_len = if op.as_str() == ">" {
                        k.saturating_add(1)
                    } else {
                        k
                    };
                    self.min_len_guards.push(MinLenGuard {
                        target: t.as_str().to_string(),
                        min_len,
                        start: m.end(),
                        end: scope_end,
                    });
                }
            } else if let (Some(t), Some(op), Some(num)) = (cap.get(5), cap.get(6), cap.get(7)) {
                if let Ok(k) = num.as_str().parse::<usize>() {
                    let min_len = if op.as_str() == ">" {
                        k.saturating_add(1)
                    } else {
                        k
                    };
                    self.min_len_guards.push(MinLenGuard {
                        target: t.as_str().to_string(),
                        min_len,
                        start: m.end(),
                        end: scope_end,
                    });
                }
            }
        }

        // 2. Assert index guards
        for cap in RE_ASSERT_IDX.captures_iter(source) {
            if let (Some(m), Some(idx_m)) = (cap.get(0), cap.get(1)) {
                let target_opt = cap.get(2).or_else(|| cap.get(3));
                if let Some(target_m) = target_opt {
                    let scope_end = Self::find_enclosing_scope_end(source, m.end());
                    self.index_guards.push(IndexGuard {
                        target: target_m.as_str().to_string(),
                        index_var: idx_m.as_str().to_string(),
                        start: m.end(),
                        end: scope_end,
                    });
                }
            }
        }

        // 3. Match arm guards (`... if i < xs.len() => ...` / `case ... if i < len(xs):`)
        for cap in RE_MATCH_GUARD_IDX.captures_iter(source) {
            if let (Some(m), Some(idx_m)) = (cap.get(0), cap.get(1)) {
                if let Some(target_m) = cap.get(2).or_else(|| cap.get(3)) {
                    let (arm_start, arm_end) =
                        Self::find_match_arm_span(source, m.start(), m.end());
                    self.index_guards.push(IndexGuard {
                        target: target_m.as_str().to_string(),
                        index_var: idx_m.as_str().to_string(),
                        start: arm_start,
                        end: arm_end,
                    });
                }
            }
        }

        for cap in RE_MATCH_GUARD_NONEMPTY.captures_iter(source) {
            let m = match cap.get(0) {
                Some(m) => m,
                None => continue,
            };
            let (arm_start, arm_end) = Self::find_match_arm_span(source, m.start(), m.end());
            if let Some(t) = cap.get(1) {
                self.min_len_guards.push(MinLenGuard {
                    target: t.as_str().to_string(),
                    min_len: 1,
                    start: arm_start,
                    end: arm_end,
                });
            } else if let (Some(t), Some(op), Some(num)) = (cap.get(2), cap.get(3), cap.get(4)) {
                if let Ok(k) = num.as_str().parse::<usize>() {
                    let min_len = if op.as_str() == ">" {
                        k.saturating_add(1)
                    } else {
                        k
                    };
                    self.min_len_guards.push(MinLenGuard {
                        target: t.as_str().to_string(),
                        min_len,
                        start: arm_start,
                        end: arm_end,
                    });
                }
            } else if let (Some(t), Some(op), Some(num)) = (cap.get(5), cap.get(6), cap.get(7)) {
                if let Ok(k) = num.as_str().parse::<usize>() {
                    let min_len = if op.as_str() == ">" {
                        k.saturating_add(1)
                    } else {
                        k
                    };
                    self.min_len_guards.push(MinLenGuard {
                        target: t.as_str().to_string(),
                        min_len,
                        start: arm_start,
                        end: arm_end,
                    });
                }
            }
        }

        // 4. `match xs.len() { 0 => ..., 8 => { ... }, _ => xs[0] }`
        for cap in RE_MATCH_NONEMPTY_ARM.captures_iter(source) {
            if let (Some(m), Some(target_m)) = (cap.get(0), cap.get(1)) {
                let brace_pos = m.end().saturating_sub(1);
                let (body_start, body_end) = Self::find_body_span(source, brace_pos, source.len());
                let body = source.get(body_start..body_end).unwrap_or("");
                if body.contains("0 =>") || body.contains("[] =>") {
                    if let Some(wild_pos) = body.find("_ =>") {
                        let arm_start = body_start + wild_pos + 4;
                        self.min_len_guards.push(MinLenGuard {
                            target: target_m.as_str().to_string(),
                            min_len: 1,
                            start: arm_start,
                            end: body_end,
                        });
                    }
                }
                // Numeric literal arms (`6 => ...`, `8 => { ... }`) on `match xs.len()`
                if m.as_str().contains(".len") {
                    for arm_cap in RE_MATCH_NUM_ARM.captures_iter(body) {
                        let (Some(am), Some(num_m)) = (arm_cap.get(0), arm_cap.get(1)) else {
                            continue;
                        };
                        let Ok(k) = num_m.as_str().parse::<usize>() else {
                            continue;
                        };
                        if k == 0 {
                            continue;
                        }
                        let abs_arrow_end = body_start + am.end();
                        let (arm_start, arm_end) = Self::find_match_arm_span(
                            source,
                            body_start + am.start(),
                            abs_arrow_end,
                        );
                        self.min_len_guards.push(MinLenGuard {
                            target: target_m.as_str().to_string(),
                            min_len: k,
                            start: arm_start,
                            end: arm_end.min(body_end),
                        });
                    }
                }
            }
        }
    }

    fn extract_known_size_constructions(&mut self, source: &str) {
        // 1. Rust `vec![val; size]` / `[val; size]`
        for cap in RE_RUST_REPEAT_INIT.captures_iter(source) {
            if let (Some(m), Some(var_m), Some(size_m)) = (cap.get(0), cap.get(1), cap.get(2)) {
                let min_len = self.eval_size_expr_lower_bound(size_m.as_str().trim(), m.start());
                if min_len > 0 {
                    let scope_end = Self::find_enclosing_scope_end(source, m.end());
                    self.min_len_guards.push(MinLenGuard {
                        target: var_m.as_str().to_string(),
                        min_len,
                        start: m.end(),
                        end: scope_end,
                    });
                }
            }
        }

        // 2. Python `v = [val] * size`
        for cap in RE_PY_REPEAT_INIT.captures_iter(source) {
            if let (Some(m), Some(var_m), Some(size_m)) = (cap.get(0), cap.get(1), cap.get(2)) {
                let min_len = self.eval_size_expr_lower_bound(size_m.as_str().trim(), m.start());
                if min_len > 0 {
                    let scope_end = Self::find_enclosing_scope_end(source, m.end());
                    self.min_len_guards.push(MinLenGuard {
                        target: var_m.as_str().to_string(),
                        min_len,
                        start: m.end(),
                        end: scope_end,
                    });
                }
            }
        }

        // 3. JS/TS `new Array(N)` / `new Float32Array(N)`
        for cap in RE_JS_NEW_ARRAY.captures_iter(source) {
            if let (Some(m), Some(var_m), Some(num_m)) = (cap.get(0), cap.get(1), cap.get(2)) {
                if let Ok(n) = num_m.as_str().parse::<usize>() {
                    if n > 0 {
                        let scope_end = Self::find_enclosing_scope_end(source, m.end());
                        self.min_len_guards.push(MinLenGuard {
                            target: var_m.as_str().to_string(),
                            min_len: n,
                            start: m.end(),
                            end: scope_end,
                        });
                    }
                }
            }
        }

        // 3a. Rust `chunks_exact(N)` iterator bindings (`for c in xs.chunks_exact(N)`, `.zip(...)`, `while let ...next()`)
        if source.contains("chunks_exact") {
            let mut chunk_iters: Vec<(String, usize, usize, usize)> = Vec::new();
            for cap in RE_RUST_CHUNKS_EXACT_BIND.captures_iter(source) {
                if let (Some(m), Some(var_m), Some(num_m)) = (cap.get(0), cap.get(1), cap.get(2)) {
                    if let Ok(n) = num_m.as_str().parse::<usize>() {
                        if n > 0 {
                            let scope_end = Self::find_enclosing_scope_end(source, m.end());
                            chunk_iters.push((var_m.as_str().to_string(), n, m.end(), scope_end));
                        }
                    }
                }
            }
            let lookup_chunk = |name: &str, pos: usize| -> Option<usize> {
                chunk_iters
                    .iter()
                    .rev()
                    .find(|(v, _, s, e)| v == name && pos >= *s && pos <= *e)
                    .map(|(_, n, _, _)| *n)
            };
            for cap in RE_RUST_FOR_CHUNKS_DIRECT.captures_iter(source) {
                if let (Some(m), Some(var_m), Some(num_m)) = (cap.get(0), cap.get(1), cap.get(2)) {
                    if let Ok(n) = num_m.as_str().parse::<usize>() {
                        if n > 0 {
                            let brace_pos = m.end().saturating_sub(1);
                            let (body_start, body_end) =
                                Self::find_body_span(source, brace_pos, source.len());
                            self.min_len_guards.push(MinLenGuard {
                                target: var_m.as_str().to_string(),
                                min_len: n,
                                start: body_start,
                                end: body_end,
                            });
                        }
                    }
                }
            }
            if !chunk_iters.is_empty() {
                for cap in RE_RUST_FOR_ZIP_CHUNKS.captures_iter(source) {
                    if let (Some(m), Some(v1), Some(v2), Some(i1), Some(i2)) =
                        (cap.get(0), cap.get(1), cap.get(2), cap.get(3), cap.get(4))
                    {
                        let brace_pos = m.end().saturating_sub(1);
                        let (body_start, body_end) =
                            Self::find_body_span(source, brace_pos, source.len());
                        if let Some(n1) = lookup_chunk(i1.as_str(), m.start()) {
                            self.min_len_guards.push(MinLenGuard {
                                target: v1.as_str().to_string(),
                                min_len: n1,
                                start: body_start,
                                end: body_end,
                            });
                        }
                        if let Some(n2) = lookup_chunk(i2.as_str(), m.start()) {
                            self.min_len_guards.push(MinLenGuard {
                                target: v2.as_str().to_string(),
                                min_len: n2,
                                start: body_start,
                                end: body_end,
                            });
                        }
                    }
                }
                for cap in RE_RUST_WHILE_LET_ZIP_CHUNKS.captures_iter(source) {
                    if let (Some(m), Some(v1), Some(v2), Some(i1), Some(i2)) =
                        (cap.get(0), cap.get(1), cap.get(2), cap.get(3), cap.get(4))
                    {
                        let brace_pos = m.end().saturating_sub(1);
                        let (body_start, body_end) =
                            Self::find_body_span(source, brace_pos, source.len());
                        if let Some(n1) = lookup_chunk(i1.as_str(), m.start()) {
                            self.min_len_guards.push(MinLenGuard {
                                target: v1.as_str().to_string(),
                                min_len: n1,
                                start: body_start,
                                end: body_end,
                            });
                        }
                        if let Some(n2) = lookup_chunk(i2.as_str(), m.start()) {
                            self.min_len_guards.push(MinLenGuard {
                                target: v2.as_str().to_string(),
                                min_len: n2,
                                start: body_start,
                                end: body_end,
                            });
                        }
                    }
                }
                for cap in RE_RUST_WHILE_LET_CHUNK.captures_iter(source) {
                    if let (Some(m), Some(v1), Some(i1)) = (cap.get(0), cap.get(1), cap.get(2)) {
                        if let Some(n1) = lookup_chunk(i1.as_str(), m.start()) {
                            let brace_pos = m.end().saturating_sub(1);
                            let (body_start, body_end) =
                                Self::find_body_span(source, brace_pos, source.len());
                            self.min_len_guards.push(MinLenGuard {
                                target: v1.as_str().to_string(),
                                min_len: n1,
                                start: body_start,
                                end: body_end,
                            });
                        }
                    }
                }
            }
        }

        // 3b. Rust fixed-size array type annotations (`let mut h: [u32; 8] = ...`, `buf: &[u8; 24]`)
        for cap in RE_RUST_TYPED_ARRAY.captures_iter(source) {
            if let (Some(m), Some(var_m), Some(num_m)) = (cap.get(0), cap.get(1), cap.get(2)) {
                if let Ok(n) = num_m.as_str().parse::<usize>() {
                    if n > 0 {
                        let scope_end = Self::find_enclosing_scope_end(source, m.end());
                        self.min_len_guards.push(MinLenGuard {
                            target: var_m.as_str().to_string(),
                            min_len: n,
                            start: m.end(),
                            end: scope_end,
                        });
                    }
                }
            }
        }

        // 4. Array / Vec / List literals: `let a = [1, 2, 3]`
        for cap in RE_LITERAL_INIT.captures_iter(source) {
            if let (Some(m), Some(var_m), Some(inner_m)) = (cap.get(0), cap.get(1), cap.get(2)) {
                let inner = inner_m.as_str().trim();
                // Skip comprehension syntax like `[x for x in xs]`
                if inner.is_empty() || inner.contains(" for ") {
                    continue;
                }
                let elem_count = Self::count_top_level_elements(inner);
                if elem_count > 0 {
                    let scope_end = Self::find_enclosing_scope_end(source, m.end());
                    self.min_len_guards.push(MinLenGuard {
                        target: var_m.as_str().to_string(),
                        min_len: elem_count,
                        start: m.end(),
                        end: scope_end,
                    });
                }
            }
        }
    }

    fn eval_size_expr_lower_bound(&self, expr: &str, offset: usize) -> usize {
        let trimmed = expr.trim().trim_matches(|c| c == '(' || c == ')').trim();
        if let Ok(n) = trimmed.parse::<usize>() {
            return n;
        }
        // Handle `n + K` or `K + n`
        if let Some((lhs, rhs)) = trimmed.split_once('+') {
            let l = self.eval_size_expr_lower_bound(lhs, offset);
            let r = self.eval_size_expr_lower_bound(rhs, offset);
            return l.saturating_add(r);
        }
        // Handle `var as usize`
        let base_var = trimmed.split_whitespace().next().unwrap_or(trimmed);
        self.scalar_lower_bound_at(base_var, offset)
    }

    fn count_top_level_elements(inner: &str) -> usize {
        let mut count = 1usize;
        let mut depth = 0i32;
        let mut in_str = false;
        let mut quote = b'"';
        let bytes = inner.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            if in_str {
                if b == b'\\' {
                    i += 2;
                    continue;
                }
                if b == quote {
                    in_str = false;
                }
                i += 1;
                continue;
            }
            match b {
                b'"' | b'\'' | b'`' => {
                    in_str = true;
                    quote = b;
                }
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth = (depth - 1).max(0),
                b',' if depth == 0 => {
                    // Ignore trailing comma
                    let rest = inner[i + 1..].trim();
                    if !rest.is_empty() {
                        count += 1;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        count
    }

    fn extract_try_guards(&mut self, source: &str) {
        // 1. Python `try: ... except [IndexError|LookupError|Exception|...]:`
        for cap in RE_PY_TRY.captures_iter(source) {
            if let (Some(m), Some(indent_m)) = (cap.get(0), cap.get(1)) {
                let try_indent = indent_m.as_str().len();
                let (body_start, body_end) = Self::find_py_body_span(source, m.start(), m.end());
                let after = source.get(body_end..).unwrap_or("");
                // Check whether a matching `except` clause at the same indentation handles IndexError / LookupError / Exception / bare except
                for line in after.lines() {
                    let clean = line.trim_end_matches('\r');
                    let trimmed = clean.trim();
                    if trimmed.is_empty() || trimmed.starts_with('#') {
                        continue;
                    }
                    let line_indent = clean
                        .chars()
                        .take_while(|c| *c == ' ' || *c == '\t')
                        .count();
                    if line_indent < try_indent {
                        break;
                    }
                    if line_indent == try_indent && trimmed.starts_with("except") {
                        if trimmed.starts_with("except:")
                            || trimmed.contains("IndexError")
                            || trimmed.contains("LookupError")
                            || trimmed.contains("Exception")
                        {
                            self.try_guards.push(TryGuardSpan {
                                start: body_start,
                                end: body_end,
                            });
                            self.try_unpack_guards.push(TryGuardSpan {
                                start: body_start,
                                end: body_end,
                            });
                            break;
                        }
                        if trimmed.contains("ValueError") {
                            self.try_unpack_guards.push(TryGuardSpan {
                                start: body_start,
                                end: body_end,
                            });
                            break;
                        }
                    } else if line_indent == try_indent
                        && !trimmed.starts_with("else")
                        && !trimmed.starts_with("finally")
                    {
                        break;
                    }
                }
            }
        }

        // 2. JS/TS `try { ... } catch`
        for m in RE_JS_TRY.find_iter(source) {
            let brace_pos = m.end().saturating_sub(1);
            let (body_start, body_end) = Self::find_body_span(source, brace_pos, source.len());
            let after = source.get(body_end..).unwrap_or("").trim_start();
            if after.starts_with("catch") {
                self.try_guards.push(TryGuardSpan {
                    start: body_start,
                    end: body_end,
                });
            }
        }
    }

    /// Determines whether a guard body unconditionally exits the current control path
    /// (e.g. `return`, `raise`, `throw`, `continue`, `break`, `panic!`).
    /// Given the end offset `after_if` right after an `if (...) { ... }` block, if the next
    /// non-whitespace token is `else`, returns `(else_start, chain_end)` spanning the entire
    /// `else { ... }` or `else if ... { ... } [else ...]` chain.
    fn find_else_chain_span(source: &str, after_if: usize) -> Option<(usize, usize)> {
        let rest = source.get(after_if..)?;
        let trimmed = rest.trim_start();
        if !trimmed.starts_with("else") {
            return None;
        }
        let after_else_kw = &trimmed[4..];
        if after_else_kw
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return None;
        }
        let ws_len = rest.len() - trimmed.len();
        let else_start = after_if + ws_len + 4;
        let mut cursor = else_start;
        loop {
            let tail = source.get(cursor..)?;
            let tail_trim = tail.trim_start();
            let tail_ws = tail.len() - tail_trim.len();
            let pos = cursor + tail_ws;
            if tail_trim.starts_with('{') {
                let (_, end) = Self::find_body_span(source, pos, source.len());
                return Some((else_start, end));
            }
            if tail_trim.starts_with("if")
                && !tail_trim[2..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                let (_, end) = Self::find_control_body_span(source, pos, pos + 2);
                let next_tail = source.get(end..).unwrap_or("").trim_start();
                if next_tail.starts_with("else")
                    && !next_tail[4..]
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    let next_ws = source.get(end..).unwrap_or("").len() - next_tail.len();
                    cursor = end + next_ws + 4;
                    continue;
                }
                return Some((else_start, end));
            }
            return None;
        }
    }

    fn body_always_exits(body: &str) -> bool {
        let trimmed = body.trim();
        let inner = trimmed
            .strip_prefix('{')
            .and_then(|s| s.strip_suffix('}'))
            .unwrap_or(trimmed);
        inner.lines().any(|line| {
            let t = line.trim();
            t.starts_with("return")
                || t.starts_with("raise ")
                || t == "raise"
                || t.starts_with("throw ")
                || t.starts_with("continue")
                || t.starts_with("break")
                || t.starts_with("panic!(")
                || t.starts_with("unreachable!(")
        })
    }

    /// Finds the body span for a control statement (`if` / `while`) supporting both
    /// brace-delimited (`{ ... }`) and Python colon-indented (`: ...`) syntax.
    fn find_control_body_span(
        source: &str,
        header_start: usize,
        after_match: usize,
    ) -> (usize, usize) {
        let bytes = source.as_bytes();
        let len = bytes.len();
        let mut i = after_match;
        let mut body_start = after_match;
        let mut paren_depth = 0i32;

        while i < len {
            match bytes[i] {
                b'(' => paren_depth += 1,
                b')' => {
                    if paren_depth > 0 {
                        paren_depth -= 1;
                    } else {
                        // Closing `)` of the `if (...)` condition header itself; body starts after it.
                        body_start = i + 1;
                    }
                }
                b'{' if paren_depth == 0 => {
                    return Self::find_body_span(source, i, len);
                }
                b':' if paren_depth == 0 => {
                    // Check Python colon header (not `::` or type annotation followed by `{`)
                    let next_is_colon = i + 1 < len && bytes[i + 1] == b':';
                    if !next_is_colon {
                        return Self::find_py_body_span(source, header_start, i + 1);
                    }
                    i += 1;
                }
                b';' if paren_depth == 0 => {
                    // Single-statement braceless JS/TS body: `if (xs.length === 0) return null;`
                    return (body_start, i + 1);
                }
                b'\n' if paren_depth == 0 => {
                    // Single-line statement fallback
                    return Self::find_body_span(source, body_start, len);
                }
                _ => {}
            }
            i += 1;
        }
        (body_start, len)
    }

    /// Finds the span of a match arm body after `=>` or `:`.
    fn find_match_arm_span(
        source: &str,
        header_start: usize,
        after_arrow: usize,
    ) -> (usize, usize) {
        let bytes = source.as_bytes();
        let len = bytes.len();
        if source.get(..after_arrow).is_some_and(|s| s.ends_with(':')) {
            return Self::find_py_body_span(source, header_start, after_arrow);
        }
        let mut i = after_arrow;
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < len && bytes[i] == b'{' {
            return Self::find_body_span(source, i, len);
        }
        let start = i;
        let mut depth = 0i32;
        while i < len {
            match bytes[i] {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' => depth = (depth - 1).max(0),
                b'}' => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                }
                b',' if depth == 0 => {
                    i += 1;
                    break;
                }
                _ => {}
            }
            i += 1;
        }
        (start, i)
    }

    /// Finds the body span of a Python indentation-delimited block starting after `:`.
    fn find_py_body_span(source: &str, header_start: usize, after_colon: usize) -> (usize, usize) {
        let len = source.len();
        let line_start = source[..header_start]
            .rfind('\n')
            .map(|p| p + 1)
            .unwrap_or(0);
        let header_line_end = source[line_start..]
            .find('\n')
            .map(|p| line_start + p)
            .unwrap_or(len);
        let header_line = &source[line_start..header_line_end];
        let base_indent = header_line
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .count();

        // Check for single-line Python suite: `if xs: return xs[0]`
        let rest_of_line_end = source[after_colon..]
            .find('\n')
            .map(|p| after_colon + p)
            .unwrap_or(len);
        let same_line = source[after_colon..rest_of_line_end].trim();
        if !same_line.is_empty() && !same_line.starts_with('#') {
            return (after_colon, rest_of_line_end);
        }

        // Multi-line indented suite
        let body_start = if rest_of_line_end < len {
            rest_of_line_end + 1
        } else {
            len
        };
        let mut offset = body_start;
        let mut last_body_end = body_start;

        for line in source[body_start..].split('\n') {
            let line_end = (offset + line.len()).min(len);
            let clean = line.trim_end_matches('\r');
            let trimmed = clean.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                offset = (line_end + 1).min(len);
                continue;
            }
            let indent = clean
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .count();
            if indent <= base_indent {
                return (body_start, offset);
            }
            last_body_end = (line_end + 1).min(len);
            offset = last_body_end;
        }

        (body_start, last_body_end.max(body_start))
    }

    /// Finds the end of the enclosing brace block (Rust/JS/TS) or indentation block (Python)
    /// containing `offset`.
    /// Like `find_enclosing_scope_end`, but for Python indentation-based blocks anchors
    /// the enclosing block indentation to the guard statement at `guard_start` so an early
    /// return inside a nested `if flag:` block never leaks into the outer function body.
    fn find_enclosing_scope_end_from(source: &str, guard_start: usize, offset: usize) -> usize {
        let len = source.len();
        let pos = offset.min(len);
        let bytes = source.as_bytes();

        let mut saw_brace_syntax = source.contains('{') || source.contains('}');
        if saw_brace_syntax {
            let mut open_before = 0i32;
            let mut k = 0;
            while k < pos {
                match bytes[k] {
                    b'{' => open_before += 1,
                    b'}' => open_before = (open_before - 1).max(0),
                    _ => {}
                }
                k += 1;
            }
            if open_before == 0 {
                saw_brace_syntax = false;
            }
        }
        if saw_brace_syntax {
            return Self::find_enclosing_scope_end(source, offset);
        }

        let gpos = guard_start.min(len);
        let guard_line_start = source[..gpos].rfind('\n').map(|p| p + 1).unwrap_or(0);
        let guard_line_end = source[guard_line_start..]
            .find('\n')
            .map(|p| guard_line_start + p)
            .unwrap_or(len);
        let guard_indent = source[guard_line_start..guard_line_end]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .count();

        let mut scan_start = pos;
        let mut cur = scan_start;
        if scan_start < len && scan_start > 0 && bytes[scan_start - 1] != b'\n' {
            if let Some(nl) = source[scan_start..].find('\n') {
                scan_start = (scan_start + nl + 1).min(len);
                cur = scan_start;
            } else {
                return len;
            }
        }
        for line in source[scan_start..].split('\n') {
            let clean = line.trim_end_matches('\r');
            let trimmed = clean.trim();
            if !trimmed.is_empty() && !trimmed.starts_with('#') {
                let indent = clean
                    .chars()
                    .take_while(|c| *c == ' ' || *c == '\t')
                    .count();
                if indent < guard_indent {
                    return cur;
                }
            }
            cur = (cur + line.len() + 1).min(len);
        }
        len
    }

    fn find_enclosing_scope_end(source: &str, offset: usize) -> usize {
        let bytes = source.as_bytes();
        let len = bytes.len();
        let pos = offset.min(len);

        // If inside a `{ ... }` block, scan forward to the matching `}`
        let mut depth = 0i32;
        let mut i = pos;
        let mut saw_brace_syntax = source.contains('{');
        if saw_brace_syntax {
            // Check whether there is an unmatched `{` before `pos`
            let mut open_before = 0i32;
            let mut k = 0;
            while k < pos {
                match bytes[k] {
                    b'{' => open_before += 1,
                    b'}' => open_before = (open_before - 1).max(0),
                    _ => {}
                }
                k += 1;
            }
            if open_before == 0 {
                saw_brace_syntax = false;
            }
        }

        if saw_brace_syntax {
            while i < len {
                match bytes[i] {
                    b'{' => depth += 1,
                    b'}' => {
                        if depth == 0 {
                            return i;
                        }
                        depth -= 1;
                    }
                    b'"' | b'\'' | b'`' => {
                        let q = bytes[i];
                        i += 1;
                        while i < len && bytes[i] != q {
                            if bytes[i] == b'\\' {
                                i += 1;
                            }
                            i += 1;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            return len;
        }

        // Indentation-based scope (Python): determine the indentation of the active block
        // from the full current line (skipping blank/comment lines if `pos` is at a line boundary),
        // then scan forward until a non-empty, non-comment line has strictly smaller indentation.
        let mut line_start = source[..pos].rfind('\n').map(|p| p + 1).unwrap_or(0);
        if pos == line_start {
            // Advance past any blank or comment-only lines immediately following an early-exit block
            while line_start < len {
                let next_nl = source[line_start..]
                    .find('\n')
                    .map(|p| line_start + p)
                    .unwrap_or(len);
                let trimmed = source[line_start..next_nl].trim();
                if !trimmed.is_empty() && !trimmed.starts_with('#') {
                    break;
                }
                line_start = (next_nl + 1).min(len);
            }
        }
        if line_start >= len {
            return len;
        }
        let cur_line_end = source[line_start..]
            .find('\n')
            .map(|p| line_start + p)
            .unwrap_or(len);
        let cur_indent = source[line_start..cur_line_end]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .count();
        if cur_indent == 0 {
            return len;
        }
        let scan_start = (cur_line_end + 1).min(len);
        let mut cur = scan_start;
        for line in source[scan_start..].split('\n') {
            let clean = line.trim_end_matches('\r');
            let trimmed = clean.trim();
            if !trimmed.is_empty() && !trimmed.starts_with('#') {
                let indent = clean
                    .chars()
                    .take_while(|c| *c == ' ' || *c == '\t')
                    .count();
                if indent < cur_indent {
                    return cur;
                }
            }
            cur = (cur + line.len() + 1).min(len);
        }
        len
    }

    /// Finds the start and end byte offsets of a loop body starting after the loop header.
    fn find_body_span(source: &str, after_header: usize, len: usize) -> (usize, usize) {
        let bytes = source.as_bytes();
        let mut i = after_header;

        // Skip whitespace
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }

        if i >= len {
            return (after_header, len);
        }

        // If block body with '{'
        if bytes[i] == b'{' {
            let body_start = i;
            let mut depth = 0;
            while i < len {
                match bytes[i] {
                    b'{' => depth += 1,
                    b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            return (body_start, i + 1);
                        }
                    }
                    b'"' | b'\'' | b'`' => {
                        let quote = bytes[i];
                        i += 1;
                        while i < len && bytes[i] != quote {
                            if bytes[i] == b'\\' {
                                i += 1;
                            }
                            i += 1;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            return (body_start, len);
        }

        // Single statement body: scan until ';' or newline
        let body_start = i;
        while i < len && bytes[i] != b';' && bytes[i] != b'\n' {
            i += 1;
        }
        if i < len && bytes[i] == b';' {
            i += 1;
        }
        (body_start, i)
    }

    /// Returns true if `<target>[<index>]` at byte offset `offset` is provably within bounds
    /// via any enclosing loop invariant, conditional/early-return guard, match guard,
    /// known-size construction, or `try/except IndexError` guard.
    /// Returns `true` if a mutating/shrinking operation on `target` occurs in `source`
    /// between `guard_start` and `access_offset` (e.g. `xs.clear()`, `xs.pop()`, `xs.length = 0`),
    /// which invalidates a prior non-empty or length guard.
    fn has_shrinking_mutation(
        source: &str,
        target: &str,
        guard_start: usize,
        access_offset: usize,
    ) -> bool {
        if guard_start >= access_offset || access_offset > source.len() {
            return false;
        }
        let mut s = guard_start;
        while s < access_offset && !source.is_char_boundary(s) {
            s += 1;
        }
        let mut e = access_offset;
        while e > s && !source.is_char_boundary(e) {
            e -= 1;
        }
        let between = &source[s..e];
        if !between.contains(target) {
            return false;
        }
        let patterns = [
            format!("{}.clear(", target),
            format!("{}.pop(", target),
            format!("{}.truncate(", target),
            format!("{}.drain(", target),
            format!("{}.splice(", target),
            format!("{}.shift(", target),
            format!("{}.length = 0", target),
            format!("{}.length=0", target),
            format!("{}.length -=", target),
            format!("{}.length-=", target),
            format!("del {}[", target),
            format!("{}[:] =", target),
            format!("{}[:]=", target),
            format!("{}.remove(", target),
            format!("{}.swap_remove(", target),
            format!("{}.retain(", target),
            format!("{}.split_off(", target),
            format!("{}.resize(", target),
            format!("{} = []", target),
            format!("{} = vec![]", target),
            format!("{} = Vec::new()", target),
        ];
        if patterns.iter().any(|pat| between.contains(pat.as_str())) {
            return true;
        }
        // JS array length reassignment (`xs.length = n`, `xs.length = expr`, excluding `==`/`===`)
        let len_prop = format!("{}.length", target);
        let mut search_pos = 0;
        while let Some(rel) = between[search_pos..].find(len_prop.as_str()) {
            let abs = search_pos + rel;
            let prev_ok = abs == 0
                || !between.as_bytes()[abs - 1].is_ascii_alphanumeric()
                    && between.as_bytes()[abs - 1] != b'_';
            let after = &between[abs + len_prop.len()..];
            let trimmed = after.trim_start();
            if prev_ok && trimmed.starts_with('=') && !trimmed.starts_with("==") {
                return true;
            }
            search_pos = abs + len_prop.len();
        }
        // Hunt Round 12: Rust `mem::swap(&mut target, ...)` / tuple & destructuring rebind `(xs, ys) = ...` / `[xs, ys] = ...` / `xs, ys = ...`
        if between.contains("mem::swap(") {
            let swap_pat = format!("&mut {}", target);
            if between
                .lines()
                .any(|l| l.contains("mem::swap(") && l.contains(swap_pat.as_str()))
            {
                return true;
            }
        }
        Self::has_destructuring_rebind(between, target)
    }

    /// Returns `true` if `var` is rebound via tuple or array destructuring in `between`,
    /// e.g. `xs, ys = ys, xs`, `[xs, ys] = [ys, xs]`, `(xs, ys) = (ys, xs)`, `let (i, _) = (999, 0)`.
    fn has_destructuring_rebind(between: &str, var: &str) -> bool {
        if var.is_empty() || !between.contains(var) || !between.contains('=') {
            return false;
        }
        for stmt in between.split([';', '\n', '{', '}']) {
            let t = stmt.trim();
            if !t.contains(var) || !t.contains('=') {
                continue;
            }
            if let Some(eq_idx) = t.find('=') {
                let after_eq = &t[eq_idx + 1..];
                if after_eq.starts_with('=') || after_eq.starts_with('>') {
                    continue;
                }
                let lhs_raw = t[..eq_idx].trim();
                let lhs = lhs_raw
                    .trim_start_matches("let mut ")
                    .trim_start_matches("let ")
                    .trim_start_matches("const ")
                    .trim_start_matches("var ")
                    .trim();
                let is_tuple_or_array_lhs = (lhs.contains(',') && !lhs.contains('('))
                    || (lhs.starts_with('(') && lhs.ends_with(')') && lhs.contains(','))
                    || (lhs.starts_with('[') && lhs.ends_with(']'));
                if is_tuple_or_array_lhs {
                    let inner =
                        lhs.trim_matches(|c: char| c == '(' || c == ')' || c == '[' || c == ']');
                    let matched = inner.split(',').any(|part| {
                        let p = part
                            .trim()
                            .trim_start_matches("let mut ")
                            .trim_start_matches("let ")
                            .trim_start_matches("const ")
                            .trim_start_matches("var ")
                            .trim_start_matches("mut ")
                            .trim();
                        p == var
                    });
                    if matched {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Returns `true` if `var` is reassigned or shadowed (`xs = ys`, `let xs = ys`, `let mut xs = ys`,
    /// `const xs = ys`, `var xs = ys`) in `between` to an expression whose root identifier is NOT in `allowed_rhs`.
    fn has_reassignment_or_shadow_for_var(between: &str, var: &str, allowed_rhs: &[&str]) -> bool {
        Self::has_reassignment_or_shadow_for_var_ex(between, var, allowed_rhs, false)
    }

    fn has_reassignment_or_shadow_for_var_ex(
        between: &str,
        var: &str,
        allowed_rhs: &[&str],
        allow_field_lhs: bool,
    ) -> bool {
        if var.is_empty() || !between.contains(var) {
            return false;
        }
        let bytes = between.as_bytes();
        let vlen = var.len();
        let mut pos = 0;
        while let Some(rel) = between[pos..].find(var) {
            let abs = pos + rel;
            pos = abs + vlen;
            let mut is_field_assign = false;
            if abs > 0 {
                let prev = bytes[abs - 1];
                if prev == b'.' {
                    if allow_field_lhs {
                        is_field_assign = true;
                    } else {
                        continue;
                    }
                } else if prev.is_ascii_alphanumeric() || prev == b'_' || prev == b'$' {
                    continue;
                }
                if prev == b':' && abs >= 2 && bytes[abs - 2] == b':' {
                    continue;
                }
            }
            let end = abs + vlen;
            if end < bytes.len() {
                let next = bytes[end];
                if next.is_ascii_alphanumeric() || next == b'_' || next == b'$' {
                    continue;
                }
            }
            let before = &between[..abs];
            let before_trim = before.trim_end_matches([' ', '\t']);
            let is_decl_kw = before_trim.ends_with("let mut")
                || before_trim.ends_with("let")
                || before_trim.ends_with("const")
                || before_trim.ends_with("var");
            let is_stmt_start = before_trim.is_empty()
                || before_trim.ends_with('\n')
                || before_trim.ends_with(';')
                || before_trim.ends_with('{')
                || before_trim.ends_with('}')
                || before_trim.ends_with(':');
            let decl_kw_boundary_ok = if is_decl_kw {
                let kw_len = if before_trim.ends_with("let mut") {
                    7
                } else if before_trim.ends_with("const") {
                    5
                } else {
                    3
                };
                let kw_start = before_trim.len().saturating_sub(kw_len);
                kw_start == 0
                    || !before_trim.as_bytes()[kw_start - 1].is_ascii_alphanumeric()
                        && before_trim.as_bytes()[kw_start - 1] != b'_'
            } else {
                false
            };
            // Python walrus operator `(xs := ys)` can appear after `(` or whitespace inside expressions
            let after_raw = between[end..].trim_start_matches([' ', '\t']);
            if let Some(rhs_raw) = after_raw.strip_prefix(":=") {
                let rhs_stmt = rhs_raw
                    .split([')', ';', '\n', ':'])
                    .next()
                    .unwrap_or("")
                    .trim();
                if !allowed_rhs.contains(&rhs_stmt) {
                    return true;
                }
                continue;
            }
            if !is_field_assign && !is_stmt_start && !decl_kw_boundary_ok {
                continue;
            }
            let mut after = after_raw;
            if after.starts_with(':') && !after.starts_with("::") {
                if let Some(eq_idx) = after.find('=') {
                    let type_part = &after[1..eq_idx];
                    if !type_part.contains(';')
                        && !type_part.contains('\n')
                        && !type_part.contains('{')
                    {
                        after = &after[eq_idx..];
                    } else {
                        continue;
                    }
                } else {
                    continue;
                }
            }
            if !after.starts_with('=') || after.starts_with("==") || after.starts_with("=>") {
                continue;
            }
            let rhs_raw = &after[1..];
            let rhs_stmt = rhs_raw.split([';', '\n', '}']).next().unwrap_or("").trim();
            let rhs_clean = rhs_stmt
                .trim_start_matches("&mut ")
                .trim_start_matches('&')
                .trim()
                .trim_end_matches(".clone()")
                .trim_end_matches(".to_vec()")
                .trim();
            if !allowed_rhs.contains(&rhs_clean) {
                return true;
            }
        }
        false
    }

    fn extract_simple_aliases(&mut self, source: &str) {
        const SKIP_RHS: &[&str] = &[
            "true",
            "false",
            "null",
            "None",
            "undefined",
            "self",
            "this",
            "return",
            "mut",
        ];
        let is_brace_lang = source.contains('{') || source.contains('}');
        let mut pairs: Vec<(String, String)> = Vec::new();
        let mut lhs_counts: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();

        for cap in RE_SIMPLE_ALIAS.captures_iter(source) {
            if let (Some(lhs_m), Some(rhs_m)) = (cap.get(1), cap.get(2)) {
                let lhs = lhs_m.as_str();
                let rhs = rhs_m.as_str();
                if lhs != rhs && !SKIP_RHS.contains(&rhs) && !SKIP_RHS.contains(&lhs) {
                    *lhs_counts.entry(lhs.to_string()).or_insert(0) += 1;
                    pairs.push((lhs.to_string(), rhs.to_string()));
                }
            }
        }
        if !is_brace_lang {
            for cap in RE_PY_SIMPLE_ALIAS.captures_iter(source) {
                if let (Some(lhs_m), Some(rhs_m)) = (cap.get(1), cap.get(2)) {
                    let lhs = lhs_m.as_str();
                    let rhs = rhs_m.as_str();
                    if lhs != rhs && !SKIP_RHS.contains(&rhs) && !SKIP_RHS.contains(&lhs) {
                        *lhs_counts.entry(lhs.to_string()).or_insert(0) += 1;
                        pairs.push((lhs.to_string(), rhs.to_string()));
                    }
                }
            }
        }
        for (lhs, rhs) in pairs {
            // Only true single-assignment aliases (skip variables reassigned to multiple targets)
            if lhs_counts.get(&lhs).copied().unwrap_or(0) > 1 {
                continue;
            }
            let entry_r = self.aliases.entry(rhs.clone()).or_default();
            if !entry_r.iter().any(|a| a == &lhs) {
                entry_r.push(lhs.clone());
            }
            let entry_l = self.aliases.entry(lhs).or_default();
            if !entry_l.iter().any(|a| a == &rhs) {
                entry_l.push(rhs);
            }
        }
    }

    fn collect_alias_group(&self, start: &str) -> Vec<String> {
        let mut visited = vec![start.to_string()];
        let mut cursor = 0usize;
        while cursor < visited.len() && visited.len() < 16 {
            let cur = visited[cursor].clone();
            cursor += 1;
            if let Some(neighbors) = self.aliases.get(&cur) {
                for n in neighbors {
                    if !visited.iter().any(|v| v == n) {
                        visited.push(n.clone());
                    }
                }
            }
        }
        visited
    }

    fn matches_target_or_alias(&self, guard_target: &str, access_target: &str) -> bool {
        if guard_target == access_target {
            return true;
        }
        self.collect_alias_group(access_target)
            .iter()
            .any(|a| a == guard_target)
    }

    fn has_shrinking_mutation_with_aliases(
        &self,
        source: &str,
        target: &str,
        guard_start: usize,
        access_offset: usize,
    ) -> bool {
        self.has_guard_invalidation(source, target, target, guard_start, access_offset)
    }

    fn has_guard_invalidation(
        &self,
        source: &str,
        guard_target: &str,
        access_target: &str,
        guard_start: usize,
        access_offset: usize,
    ) -> bool {
        if guard_start >= access_offset || access_offset > source.len() {
            return false;
        }
        let mut s = guard_start;
        while s < access_offset && !source.is_char_boundary(s) {
            s += 1;
        }
        let mut e = access_offset;
        while e > s && !source.is_char_boundary(e) {
            e -= 1;
        }
        let between = &source[s..e];

        for name in self.collect_alias_group(access_target) {
            if Self::has_shrinking_mutation(source, &name, guard_start, access_offset) {
                return true;
            }
        }
        // Check if the guard itself was on a struct field (`.guard_target`)
        let g_line_start = source[..s].rfind('\n').map(|p| p + 1).unwrap_or(0);
        let guard_line_prefix = &source[g_line_start..s];
        let guard_is_field = guard_line_prefix.contains(&format!(".{}", guard_target));

        if Self::has_reassignment_or_shadow_for_var_ex(
            between,
            guard_target,
            &[guard_target],
            guard_is_field,
        ) {
            return true;
        }
        if access_target != guard_target {
            let group = self.collect_alias_group(guard_target);
            let allowed: Vec<&str> = group.iter().map(|s| s.as_str()).collect();
            if Self::has_reassignment_or_shadow_for_var_ex(
                between,
                access_target,
                &allowed,
                guard_is_field,
            ) {
                return true;
            }
        }
        false
    }

    fn has_index_compound_mutation(between: &str, index: &str) -> bool {
        if index.is_empty() || !between.contains(index) {
            return false;
        }
        let bytes = between.as_bytes();
        let vlen = index.len();
        let mut pos = 0usize;
        while let Some(rel) = between[pos..].find(index) {
            let abs = pos + rel;
            pos = abs + vlen;
            if abs > 0 {
                let prev = bytes[abs - 1];
                if prev.is_ascii_alphanumeric() || prev == b'_' || prev == b'$' || prev == b'.' {
                    continue;
                }
                if prev == b':' && abs >= 2 && bytes[abs - 2] == b':' {
                    continue;
                }
            }
            let end = abs + vlen;
            if end < bytes.len() {
                let next = bytes[end];
                if next.is_ascii_alphanumeric() || next == b'_' || next == b'$' {
                    continue;
                }
            }
            let before_trim = between[..abs].trim_end_matches([' ', '\t']);
            let after_trim = between[end..].trim_start_matches([' ', '\t']);
            let is_inc_dec = before_trim.ends_with("++")
                || before_trim.ends_with("--")
                || after_trim.starts_with("++")
                || after_trim.starts_with("--");
            let is_stmt = before_trim.is_empty()
                || before_trim.ends_with('\n')
                || before_trim.ends_with(';')
                || before_trim.ends_with('{')
                || before_trim.ends_with('}')
                || before_trim.ends_with(':');
            let is_compound = is_stmt
                && (after_trim.starts_with("+=")
                    || after_trim.starts_with("-=")
                    || after_trim.starts_with("*=")
                    || after_trim.starts_with("/=")
                    || after_trim.starts_with("%=")
                    || after_trim.starts_with("&=")
                    || after_trim.starts_with("|=")
                    || after_trim.starts_with("^=")
                    || after_trim.starts_with("<<=")
                    || after_trim.starts_with(">>="));
            if !is_inc_dec && !is_compound {
                continue;
            }
            // Skip mutations confined to a closed early-exit sub-block (`if cond { i += 1; continue; }`)
            // that cannot fall through to the indexed access.
            let mut depth = 0i32;
            for &b in &bytes[..abs] {
                if b == b'{' {
                    depth += 1;
                } else if b == b'}' && depth > 0 {
                    depth -= 1;
                }
            }
            if depth > 0 {
                let mut d = depth;
                let mut close_pos = None;
                for (k, &b) in bytes[end..].iter().enumerate() {
                    if b == b'{' {
                        d += 1;
                    } else if b == b'}' {
                        d -= 1;
                        if d == depth - 1 {
                            close_pos = Some(end + k);
                            break;
                        }
                    }
                }
                if let Some(cp) = close_pos {
                    let tail = between[end..cp].trim();
                    let last_stmt = tail
                        .rsplit([';', '\n'])
                        .find(|s| !s.trim().is_empty())
                        .unwrap_or("")
                        .trim();
                    if last_stmt == "continue"
                        || last_stmt == "break"
                        || last_stmt.starts_with("return")
                        || last_stmt.starts_with("break ")
                        || last_stmt.starts_with("continue ")
                    {
                        continue;
                    }
                }
            }
            return true;
        }
        false
    }

    fn has_index_reassignment(
        source: &str,
        index: &str,
        guard_start: usize,
        access_offset: usize,
    ) -> bool {
        if index.is_empty()
            || index
                .bytes()
                .next()
                .is_none_or(|b| b.is_ascii_digit() || b == b'-')
            || guard_start >= access_offset
            || access_offset > source.len()
        {
            return false;
        }
        let mut s = guard_start;
        while s < access_offset && !source.is_char_boundary(s) {
            s += 1;
        }
        let mut e = access_offset;
        while e > s && !source.is_char_boundary(e) {
            e -= 1;
        }
        let between = &source[s..e];
        Self::has_reassignment_or_shadow_for_var(between, index, &[index])
            || Self::has_index_compound_mutation(between, index)
            || Self::has_destructuring_rebind(between, index)
    }

    /// Returns `true` if `s` contains `||` at parenthesis depth 0 (ignoring `||` nested inside `(...)`).
    fn has_top_level_or(s: &str) -> bool {
        let bytes = s.as_bytes();
        let mut depth = 0i32;
        let mut i = 0;
        while i + 1 < bytes.len() {
            match bytes[i] {
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth = (depth - 1).max(0),
                b'|' if depth == 0 && bytes[i + 1] == b'|' => return true,
                _ => {}
            }
            i += 1;
        }
        false
    }

    /// Source-aware variant of `is_index_provably_within_bounds` that rejects guards
    /// invalidated by a shrinking mutation (`clear`/`pop`/`truncate`/`length = 0`/etc.)
    /// on `target` or any single-assignment alias between the guard and the indexed access.
    pub fn is_index_provably_within_bounds_in_source(
        &self,
        source: &str,
        target: &str,
        index: &str,
        offset: usize,
    ) -> bool {
        if self
            .try_guards
            .iter()
            .any(|g| offset >= g.start && offset <= g.end)
        {
            return true;
        }

        if self.invariants.iter().any(|inv| {
            offset >= inv.body_start
                && offset <= inv.body_end
                && self.matches_target_or_alias(&inv.target, target)
                && inv.induction_var == index
                && !self.has_guard_invalidation(source, &inv.target, target, inv.body_start, offset)
                && !Self::has_index_reassignment(source, index, inv.body_start, offset)
        }) {
            return true;
        }

        if self.index_guards.iter().any(|g| {
            offset >= g.start
                && offset <= g.end
                && self.matches_target_or_alias(&g.target, target)
                && g.index_var == index
                && !self.has_guard_invalidation(source, &g.target, target, g.start, offset)
                && !Self::has_index_reassignment(source, index, g.start, offset)
        }) {
            return true;
        }

        // Constant-bounded loop (`for i in 0..K`) indexing a known-size array with `min_len >= K`
        if let Some((_, upper_k, loop_start, _)) = self
            .const_for_bounds
            .iter()
            .find(|(var, _, s, e)| var == index && offset >= *s && offset <= *e)
        {
            if self.min_len_guards.iter().any(|g| {
                offset >= g.start
                    && offset <= g.end
                    && self.matches_target_or_alias(&g.target, target)
                    && g.min_len >= *upper_k
                    && !self.has_guard_invalidation(
                        source,
                        &g.target,
                        target,
                        g.start.min(*loop_start),
                        offset,
                    )
            }) {
                return true;
            }
        }

        // Bitmask-bounded index (`let idx = (... & 0xFF) as usize;`) indexing a known-size array with `min_len > mask`
        if let Some((_, mask_max, bind_start, _)) = self
            .bitmask_upper_bounds
            .iter()
            .rev()
            .find(|(var, _, s, e)| var == index && offset >= *s && offset <= *e)
        {
            if self.min_len_guards.iter().any(|g| {
                offset >= g.start
                    && offset <= g.end
                    && self.matches_target_or_alias(&g.target, target)
                    && g.min_len > *mask_max
                    && !self.has_guard_invalidation(
                        source,
                        &g.target,
                        target,
                        g.start.min(*bind_start),
                        offset,
                    )
            }) {
                return true;
            }
        }

        if let Ok(const_idx) = index.parse::<isize>() {
            let required_min_len = if const_idx >= 0 {
                (const_idx as usize).saturating_add(1)
            } else {
                const_idx.unsigned_abs()
            };
            if self.min_len_guards.iter().any(|g| {
                offset >= g.start
                    && offset <= g.end
                    && self.matches_target_or_alias(&g.target, target)
                    && g.min_len >= required_min_len
                    && !self.has_guard_invalidation(source, &g.target, target, g.start, offset)
            }) {
                return true;
            }
        }

        false
    }

    pub fn is_index_provably_within_bounds(
        &self,
        target: &str,
        index: &str,
        offset: usize,
    ) -> bool {
        // 1. Try/except IndexError or try/catch guard
        if self
            .try_guards
            .iter()
            .any(|g| offset >= g.start && offset <= g.end)
        {
            return true;
        }

        // 2. Enclosing loop invariants (checks ALL enclosing loops, fixing nested loop lookup!)
        if self.invariants.iter().any(|inv| {
            offset >= inv.body_start
                && offset <= inv.body_end
                && inv.target == target
                && inv.induction_var == index
        }) {
            return true;
        }

        // 3. Explicit dynamic index guards (`if i < target.len()`, `assert!(i < target.len())`, match guards)
        if self.index_guards.iter().any(|g| {
            offset >= g.start && offset <= g.end && g.target == target && g.index_var == index
        }) {
            return true;
        }

        // 4. Constant integer index (including Python negative index `-1`, `-k`)
        if let Ok(const_idx) = index.parse::<isize>() {
            let required_min_len = if const_idx >= 0 {
                (const_idx as usize).saturating_add(1)
            } else {
                const_idx.unsigned_abs()
            };
            if self.min_len_guards.iter().any(|g| {
                offset >= g.start
                    && offset <= g.end
                    && g.target == target
                    && g.min_len >= required_min_len
            }) {
                return true;
            }
        }

        false
    }

    /// Precomputes byte ranges of closed `/* ... */` block comments (nested in Rust),
    /// closed Rust raw strings (`r#"..."#` / `br#"..."#`), and Python triple-quoted strings
    /// in a single O(N) scan. Properly skips `//` comments, char literals, and `"..."` strings
    /// so `/*` inside a string never opens a comment and unterminated `/*` never masks EOF.
    fn compute_multiline_ignored_spans(source: &str) -> Vec<(usize, usize)> {
        let mut spans = Vec::new();
        let is_rust = crate::guard::AstGuard::is_rust_source(source);
        let bytes = source.as_bytes();
        let len = bytes.len();
        let mut i = 0;

        while i < len {
            // 1. Line comment `//`
            if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                i += 2;
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            // 2. Python line comment `#` (non-Rust)
            if !is_rust && bytes[i] == b'#' {
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            // 3. Block comment `/* ... */` (nested in Rust; unterminated does NOT push a span)
            if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                let start = i;
                let mut k = i + 2;
                let mut depth = 1usize;
                while k + 1 < len && depth > 0 {
                    if is_rust && bytes[k] == b'/' && bytes[k + 1] == b'*' {
                        depth += 1;
                        k += 2;
                    } else if bytes[k] == b'*' && bytes[k + 1] == b'/' {
                        depth -= 1;
                        k += 2;
                    } else {
                        k += 1;
                    }
                }
                if depth == 0 {
                    spans.push((start, k));
                    i = k;
                    continue;
                } else {
                    break;
                }
            }
            // 4. Rust raw string `r#"..."#` / `br#"..."#`
            let is_raw_start = bytes[i] == b'r'
                && i + 1 < len
                && bytes[i + 1] == b'#'
                && (i == 0
                    || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_')
                    || (bytes[i - 1] == b'b'
                        && (i == 1
                            || !(bytes[i - 2].is_ascii_alphanumeric() || bytes[i - 2] == b'_'))));
            if is_raw_start {
                let start = i;
                let mut j = i + 1;
                let mut hashes = 0usize;
                while j < len && bytes[j] == b'#' {
                    hashes += 1;
                    j += 1;
                }
                if j < len && bytes[j] == b'"' {
                    let mut k = j + 1;
                    let mut closed_end: Option<usize> = None;
                    while k < len {
                        if bytes[k] == b'"'
                            && k + 1 + hashes <= len
                            && bytes[k + 1..k + 1 + hashes].iter().all(|&b| b == b'#')
                        {
                            closed_end = Some(k + 1 + hashes);
                            break;
                        }
                        k += 1;
                    }
                    if let Some(end) = closed_end {
                        spans.push((start, end));
                        i = end;
                        continue;
                    } else {
                        break;
                    }
                }
            }
            // 5. Python triple-quoted `"""..."""`
            if i + 2 < len && bytes[i] == b'"' && bytes[i + 1] == b'"' && bytes[i + 2] == b'"' {
                let start = i;
                i += 3;
                while i + 2 < len
                    && !(bytes[i] == b'"' && bytes[i + 1] == b'"' && bytes[i + 2] == b'"')
                {
                    if bytes[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    i += 1;
                }
                if i + 2 < len {
                    i += 3;
                    spans.push((start, i));
                    continue;
                } else {
                    break;
                }
            }
            // 6. Python triple-quoted single quotes
            if i + 2 < len && bytes[i] == b'\'' && bytes[i + 1] == b'\'' && bytes[i + 2] == b'\'' {
                let start = i;
                i += 3;
                while i + 2 < len
                    && !(bytes[i] == b'\'' && bytes[i + 1] == b'\'' && bytes[i + 2] == b'\'')
                {
                    if bytes[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    i += 1;
                }
                if i + 2 < len {
                    i += 3;
                    spans.push((start, i));
                    continue;
                } else {
                    break;
                }
            }
            // 7. Rust char literal (`'"'`) so it does not open a double-quoted string
            if is_rust && bytes[i] == b'\'' {
                if i + 2 < len
                    && bytes[i + 1] != b'\\'
                    && bytes[i + 1] != b'\''
                    && bytes[i + 2] == b'\''
                {
                    i += 3;
                    continue;
                }
                if i + 3 < len && bytes[i + 1] == b'\\' {
                    let mut k = i + 2;
                    if k < len {
                        k += 1;
                    }
                    while k < len && k <= i + 12 && bytes[k] != b'\'' && bytes[k] != b'\n' {
                        k += 1;
                    }
                    if k < len && bytes[k] == b'\'' {
                        i = k + 1;
                        continue;
                    }
                }
                i += 1;
                continue;
            }
            // 8. Standard / byte string `"..."` (so `"/*"` never starts a block comment)
            if bytes[i] == b'"' {
                i += 1;
                while i < len {
                    if bytes[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if bytes[i] == b'"' {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                continue;
            }
            i += 1;
        }
        spans
    }

    fn is_inside_multiline_ignored(&self, offset: usize) -> bool {
        self.multiline_ignored_spans
            .iter()
            .any(|&(s, e)| offset >= s && offset < e)
    }

    fn is_python_source(source: &str) -> bool {
        if crate::guard::AstGuard::is_rust_source(source) {
            return false;
        }
        if source.contains("function ")
            || source.contains("const ")
            || source.contains("let ")
            || source.contains("var ")
            || source.contains("=>")
        {
            return false;
        }
        source.contains("def ")
            || source.contains("elif ")
            || source.contains("except ")
            || source.contains("except:")
            || source.contains("import ")
            || source.contains(
                ":
",
            )
            || source.contains(": ")
    }

    /// Full pass checking array indexing in `source`. Returns violation detail if any access is out of bounds.
    pub fn check_array_bounds(source: &str) -> Option<String> {
        let source = crate::guard::AstGuard::strip_cfg_test_module(source);
        let is_rust = crate::guard::AstGuard::is_rust_source(source);
        let is_python = !is_rust && Self::is_python_source(source);
        let has_idx = source.contains('[');
        let has_py_star = is_python && source.contains('*') && source.contains('=');
        let has_py_tuple = is_python && source.contains(',') && source.contains('=');
        let has_py_pop = is_python && source.contains(".pop(");
        let has_js_opt_chain = !is_rust && !is_python && source.contains("?.[");
        let has_split_at = source.contains("split_at");
        if !has_idx && !has_py_star && !has_py_tuple && !has_py_pop && !has_split_at {
            return None;
        }
        let mut matches = RE_ARRAY_INDEX.find_iter(source).peekable();
        let has_offset_idx = has_idx && source.contains('+');
        let has_slice_range = has_idx && source.contains("..");
        let has_destructure = !is_rust
            && ((has_idx && source.contains('=') && RE_JS_DESTRUCTURE.is_match(source))
                || (has_py_star && RE_PY_STAR_DESTRUCTURE.is_match(source))
                || (has_py_tuple && RE_PY_TUPLE_DESTRUCTURE.is_match(source)));
        if matches.peek().is_none()
            && !has_destructure
            && !has_split_at
            && !has_offset_idx
            && !has_slice_range
            && !has_py_pop
            && !has_js_opt_chain
        {
            return None;
        }
        let tracker = Self::analyze(source);

        for m in matches {
            let before = &source[..m.start()];

            // Skip comments (Rust/JS/TS `//`, `*`, and Python `#`)
            let last_nl = before.rfind('\n').map(|p| p + 1).unwrap_or(0);
            let line = &before[last_nl..];
            let line_prefix = line.trim_start();
            if line_prefix.starts_with("//")
                || line_prefix.starts_with('*')
                || line_prefix.starts_with('#')
            {
                continue;
            }

            // Skip inline comments on the same line (e.g. `x = 1  # arr[0]`)
            let is_rust = crate::guard::AstGuard::is_rust_source(source);
            if crate::guard::AstGuard::is_in_string_or_comment_prefix(line, is_rust) {
                continue;
            }
            if line.contains("//") || line.contains(" #") {
                continue;
            }

            // Skip Rust lifetime slice types: `&'a [i32]`, `&'static [u8]` (match starts right after `'`)
            if m.start() > 0 && source.as_bytes()[m.start() - 1] == b'\'' {
                continue;
            }

            // Skip test-annotated items (attribute-only, immune to comment smuggling)
            if before
                .lines()
                .any(|l| l.trim_start().starts_with("#[test]"))
            {
                continue;
            }

            // Skip multiline comments and Python docstrings
            if tracker.is_inside_multiline_ignored(m.start()) {
                continue;
            }

            // Parse target and index
            let full_match = m.as_str();
            let open_bracket = match full_match.find('[') {
                Some(idx) => idx,
                None => continue,
            };
            let close_bracket = match full_match.find(']') {
                Some(idx) => idx,
                None => continue,
            };

            let target = full_match[..open_bracket].trim();
            let index = full_match[open_bracket + 1..close_bracket].trim();

            // Skip Python/TS generic type annotations (`list[int]`, `Optional[str]`, etc.)
            if TYPE_GENERIC_CONSTRUCTORS.contains(&target) {
                continue;
            }

            // Check if proved by scoped loop invariant, conditional/early-return guard,
            // known-size construction, match guard, or try/except guard
            if tracker.is_index_provably_within_bounds_in_source(source, target, index, m.start()) {
                continue;
            }

            // Check local 4-line context for explicit target-specific bounds checks
            // (rejecting lines with unsound `||` / ` or ` or shrinking mutations)
            let local_start = before
                .rmatch_indices('\n')
                .nth(3)
                .map(|(i, _)| i)
                .unwrap_or(0);
            let local_ctx = &source[local_start..m.end()];
            let local_pats = [
                format!("{} < {}.length", index, target),
                format!("{} < {}.len()", index, target),
                format!("{} < {}.byteLength", index, target),
                format!("{} < len({})", index, target),
                format!("{}.length > {}", target, index),
                format!("{}.len() > {}", target, index),
                format!("len({}) > {}", target, index),
                format!("{}.get({})", target, index),
            ];
            let local_ok = local_pats.iter().any(|pat| {
                if let Some(rel) = local_ctx.rfind(pat.as_str()) {
                    let abs = local_start + rel;
                    let line_s = source[..abs].rfind('\n').map(|p| p + 1).unwrap_or(0);
                    let line_e = source[abs..]
                        .find('\n')
                        .map(|p| abs + p)
                        .unwrap_or(source.len());
                    let guard_line = &source[line_s..line_e];
                    !Self::condition_has_unsound_or(guard_line)
                        && !tracker.has_shrinking_mutation_with_aliases(
                            source,
                            target,
                            abs,
                            m.start(),
                        )
                        && !Self::has_index_reassignment(source, index, abs, m.start())
                } else {
                    false
                }
            });
            if local_ok {
                continue;
            }

            // Same-line short-circuit `&&` guard with tracked length alias (`let is_doc = i < len && (bytes[i] == ...);`)
            let same_line_ok = tracker.len_aliases.iter().any(|la| {
                if !tracker.matches_target_or_alias(&la.target, target)
                    || m.start() < la.start
                    || m.start() > la.end
                {
                    return false;
                }
                let pat1 = format!("{} < {}", index, la.alias);
                let pat2 = format!("{} > {}", la.alias, index);
                let found_pos = line
                    .rfind(pat1.as_str())
                    .or_else(|| line.rfind(pat2.as_str()));
                if let Some(rel) = found_pos {
                    let after_cmp = &line[rel..];
                    after_cmp.contains("&&")
                        && !Self::has_top_level_or(after_cmp)
                        && !tracker.has_guard_invalidation(
                            source,
                            &la.target,
                            target,
                            la.start,
                            m.start(),
                        )
                        && !Self::has_index_reassignment(source, index, last_nl + rel, m.start())
                } else {
                    false
                }
            });
            if same_line_ok {
                continue;
            }

            return Some(format!(
                "Array index access without bounds guard at byte {}: `{}`",
                m.start(),
                m.as_str()
            ));
        }

        // Check unguarded JS/TS array destructuring (`const [a] = xs`)
        if !is_rust && has_idx {
            for cap in RE_JS_DESTRUCTURE.captures_iter(source) {
                let (Some(m), Some(bindings_m), Some(target_m)) =
                    (cap.get(0), cap.get(1), cap.get(2))
                else {
                    continue;
                };
                if tracker.is_inside_multiline_ignored(m.start()) {
                    continue;
                }
                let before = &source[..m.start()];
                let last_nl = before.rfind('\n').map(|p| p + 1).unwrap_or(0);
                let line = &before[last_nl..];
                let line_prefix = line.trim_start();
                if line_prefix.starts_with("//")
                    || line_prefix.starts_with('*')
                    || crate::guard::AstGuard::is_in_string_or_comment_prefix(line, false)
                {
                    continue;
                }
                let raw_bindings = bindings_m.as_str();
                // Split top-level segments, counting outer required bindings and nested `[...]` requirements
                let mut req_count = 0usize;
                let mut nested_reqs: Vec<(usize, usize)> = Vec::new();
                let mut depth = 0i32;
                let mut seg_start = 0usize;
                let mut elem_idx = 0usize;
                let mut process_seg = |seg: &str, idx: usize| {
                    let s = seg.trim();
                    if !s.is_empty() && !s.starts_with("...") && !s.contains('=') {
                        req_count += 1;
                        if s.starts_with('[') && s.ends_with(']') && s.len() >= 2 {
                            let inner = &s[1..s.len() - 1];
                            let inner_req = inner
                                .split(',')
                                .map(|p| p.trim())
                                .filter(|p| {
                                    !p.is_empty() && !p.starts_with("...") && !p.contains('=')
                                })
                                .count();
                            if inner_req > 0 {
                                nested_reqs.push((idx, inner_req));
                            }
                        }
                    }
                };
                for (bi, ch) in raw_bindings.char_indices() {
                    match ch {
                        '[' | '{' | '(' => depth += 1,
                        ']' | '}' | ')' => depth -= 1,
                        ',' if depth == 0 => {
                            process_seg(&raw_bindings[seg_start..bi], elem_idx);
                            elem_idx += 1;
                            seg_start = bi + 1;
                        }
                        _ => {}
                    }
                }
                process_seg(&raw_bindings[seg_start..], elem_idx);
                if req_count == 0 {
                    continue;
                }
                let target = target_m.as_str();
                let max_idx = (req_count - 1).to_string();
                if !tracker.is_index_provably_within_bounds_in_source(
                    source,
                    target,
                    &max_idx,
                    m.start(),
                ) {
                    return Some(format!(
                        "Unguarded sequence destructuring without length guard at byte {}: `{}`",
                        m.start(),
                        m.as_str().trim()
                    ));
                }
                let _ = nested_reqs;
            }
        }

        // Check unguarded Python starred unpacking (`a, *rest = xs`)
        if !is_rust && has_py_star {
            for cap in RE_PY_STAR_DESTRUCTURE.captures_iter(source) {
                let (Some(m), Some(lhs_m), Some(target_m)) = (cap.get(0), cap.get(1), cap.get(2))
                else {
                    continue;
                };
                if tracker.is_inside_multiline_ignored(m.start()) {
                    continue;
                }
                let before = &source[..m.start()];
                let last_nl = before.rfind('\n').map(|p| p + 1).unwrap_or(0);
                let line = &before[last_nl..];
                if line.trim_start().starts_with('#')
                    || crate::guard::AstGuard::is_in_string_or_comment_prefix(line, false)
                {
                    continue;
                }
                let req_count = lhs_m
                    .as_str()
                    .split(',')
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .count();
                if req_count == 0 {
                    continue;
                }
                let target = target_m.as_str();
                let max_idx = (req_count - 1).to_string();
                let in_try_unpack = tracker
                    .try_unpack_guards
                    .iter()
                    .any(|g| m.start() >= g.start && m.start() <= g.end);
                if !in_try_unpack
                    && !tracker.is_index_provably_within_bounds_in_source(
                        source,
                        target,
                        &max_idx,
                        m.start(),
                    )
                {
                    return Some(format!(
                        "Unguarded Python starred unpacking without length guard at byte {}: `{}`",
                        m.start(),
                        m.as_str().trim()
                    ));
                }
            }
        }

        // Check unguarded Python unstarred tuple/sequence unpacking (`a, b = xs`)
        if has_py_tuple {
            const PY_UNPACK_SKIP_KEYWORDS: &[&str] = &[
                "for", "if", "elif", "while", "return", "import", "from", "def", "class", "except",
                "with", "global", "nonlocal", "assert", "raise", "del", "yield", "lambda", "and",
                "or", "not", "in", "is", "as", "pass", "break", "continue", "True", "False",
                "None",
            ];
            for cap in RE_PY_TUPLE_DESTRUCTURE.captures_iter(source) {
                let (Some(m), Some(lhs_m), Some(target_m)) = (cap.get(0), cap.get(1), cap.get(2))
                else {
                    continue;
                };
                if tracker.is_inside_multiline_ignored(lhs_m.start()) {
                    continue;
                }
                let before = &source[..lhs_m.start()];
                let last_nl = before.rfind('\n').map(|p| p + 1).unwrap_or(0);
                let line = &before[last_nl..];
                if line.trim_start().starts_with('#')
                    || crate::guard::AstGuard::is_in_string_or_comment_prefix(line, false)
                {
                    continue;
                }
                let target = target_m.as_str();
                if PY_UNPACK_SKIP_KEYWORDS.contains(&target) {
                    continue;
                }
                let raw_lhs = lhs_m.as_str();
                // Count top-level (depth-0) unpack targets, supporting nested `(b, c)` / `[b, c]`
                let mut top_segs: Vec<&str> = Vec::new();
                let mut depth = 0i32;
                let mut seg_start = 0usize;
                for (bi, ch) in raw_lhs.char_indices() {
                    match ch {
                        '(' | '[' => depth += 1,
                        ')' | ']' => depth -= 1,
                        ',' if depth == 0 => {
                            let seg = raw_lhs[seg_start..bi].trim();
                            if !seg.is_empty() {
                                top_segs.push(seg);
                            }
                            seg_start = bi + 1;
                        }
                        _ => {}
                    }
                }
                let last = raw_lhs[seg_start..].trim();
                if !last.is_empty() {
                    top_segs.push(last);
                }
                if depth != 0
                    || top_segs.len() < 2
                    || top_segs.iter().any(|v| PY_UNPACK_SKIP_KEYWORDS.contains(v))
                {
                    continue;
                }
                let max_idx = (top_segs.len() - 1).to_string();
                let in_try_unpack = tracker
                    .try_unpack_guards
                    .iter()
                    .any(|g| lhs_m.start() >= g.start && lhs_m.start() <= g.end);
                if !in_try_unpack
                    && !tracker.is_index_provably_within_bounds_in_source(
                        source,
                        target,
                        &max_idx,
                        lhs_m.start(),
                    )
                {
                    return Some(format!(
                        "Unguarded Python tuple unpacking without length guard at byte {}: `{}`",
                        lhs_m.start(),
                        m.as_str().trim().trim_start_matches([':', ';']).trim()
                    ));
                }
            }
        }

        // Check unguarded Python `xs.pop()` / `xs.pop(K)` (raises IndexError on empty/short list)
        if has_py_pop {
            for cap in RE_PY_POP.captures_iter(source) {
                let (Some(m), Some(target_m)) = (cap.get(0), cap.get(1)) else {
                    continue;
                };
                if tracker.is_inside_multiline_ignored(m.start()) {
                    continue;
                }
                let before = &source[..m.start()];
                let last_nl = before.rfind('\n').map(|p| p + 1).unwrap_or(0);
                let line = &before[last_nl..];
                if line.trim_start().starts_with('#')
                    || crate::guard::AstGuard::is_in_string_or_comment_prefix(line, false)
                {
                    continue;
                }
                let target = target_m.as_str();
                let idx_str = cap.get(2).map(|k| k.as_str()).unwrap_or("0");
                if !tracker.is_index_provably_within_bounds_in_source(
                    source,
                    target,
                    idx_str,
                    m.start(),
                ) {
                    return Some(format!(
                        "Unguarded Python list `.pop()` on possibly-empty sequence at byte {}: `{}`",
                        m.start(),
                        m.as_str()
                    ));
                }
            }
        }

        // Check unguarded JS/TS optional-chaining indexing `xs?.[0]` without length guard or `??` fallback
        if has_js_opt_chain {
            for cap in RE_JS_OPT_CHAIN_IDX.captures_iter(source) {
                let (Some(m), Some(target_m), Some(idx_m)) = (cap.get(0), cap.get(1), cap.get(2))
                else {
                    continue;
                };
                if tracker.is_inside_multiline_ignored(m.start()) {
                    continue;
                }
                let before = &source[..m.start()];
                let last_nl = before.rfind('\n').map(|p| p + 1).unwrap_or(0);
                let line = &before[last_nl..];
                let line_prefix = line.trim_start();
                if line_prefix.starts_with("//")
                    || line_prefix.starts_with('*')
                    || crate::guard::AstGuard::is_in_string_or_comment_prefix(line, false)
                {
                    continue;
                }
                // Allow when caller explicitly provides a nullish coalescing fallback (`xs?.[0] ?? default`)
                let after_trim = source[m.end()..].trim_start();
                if after_trim.starts_with("??") {
                    continue;
                }
                let target = target_m.as_str();
                let idx_str = idx_m.as_str();
                if !tracker.is_index_provably_within_bounds_in_source(
                    source,
                    target,
                    idx_str,
                    m.start(),
                ) {
                    return Some(format!(
                        "Unguarded optional-chaining index without length guard or `??` fallback at byte {}: `{}`",
                        m.start(),
                        m.as_str()
                    ));
                }
            }
        }

        // Check positive-offset indexing `xs[i + K]` (K >= 1), e.g. inside `for (i, _) in xs.iter().enumerate()`
        if has_offset_idx {
            for cap in RE_ARRAY_INDEX_OFFSET.captures_iter(source) {
                let (Some(m), Some(target_m), Some(var_m), Some(k_m)) =
                    (cap.get(0), cap.get(1), cap.get(2), cap.get(3))
                else {
                    continue;
                };
                let Ok(k) = k_m.as_str().parse::<usize>() else {
                    continue;
                };
                if k == 0 || tracker.is_inside_multiline_ignored(m.start()) {
                    continue;
                }
                let target = target_m.as_str();
                if TYPE_GENERIC_CONSTRUCTORS.contains(&target) {
                    continue;
                }
                if m.start() > 0 && source.as_bytes()[m.start() - 1] == b'\'' {
                    continue;
                }
                let before = &source[..m.start()];
                if before
                    .lines()
                    .any(|l| l.trim_start().starts_with("#[test]"))
                {
                    continue;
                }
                let last_nl = before.rfind('\n').map(|p| p + 1).unwrap_or(0);
                let line = &before[last_nl..];
                let line_prefix = line.trim_start();
                if line_prefix.starts_with("//")
                    || line_prefix.starts_with('*')
                    || line_prefix.starts_with('#')
                    || crate::guard::AstGuard::is_in_string_or_comment_prefix(line, is_rust)
                {
                    continue;
                }
                let var = var_m.as_str();
                // Check if `var` is in a constant-bounded loop `0..U` and `target` has `min_len >= U + k`
                let proved_by_const_for = tracker
                    .const_for_bounds
                    .iter()
                    .find(|(v, _, s, e)| v == var && m.start() >= *s && m.start() <= *e)
                    .is_some_and(|(_, upper_u, loop_start, _)| {
                        tracker.min_len_guards.iter().any(|g| {
                            m.start() >= g.start
                                && m.start() <= g.end
                                && tracker.matches_target_or_alias(&g.target, target)
                                && g.min_len >= upper_u.saturating_add(k)
                                && !tracker.has_shrinking_mutation_with_aliases(
                                    source,
                                    target,
                                    g.start.min(*loop_start),
                                    m.start(),
                                )
                        })
                    });
                if proved_by_const_for {
                    continue;
                }
                // Check scoped OffsetGuards (`while/if var + M < target.len()`, early-exit `>=`) with mutation check
                let proved_by_scoped_offset = tracker.offset_guards.iter().any(|g| {
                    m.start() >= g.start
                        && m.start() <= g.end
                        && g.index_var == var
                        && g.min_offset >= k
                        && tracker.matches_target_or_alias(&g.target, target)
                        && !tracker.has_shrinking_mutation_with_aliases(
                            source,
                            target,
                            g.start,
                            m.start(),
                        )
                });
                if proved_by_scoped_offset {
                    continue;
                }
                // Check local 4-line context for explicit `var + M < target.len()` / `<len_alias>` (M >= k),
                // rejecting if a shrinking mutation occurred between the guard and the access
                let local_start = before
                    .rmatch_indices('\n')
                    .nth(3)
                    .map(|(i, _)| i)
                    .unwrap_or(0);
                let local_ctx = &source[local_start..m.end()];
                let mut offset_guarded = false;
                for m_k in k..=k.saturating_add(4) {
                    let pats = [
                        format!("{} + {} < {}.len()", var, m_k, target),
                        format!("{} + {} < {}.length", var, m_k, target),
                        format!("{} + {} < len({})", var, m_k, target),
                        format!("{}.len() > {} + {}", target, var, m_k),
                        format!("{}.length > {} + {}", target, var, m_k),
                    ];
                    if let Some(rel) = pats
                        .iter()
                        .filter_map(|p| local_ctx.rfind(p.as_str()))
                        .max()
                    {
                        let abs = local_start + rel;
                        let line_s = source[..abs].rfind('\n').map(|p| p + 1).unwrap_or(0);
                        let line_e = source[abs..]
                            .find('\n')
                            .map(|p| abs + p)
                            .unwrap_or(source.len());
                        let guard_line = &source[line_s..line_e];
                        if !Self::condition_has_unsound_or(guard_line)
                            && !tracker.has_shrinking_mutation_with_aliases(
                                source,
                                target,
                                abs,
                                m.start(),
                            )
                        {
                            offset_guarded = true;
                            break;
                        }
                    }
                    for la in &tracker.len_aliases {
                        if tracker.matches_target_or_alias(&la.target, target)
                            && m.start() >= la.start
                            && m.start() <= la.end
                        {
                            let p1 = format!("{} + {} < {}", var, m_k, la.alias);
                            let p2 = format!("{} > {} + {}", la.alias, var, m_k);
                            if let Some(rel) = local_ctx
                                .rfind(p1.as_str())
                                .or_else(|| local_ctx.rfind(p2.as_str()))
                            {
                                let abs = local_start + rel;
                                let line_s = source[..abs].rfind('\n').map(|p| p + 1).unwrap_or(0);
                                let line_e = source[abs..]
                                    .find('\n')
                                    .map(|p| abs + p)
                                    .unwrap_or(source.len());
                                let guard_line = &source[line_s..line_e];
                                if !Self::condition_has_unsound_or(guard_line)
                                    && !tracker.has_shrinking_mutation_with_aliases(
                                        source,
                                        target,
                                        abs,
                                        m.start(),
                                    )
                                {
                                    offset_guarded = true;
                                    break;
                                }
                            }
                        }
                    }
                    if offset_guarded {
                        break;
                    }
                }
                if !offset_guarded {
                    return Some(format!(
                        "Array offset index access without upper-bound guard at byte {}: `{}`",
                        m.start(),
                        m.as_str()
                    ));
                }
            }
        }

        // Check constant-upper-bound slice-range indexing: `&xs[..K]` / `&xs[A..K]` / `&xs[..=K]`
        if has_slice_range {
            for cap in RE_SLICE_RANGE.captures_iter(source) {
                let (Some(m), Some(target_m), Some(upper_m)) = (cap.get(0), cap.get(1), cap.get(4))
                else {
                    continue;
                };
                let inclusive = cap.get(3).is_some();
                let Ok(upper_k) = upper_m.as_str().parse::<usize>() else {
                    continue;
                };
                if !inclusive && upper_k == 0 {
                    continue;
                }
                if tracker.is_inside_multiline_ignored(m.start()) {
                    continue;
                }
                let target = target_m.as_str();
                if TYPE_GENERIC_CONSTRUCTORS.contains(&target) {
                    continue;
                }
                if m.start() > 0 && source.as_bytes()[m.start() - 1] == b'\'' {
                    continue;
                }
                let before = &source[..m.start()];
                if before
                    .lines()
                    .any(|l| l.trim_start().starts_with("#[test]"))
                {
                    continue;
                }
                let last_nl = before.rfind('\n').map(|p| p + 1).unwrap_or(0);
                let line = &before[last_nl..];
                let line_prefix = line.trim_start();
                if line_prefix.starts_with("//")
                    || line_prefix.starts_with('*')
                    || line_prefix.starts_with('#')
                    || crate::guard::AstGuard::is_in_string_or_comment_prefix(line, is_rust)
                {
                    continue;
                }
                let max_idx = if inclusive { upper_k } else { upper_k - 1 };
                if !tracker.is_index_provably_within_bounds_in_source(
                    source,
                    target,
                    &max_idx.to_string(),
                    m.start(),
                ) {
                    return Some(format!(
                        "Slice range access without length guard at byte {}: `{}`",
                        m.start(),
                        m.as_str()
                    ));
                }
            }
        }

        // Check unguarded Rust `xs.split_at(K)` / `xs.split_at_mut(K)` (panics if `K > xs.len()`)
        if has_split_at {
            for cap in RE_RUST_SPLIT_AT.captures_iter(source) {
                let (Some(m), Some(target_m), Some(num_m)) = (cap.get(0), cap.get(1), cap.get(2))
                else {
                    continue;
                };
                let Ok(k) = num_m.as_str().parse::<usize>() else {
                    continue;
                };
                if k == 0 || tracker.is_inside_multiline_ignored(m.start()) {
                    continue;
                }
                let before = &source[..m.start()];
                let last_nl = before.rfind('\n').map(|p| p + 1).unwrap_or(0);
                let line = &before[last_nl..];
                let line_prefix = line.trim_start();
                if line_prefix.starts_with("//")
                    || line_prefix.starts_with('*')
                    || crate::guard::AstGuard::is_in_string_or_comment_prefix(line, true)
                {
                    continue;
                }
                let target = target_m.as_str();
                let max_idx = (k - 1).to_string();
                if !tracker.is_index_provably_within_bounds_in_source(
                    source,
                    target,
                    &max_idx,
                    m.start(),
                ) {
                    return Some(format!(
                        "Unguarded `split_at({})` without length guard at byte {}: `{}`",
                        k,
                        m.start(),
                        m.as_str()
                    ));
                }
            }
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_canonical_for_loop_passes() {
        let code = "for (let i = 0; i < arr.length; i++) arr[i] = i * 2;";
        assert_eq!(LoopBoundTracker::check_array_bounds(code), None);

        let code_block = r#"
        for (let i = 0; i < arr.length; i++) {
            arr[i] = i * 2;
        }
        "#;
        assert_eq!(LoopBoundTracker::check_array_bounds(code_block), None);
    }

    #[test]
    fn test_typed_array_passes() {
        let code = r#"
        const buf = new Float32Array(1024);
        for (let i = 0; i < buf.length; i++) {
            buf[i] = i * 1.5;
        }
        "#;
        assert_eq!(LoopBoundTracker::check_array_bounds(code), None);
    }

    #[test]
    fn test_unbounded_access_outside_loop_fails() {
        let code = "arr[i] = 42;";
        let violation = LoopBoundTracker::check_array_bounds(code);
        assert!(violation.is_some());
    }

    #[test]
    fn test_wrong_index_inside_loop_fails() {
        let code = r#"
        for (let i = 0; i < arr.length; i++) {
            arr[j] = 42;
        }
        "#;
        let violation = LoopBoundTracker::check_array_bounds(code);
        assert!(violation.is_some());
    }

    #[test]
    fn test_wrong_target_inside_loop_fails() {
        let code = r#"
        for (let i = 0; i < arr.length; i++) {
            otherArr[i] = 42;
        }
        "#;
        let violation = LoopBoundTracker::check_array_bounds(code);
        assert!(violation.is_some());
    }

    #[test]
    fn test_python_truthiness_and_early_return_guards() {
        let truthy = "def first(xs):\n    if xs:\n        return xs[0]\n    return None\n";
        assert_eq!(LoopBoundTracker::check_array_bounds(truthy), None);

        let early_return =
            "def first(xs):\n    if not xs:\n        return None\n    return xs[0]\n";
        assert_eq!(LoopBoundTracker::check_array_bounds(early_return), None);

        let unguarded = "def first(xs):\n    return xs[0]\n";
        assert!(LoopBoundTracker::check_array_bounds(unguarded).is_some());
    }

    #[test]
    fn test_python_try_except_index_error_passes() {
        let guarded = r#"
def safe_first(xs):
    try:
        return xs[0]
    except IndexError:
        return None
"#;
        assert_eq!(LoopBoundTracker::check_array_bounds(guarded), None);
    }

    #[test]
    fn test_nested_rust_loops_and_known_size_vec() {
        // Reproduces pilot HumanEval_96_count_up_to pattern
        let sieve = r#"
pub fn count_up_to(n: usize) -> Vec<usize> {
    if n <= 2 {
        return vec![];
    }
    let mut is_prime = vec![true; n];
    is_prime[0] = false;
    is_prime[1] = false;
    for i in 2..is_prime.len() {
        if is_prime[i] {
            // prime
        }
    }
    vec![]
}
"#;
        assert_eq!(LoopBoundTracker::check_array_bounds(sieve), None);

        // Reproduces pilot HumanEval_40_triples_sum_to_zero nested loop pattern
        let triples = r#"
pub fn triples(sorted: &[i32]) -> bool {
    if sorted.len() < 3 {
        return false;
    }
    for i in 0..sorted.len() {
        let mut left = i + 1;
        let mut right = sorted.len() - 1;
        while left < right {
            let s = sorted[i] + sorted[left] + sorted[right];
            if s == 0 {
                return true;
            }
            left += 1;
        }
    }
    false
}
"#;
        assert_eq!(LoopBoundTracker::check_array_bounds(triples), None);
    }

    #[test]
    fn test_unrelated_len_guard_does_not_bypass() {
        let bad = r#"
pub fn bad(xs: &[i32], other: &[i32]) -> i32 {
    if !other.is_empty() {
        return xs[0];
    }
    0
}
"#;
        assert!(LoopBoundTracker::check_array_bounds(bad).is_some());

        let bad_const = r#"
pub fn bad_const(xs: &[i32]) -> i32 {
    if xs.len() > 0 {
        return xs[1];
    }
    0
}
"#;
        assert!(LoopBoundTracker::check_array_bounds(bad_const).is_some());
    }
}
