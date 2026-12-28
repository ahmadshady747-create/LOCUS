//! Round 12 (v2.7.1) integration tests:
//! 1. Unsound boolean guards (`|| flag`, `|| true`, `or flag`, early-exit `&& flag`) rejected across Rust/JS/Python.
//! 2. Python nested tuple unpacking (`a, (b, c) = xs`, deeper nesting, guarded pass, insufficient/wrong-var fail).
//! 3. `match s.len()` single-line and multi-line arm parity.
//! 4. Dogfood sound guards: `for k in (i + 1)..len.min(i + 4)` lookahead & `while k + 1 < len` guarding both `k` and `k + 1`.
//! 5. False-negative hunt Round 10: expanded shrinking mutations (`retain`/`remove`/`swap_remove`/`split_off`/`resize`),
//!    2-hop alias chain mutations, and JS/Python guard scope leaks after block exit.

use locus_engine::guard::AstGuard;
use locus_engine::types::ViolationKind;

#[test]
fn test_round12_unsound_or_and_boolean_guards_rejected() {
    let unsound_cases = [
        // Rust offset guard with `|| flag` and `|| true`
        "pub fn f(bytes: &[u8], i: usize, flag: bool) -> u8 { if i + 1 < bytes.len() || flag { return bytes[i + 1]; } 0 }\n",
        "pub fn f(bytes: &[u8], i: usize) -> u8 { if i + 1 < bytes.len() || true { return bytes[i + 1]; } 0 }\n",
        // Rust index/length/`!is_empty()` guards with `||`
        "pub fn f(xs: &[i32], i: usize, flag: bool) -> i32 { if i < xs.len() || flag { return xs[i]; } 0 }\n",
        "pub fn f(xs: &[i32], flag: bool) -> i32 { if !xs.is_empty() || flag { return xs[0]; } 0 }\n",
        "pub fn f(xs: &[i32], flag: bool) -> i32 { if xs.len() > 0 || flag { return xs[0]; } 0 }\n",
        // Rust early-exit negation with `&& flag` (exit only happens when BOTH hold!)
        "pub fn f(xs: &[i32], flag: bool) -> i32 { if xs.is_empty() && flag { return 0; } xs[0] }\n",
        "pub fn f(xs: &[i32], flag: bool) -> i32 { if xs.len() < 2 && flag { return 0; } xs[1] }\n",
        "pub fn f(xs: &[i32], i: usize, flag: bool) -> i32 { if i >= xs.len() && flag { return 0; } xs[i] }\n",
        // JS mixed `||` / `&&`
        "function f(xs, flag) { if (xs.length > 0 || flag) { return xs[0]; } return 0; }\n",
        // Python `or`
        "def f(xs, i, flag):\n    if i < len(xs) or flag:\n        return xs[i]\n    return 0\n",
    ];
    for code in unsound_cases {
        let rep = AstGuard::verify(code);
        assert_eq!(
            rep.violation,
            Some(ViolationKind::ArrayOutOfBounds),
            "Unsound boolean guard MUST be rejected:\n{}\nGot: {:?}",
            code,
            rep
        );
    }

    // Sound pure `&&` positive guard still passes
    let sound_and = "pub fn f(bytes: &[u8], i: usize, flag: bool) -> u8 { if flag && i + 1 < bytes.len() { return bytes[i + 1]; } 0 }\n";
    assert!(
        AstGuard::verify(sound_and).passed,
        "Sound pure `&&` offset guard must pass"
    );
}

#[test]
fn test_round12_python_nested_tuple_unpack() {
    // Unguarded nested Python tuple unpack -> flagged
    assert_eq!(
        AstGuard::verify("def f(xs): a, (b, c) = xs; return c\n").violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );
    assert_eq!(
        AstGuard::verify("def f(xs):\n    a, (b, (c, d)) = xs\n    return d\n").violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );
    // Insufficient length (`len(xs) >= 1` for 2 top-level slots) -> flagged
    assert_eq!(
        AstGuard::verify(
            "def f(xs):\n    if len(xs) >= 1:\n        a, (b, c) = xs\n        return c\n"
        )
        .violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );
    // Wrong variable -> flagged
    assert_eq!(
        AstGuard::verify(
            "def f(xs, ys):\n    if len(ys) >= 2:\n        a, (b, c) = xs\n        return c\n"
        )
        .violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );
    // Sufficient length guard & try/except ValueError -> pass
    assert!(
        AstGuard::verify("def f(xs):\n    if len(xs) >= 2:\n        a, (b, c) = xs\n        return c\n    return None\n").passed
    );
    assert!(
        AstGuard::verify("def f(xs):\n    try:\n        a, (b, c) = xs\n        return c\n    except ValueError:\n        return None\n").passed
    );
    // Tuple literal RHS -> passes
    assert!(AstGuard::verify("def f():\n    a, (b, c) = (1, (2, 3))\n    return c\n").passed);
}

