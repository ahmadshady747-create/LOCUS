//! Round 11 (v2.7.0, API fixed in v2.7.1) integration tests:
//! 1. Sound dogfood FP guard recognition (match numeric arms, alias named-const, .min() bounds,
//!    sub-range loops, chunks_exact(N), scoped offset guards, .to_vec() alias) with negative pairs.
//! 2. Nested JS destructuring guard recognition (`if (xs.length && xs[0].length)`) + negative pairs.
//! 3. Python unstarred tuple unpacking (`a, b = xs`) + ValueError try/except + JS/Python parity.
//! 4. False-negative hunt Round 9: Python `xs[-1]` & `xs.pop()`, guard-then-mutate on offsets/slices,
//!    JS optional chaining `xs?.[0]` (with `??` fallback), macro-wrapped indexing/unwrap, split tokens.

use locus_engine::guard::AstGuard;
use locus_engine::types::ViolationKind;

fn has_violation(code: &str, kind: ViolationKind) -> bool {
    AstGuard::verify(code).violation == Some(kind)
}

#[test]
fn test_round11_dogfood_sound_guard_patterns() {
    // 1. `match clean.len()` numeric literal arms
    let ok_match = r#"
pub fn hex_color(clean: &str) -> String {
    match clean.len() {
        6 => clean.to_string(),
        8 => {
            let rgb = &clean[0..6];
            let alpha = &clean[6..8];
            format!("{}{}", alpha, rgb)
        }
        _ => String::new(),
    }
}
"#;
    assert!(
        !has_violation(ok_match, ViolationKind::ArrayOutOfBounds),
        "match clean.len() {{ 8 => &clean[0..6] }} must pass"
    );

    let bad_match_short = r#"
pub fn hex_bad(clean: &str) -> &str {
    match clean.len() {
        6 => &clean[0..8],
        _ => "",
    }
}
"#;
    assert!(
        has_violation(bad_match_short, ViolationKind::ArrayOutOfBounds),
        "match clean.len() {{ 6 => &clean[0..8] }} must be flagged"
    );

    let bad_match_wrong_var = r#"
pub fn hex_wrong(clean: &str, other: &str) -> &str {
    match other.len() {
        8 => &clean[0..6],
        _ => "",
    }
}
"#;
    assert!(
        has_violation(bad_match_wrong_var, ViolationKind::ArrayOutOfBounds),
        "match other.len() must not guard clean[0..6]"
    );

    // 2. Length alias with `Self::CONST`
    let ok_alias_const = r#"
pub struct Frame;
impl Frame {
    pub const MIN_FRAME_SIZE: usize = 23;
    pub fn decode(raw_bytes: &[u8]) -> Result<u8, ()> {
        let available = raw_bytes.len();
        if available < Self::MIN_FRAME_SIZE {
            return Err(());
        }
        let _magic = &raw_bytes[0..4];
        Ok(raw_bytes[14])
    }
}
"#;
    assert!(
        !has_violation(ok_alias_const, ViolationKind::ArrayOutOfBounds),
        "length alias compared to Self::MIN_FRAME_SIZE must pass"
    );

    let bad_alias_const_oob = r#"
pub struct Frame;
impl Frame {
    pub const MIN_FRAME_SIZE: usize = 23;
    pub fn decode(raw_bytes: &[u8]) -> Result<u8, ()> {
        let available = raw_bytes.len();
        if available < Self::MIN_FRAME_SIZE {
            return Err(());
        }
        Ok(raw_bytes[23])
    }
}
"#;
    assert!(
        has_violation(bad_alias_const_oob, ViolationKind::ArrayOutOfBounds),
        "raw_bytes[23] when MIN_FRAME_SIZE == 23 must still be flagged"
    );

    // 3. `.min()` bounded-length alias & sub-range loop
    let ok_min_pair = r#"
pub fn dot(a: &[i8], b: &[i8]) -> i32 {
    let min_len = a.len().min(b.len());
    let mut s = 0;
    for i in 0..min_len {
        s += (a[i] as i32) * (b[i] as i32);
    }
    s
}
"#;
    assert!(
        !has_violation(ok_min_pair, ViolationKind::ArrayOutOfBounds),
        "for i in 0..a.len().min(b.len()) must guard both a[i] and b[i]"
    );

    let bad_min_wrong = r#"
pub fn dot_wrong(a: &[i8], b: &[i8], c: &[i8]) -> i32 {
    let min_len = a.len().min(b.len());
    let mut s = 0;
    for i in 0..min_len {
        s += c[i] as i32;
    }
    s
}
"#;
    assert!(
        has_violation(bad_min_wrong, ViolationKind::ArrayOutOfBounds),
        "min_len from a and b must not guard c[i]"
    );

    let ok_subrange = r#"
pub fn scan_back(lines: &[&str]) -> usize {
    let mut count = 0;
    for (idx, _) in lines.iter().enumerate() {
        let start = idx.saturating_sub(3);
        for check_idx in start..=idx {
            if !lines[check_idx].is_empty() {
                count += 1;
            }
        }
    }
    count
}
"#;
    assert!(
        !has_violation(ok_subrange, ViolationKind::ArrayOutOfBounds),
        "for check_idx in start..=idx inside enumerate must pass"
    );

    // 4. `chunks_exact(N)` scoped across two functions with same iterator variable name
    let ok_chunks = r#"
pub fn avx(a: &[i8], b: &[i8]) -> i32 {
    let a_chunks = a.chunks_exact(32);
    let b_chunks = b.chunks_exact(32);
    let mut acc = 0;
    for (ac, bc) in a_chunks.zip(b_chunks) {
        for i in 0..8 {
            acc += (ac[i + 24] as i32) * (bc[i + 24] as i32);
        }
    }
    acc
}
pub fn neon(a: &[i8], b: &[i8]) -> i32 {
    let mut a_chunks = a.chunks_exact(8);
    let mut b_chunks = b.chunks_exact(8);
    let mut acc = 0;
    while let (Some(ca), Some(cb)) = (a_chunks.next(), b_chunks.next()) {
        acc += (ca[7] as i32) * (cb[7] as i32);
    }
    acc
}
"#;
    assert!(
        !has_violation(ok_chunks, ViolationKind::ArrayOutOfBounds),
        "scoped chunks_exact(32) and chunks_exact(8) must pass"
    );

    let bad_chunks_oob = r#"
pub fn bad_chunks(a: &[i8], b: &[i8]) -> i32 {
    let a_chunks = a.chunks_exact(32);
    let b_chunks = b.chunks_exact(32);
    let mut acc = 0;
    for (ac, bc) in a_chunks.zip(b_chunks) {
        for i in 0..8 {
            acc += (ac[i + 25] as i32) * (bc[i] as i32);
        }
    }
    acc
}
"#;
    assert!(
        has_violation(bad_chunks_oob, ViolationKind::ArrayOutOfBounds),
        "ac[i + 25] with i in 0..8 on chunks_exact(32) must be flagged"
    );

    // 5. Scoped offset guard + `.to_vec()` alias + unsound `||` rejection
    let ok_offset_scoped = r#"
pub fn scan_comments(bytes: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    let len = bytes.len();
    let mut k = 0;
    while k + 1 < len {
        if bytes[k] == b'/' && bytes[k + 1] == b'/' {
            out[k] = b' ';
            out[k + 1] = b' ';
        }
        k += 1;
    }
    out
}
"#;
    assert!(
        !has_violation(ok_offset_scoped, ViolationKind::ArrayOutOfBounds),
        "while k + 1 < len with out = bytes.to_vec() must pass"
    );

    let bad_offset_or = r#"
pub fn bad_or(bytes: &[u8], i: usize, flag: bool) -> u8 {
    if i + 1 < bytes.len() || flag {
        return bytes[i + 1];
    }
    0
}
"#;
    assert!(
        has_violation(bad_offset_or, ViolationKind::ArrayOutOfBounds),
        "offset guard combined with || must NOT pass"
    );
}

#[test]
fn test_round11_nested_js_destructuring_guards() {
    let ok_nested = r#"
function f(xs) {
    if (xs.length && xs[0].length) {
        const [[a]] = xs;
        return a;
    }
    return 0;
}
"#;
    assert!(
        !has_violation(ok_nested, ViolationKind::ArrayOutOfBounds),
        "if (xs.length && xs[0].length) {{ const [[a]] = xs; }} must pass"
    );

    let ok_nested_two = r#"
function f(xs) {
    if (xs.length > 0 && xs[0].length >= 2) {
        const [[a, b]] = xs;
        return b;
    }
    return 0;
}
"#;
    assert!(
        !has_violation(ok_nested_two, ViolationKind::ArrayOutOfBounds),
        "if (xs.length > 0 && xs[0].length >= 2) {{ const [[a, b]] = xs; }} must pass"
    );

    let ok_early_exit = r#"
function f(xs) {
    if (!xs.length || !xs[0].length) return 0;
    const [[a]] = xs;
    return a;
}
"#;
    assert!(
        !has_violation(ok_early_exit, ViolationKind::ArrayOutOfBounds),
        "if (!xs.length || !xs[0].length) return 0; const [[a]] = xs; must pass"
    );

    // JS semantics (restored to match round10): outer `if (xs.length)` prevents the TypeError throw
    // (`const [[a]] = [[]]` yields `a === undefined` without throwing)
    let ok_outer_guard = r#"
function f(xs) {
    if (xs.length) {
        const [[a]] = xs;
        return a;
    }
    return 0;
}
"#;
    assert!(
        !has_violation(ok_outer_guard, ViolationKind::ArrayOutOfBounds),
        "outer xs.length guard prevents TypeError on const [[a]] = xs"
    );

    let bad_unguarded = "function f(xs) { const [[a]] = xs; return a; }\n";
    assert!(
        has_violation(bad_unguarded, ViolationKind::ArrayOutOfBounds),
        "unguarded const [[a]] = xs must be flagged"
    );

    let bad_wrong_var = r#"
function f(xs, ys) {
    if (ys.length && ys[0].length) {
        const [[a]] = xs;
        return a;
    }
    return 0;
}
"#;
    assert!(
        has_violation(bad_wrong_var, ViolationKind::ArrayOutOfBounds),
        "wrong-variable nested guard must be flagged"
    );
}