#[test]
fn test_round12_match_len_single_and_multiline_parity() {
    let single_ok = r#"pub fn f(s: &str) -> &str { match s.len() { 8 => &s[6..8], _ => "" } }"#;
    let multi_ok = "pub fn f(s: &str) -> &str {\n    match s.len() {\n        8 => &s[6..8],\n        _ => \"\",\n    }\n}\n";
    assert!(
        AstGuard::verify(single_ok).passed,
        "single-line match s.len() arm must pass"
    );
    assert!(
        AstGuard::verify(multi_ok).passed,
        "multi-line match s.len() arm must pass"
    );

    let single_bad = r#"pub fn f(s: &str) -> &str { match s.len() { 6 => &s[0..8], _ => "" } }"#;
    let single_wrong = r#"pub fn f(s: &str, other: &str) -> &str { match other.len() { 8 => &s[6..8], _ => "" } }"#;
    assert_eq!(
        AstGuard::verify(single_bad).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );
    assert_eq!(
        AstGuard::verify(single_wrong).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );
}

#[test]
fn test_round12_dogfood_lookahead_min_and_while_to_vec() {
    let ok_lookahead = r#"
pub fn find_ident(tokens: &[&str], i: usize) -> String {
    let len = tokens.len();
    for k in (i + 1)..len.min(i + 4) {
        if !tokens[k].is_empty() {
            return tokens[k].to_string();
        }
    }
    String::new()
}
"#;
    assert!(
        AstGuard::verify(ok_lookahead).passed,
        "for k in (i + 1)..len.min(i + 4) must guard tokens[k]"
    );

    let bad_lookahead_wrong = r#"
pub fn find_wrong(tokens: &[&str], other: &[&str], i: usize) -> String {
    let len = tokens.len();
    for k in (i + 1)..len.min(i + 4) {
        return other[k].to_string();
    }
    String::new()
}
"#;
    assert_eq!(
        AstGuard::verify(bad_lookahead_wrong).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );

    let ok_while_tovec = r#"
pub fn strip_slashes(bytes: &[u8]) -> Vec<u8> {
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
        AstGuard::verify(ok_while_tovec).passed,
        "while k + 1 < len must guard both bytes[k]/out[k] and bytes[k + 1]/out[k + 1]"
    );

    let bad_tovec_unguarded =
        "pub fn bad(bytes: &[u8]) -> u8 { let out = bytes.to_vec(); out[0] }\n";
    assert_eq!(
        AstGuard::verify(bad_tovec_unguarded).violation,
        Some(ViolationKind::ArrayOutOfBounds)
    );
}

#[test]
fn test_round12_hunt_mutations_alias_chains_and_scope_leaks() {
    let hunt_cases = [
        // Expanded shrinking mutations in Rust & Python
        "pub fn f(xs: &mut Vec<i32>) -> i32 { if !xs.is_empty() { xs.retain(|_| false); return xs[0]; } 0 }\n",
        "pub fn f(xs: &mut Vec<i32>) -> i32 { if xs.len() >= 2 { xs.remove(0); return xs[1]; } 0 }\n",
        "pub fn f(xs: &mut Vec<i32>) -> i32 { if !xs.is_empty() { xs.swap_remove(0); return xs[0]; } 0 }\n",
        "pub fn f(xs: &mut Vec<i32>) -> i32 { if !xs.is_empty() { let _ = xs.split_off(0); return xs[0]; } 0 }\n",
        "pub fn f(xs: &mut Vec<i32>) -> i32 { if !xs.is_empty() { xs.resize(0, 0); return xs[0]; } 0 }\n",
        "def f(xs, v):\n    if xs:\n        xs.remove(v)\n        return xs[0]\n    return 0\n",
        // 2-hop alias chain mutation (`xs -> ys -> zs`, `zs.clear()`)
        "pub fn f(xs: &mut Vec<i32>) -> i32 {\n    let ys = xs;\n    let zs = ys;\n    if !xs.is_empty() {\n        zs.clear();\n        return xs[0];\n    }\n    0\n}\n",
        // JS & Python guard scope leaks after block exit
        "function f(xs) { if (xs.length) { let a = xs[0]; } return xs[0]; }\n",
        "def f(xs):\n    if xs:\n        a = xs[0]\n    return xs[0]\n",
    ];
    for code in hunt_cases {
        let rep = AstGuard::verify(code);
        assert_eq!(
            rep.violation,
            Some(ViolationKind::ArrayOutOfBounds),
            "Round 10 hunt bypass MUST be caught:\n{}\nGot: {:?}",
            code,
            rep
        );
    }
}