#[test]
fn test_round11_python_unstarred_tuple_unpack_and_js_parity() {
    // Unguarded single-line & multi-line Python tuple unpack -> flagged
    assert!(
        has_violation(
            "def f(xs): a, b = xs; return b\n",
            ViolationKind::ArrayOutOfBounds
        ),
        "single-line unguarded Python tuple unpack must be flagged"
    );
    assert!(
        has_violation(
            "def f(xs):\n    a, b = xs\n    return b\n",
            ViolationKind::ArrayOutOfBounds
        ),
        "multi-line unguarded Python tuple unpack must be flagged"
    );

    // Guarded Python tuple unpack -> passes
    let ok_ge =
        "def f(xs):\n    if len(xs) >= 2:\n        a, b = xs\n        return b\n    return None\n";
    let ok_eq =
        "def f(xs):\n    if len(xs) == 2:\n        a, b = xs\n        return b\n    return None\n";
    let ok_early =
        "def f(xs):\n    if len(xs) < 2:\n        return None\n    a, b = xs\n    return b\n";
    let ok_ne_early =
        "def f(xs):\n    if len(xs) != 2:\n        return None\n    a, b = xs\n    return b\n";
    let ok_try_val = "def f(xs):\n    try:\n        a, b = xs\n        return b\n    except ValueError:\n        return None\n";
    let ok_lit = "def f():\n    xs = [1, 2]\n    a, b = xs\n    return b\n";
    for (name, code) in [
        ("ge2", ok_ge),
        ("eq2", ok_eq),
        ("early", ok_early),
        ("ne_early", ok_ne_early),
        ("try_value_error", ok_try_val),
        ("known_lit", ok_lit),
    ] {
        assert!(
            !has_violation(code, ViolationKind::ArrayOutOfBounds),
            "guarded Python tuple unpack ({}) must pass",
            name
        );
    }

    // Insufficient / wrong-var / mutated / ValueError-on-index -> flagged
    let bad_short = "def f(xs):\n    if len(xs) >= 1:\n        a, b = xs\n        return b\n";
    let bad_wrong = "def f(xs, ys):\n    if len(ys) >= 2:\n        a, b = xs\n        return b\n";
    let bad_mut = "def f(xs):\n    if len(xs) >= 2:\n        xs.clear()\n        a, b = xs\n        return b\n";
    let bad_val_idx =
        "def f(xs):\n    try:\n        return xs[0]\n    except ValueError:\n        return None\n";
    for (name, code) in [
        ("insufficient", bad_short),
        ("wrong_var", bad_wrong),
        ("mutated", bad_mut),
        ("value_error_on_index", bad_val_idx),
    ] {
        assert!(
            has_violation(code, ViolationKind::ArrayOutOfBounds),
            "invalid Python tuple unpack / guard ({}) must be flagged",
            name
        );
    }

    // Safe non-sequence-var unpacks must NOT false-positive
    let safe_rhs = "def f(x):\n    a, b = 1, 2\n    c, d = (3, 4)\n    e, g = divmod(x, 2)\n    return a + c + e\n";
    assert!(
        !has_violation(safe_rhs, ViolationKind::ArrayOutOfBounds),
        "tuple literal and function-call RHS unpacking must pass"
    );

    // JS/Python parity
    assert!(has_violation(
        "function f(xs) { const [a, b] = xs; return b; }\n",
        ViolationKind::ArrayOutOfBounds
    ));
    assert!(!has_violation(
        "function f(xs) { if (xs.length >= 2) { const [a, b] = xs; return b; } return 0; }\n",
        ViolationKind::ArrayOutOfBounds
    ));
    assert!(has_violation(
        "function f(xs) { if (xs.length >= 1) { const [a, b] = xs; return b; } return 0; }\n",
        ViolationKind::ArrayOutOfBounds
    ));
}

#[test]
fn test_round11_hunt_python_pop_and_negative_index() {
    // Python negative indexing
    assert!(
        has_violation(
            "def f(xs):\n    return xs[-1]\n",
            ViolationKind::ArrayOutOfBounds
        ),
        "unguarded Python xs[-1] must be flagged"
    );
    assert!(
        !has_violation(
            "def f(xs):\n    if xs:\n        return xs[-1]\n    return None\n",
            ViolationKind::ArrayOutOfBounds
        ),
        "guarded Python xs[-1] must pass"
    );

    // Python `.pop()` on possibly-empty list
    assert!(
        has_violation(
            "def f(xs):\n    return xs.pop()\n",
            ViolationKind::ArrayOutOfBounds
        ),
        "unguarded Python xs.pop() must be flagged"
    );
    assert!(
        has_violation(
            "def f(xs):\n    return xs.pop(0)\n",
            ViolationKind::ArrayOutOfBounds
        ),
        "unguarded Python xs.pop(0) must be flagged"
    );
    assert!(
        !has_violation(
            "def f(xs):\n    if xs:\n        return xs.pop()\n    return None\n",
            ViolationKind::ArrayOutOfBounds
        ),
        "if xs: xs.pop() must pass"
    );
    assert!(
        !has_violation(
            "def f(xs):\n    while xs:\n        x = xs.pop()\n    return 0\n",
            ViolationKind::ArrayOutOfBounds
        ),
        "while xs: xs.pop() must pass"
    );
    assert!(
        has_violation(
            "def f(xs, ys):\n    if ys:\n        return xs.pop()\n    return None\n",
            ViolationKind::ArrayOutOfBounds
        ),
        "wrong-variable guard for Python xs.pop() must be flagged"
    );
    // Dict `.pop(k, default)` and Rust/JS `.pop()` are safe
    assert!(
        !has_violation(
            "def f(d):\n    return d.pop('k', None)\n",
            ViolationKind::ArrayOutOfBounds
        ),
        "Python dict d.pop('k', None) must pass"
    );
    assert!(
        !has_violation(
            "pub fn f(v: &mut Vec<i32>) -> Option<i32> { v.pop() }\n",
            ViolationKind::ArrayOutOfBounds
        ),
        "Rust Vec::pop() returns Option and must pass"
    );
    assert!(
        !has_violation(
            "function f(xs) { return xs.pop(); }\n",
            ViolationKind::ArrayOutOfBounds
        ),
        "JS Array.pop() returns undefined and must pass"
    );
}

#[test]
fn test_round11_hunt_guard_mutate_offsets_slices_opt_chain_and_macros() {
    // Guard-then-mutate on slice range
    let bad_slice_mut = r#"
pub fn bad_slice(xs: &mut Vec<u8>) -> Vec<u8> {
    if xs.len() >= 2 {
        xs.clear();
        return xs[..2].to_vec();
    }
    Vec::new()
}
"#;
    assert!(
        has_violation(bad_slice_mut, ViolationKind::ArrayOutOfBounds),
        "xs.clear() between len guard and xs[..2] must be flagged"
    );

    // Guard-then-mutate on offset index
    let bad_offset_mut = r#"
pub fn bad_off(xs: &mut Vec<i32>, i: usize) -> i32 {
    if i + 1 < xs.len() {
        xs.clear();
        return xs[i + 1];
    }
    0
}
"#;
    assert!(
        has_violation(bad_offset_mut, ViolationKind::ArrayOutOfBounds),
        "xs.clear() between i + 1 < xs.len() and xs[i + 1] must be flagged"
    );

    // JS optional chaining `xs?.[0]` (flags without length guard or `??`; passes with either)
    assert!(
        has_violation(
            "function f(xs) { return xs?.[0]; }\n",
            ViolationKind::ArrayOutOfBounds
        ),
        "unguarded JS xs?.[0] without ?? fallback must be flagged"
    );
    assert!(
        !has_violation(
            "function f(xs) { return xs?.[0] ?? 0; }\n",
            ViolationKind::ArrayOutOfBounds
        ),
        "JS xs?.[0] ?? 0 with explicit nullish fallback must pass"
    );
    assert!(
        !has_violation(
            "function f(xs) { if (xs.length) return xs?.[0]; return 0; }\n",
            ViolationKind::ArrayOutOfBounds
        ),
        "length-guarded JS xs?.[0] must pass"
    );
    // JS `.at(0)` is treated as an explicit bounds-safe accessor (like Rust `.get(0)`)
    assert!(
        !has_violation(
            "function f(xs) { return xs.at(0); }\n",
            ViolationKind::ArrayOutOfBounds
        ),
        "JS xs.at(0) explicit safe accessor passes (documented design choice)"
    );

    // Macro-wrapped indexing and unwrap
    assert!(
        has_violation(
            "pub fn f(xs: &[i32]) { println!(\"{}\", xs[0]); }\n",
            ViolationKind::ArrayOutOfBounds
        ),
        "macro-wrapped xs[0] inside println! must be flagged"
    );
    assert!(
        has_violation(
            "pub fn g(x: Option<i32>) -> String { format!(\"{}\", x.unwrap()) }\n",
            ViolationKind::UnsafeUnwrap
        ),
        "macro-wrapped x.unwrap() inside format! must be flagged"
    );

    // Split tokens across lines
    assert!(
        has_violation(
            "pub fn f(xs: &[i32]) -> i32 { xs\n[0] }\n",
            ViolationKind::ArrayOutOfBounds
        ),
        "split-line xs\\n[0] must be flagged"
    );
}
