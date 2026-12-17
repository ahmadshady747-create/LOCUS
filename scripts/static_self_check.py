#!/usr/bin/env python3
"""Static pre-delivery self-check for LOCUS when rustc/cargo are unavailable.

Checks all Rust files under src/ and tests/ for:
1. Unescaped literal newlines inside char/byte literals (e.g. `rfind('\n')` corrupted to multiline).
2. Invented/non-existent API identifiers (`AstGuard::check_code`, `guard::RuleId`).
3. Lexer & delimiter balance (`()`, `[]`, `{}`) respecting comments, raw strings, byte/char literals.
4. Duplicate `static` declarations and `Regex::new(r"...")` compilation in `src/guard/loop_bounds.rs`.
"""
import glob
import re
import sys


FORBIDDEN_TEST_APIS = [
    ("AstGuard::check_code", "Use AstGuard::verify(code) instead"),
    ("guard::RuleId", "Use locus_engine::types::ViolationKind instead"),
]


def check_file(path: str, errors: list[str]) -> None:
    s = open(path, encoding="utf-8").read()
    n = len(s)

    # 1. Check forbidden invented APIs in tests/
    if path.startswith("tests/"):
        for needle, hint in FORBIDDEN_TEST_APIS:
            if needle in s:
                errors.append(f"{path}: forbidden invented API `{needle}` ({hint})")

    # 2. Check literal newlines inside char/byte literals like rfind('\n') broken across lines
    for m in re.finditer(r"b?'\n'", s):
        ln = s[: m.start()].count("\n") + 1
        errors.append(f"{path}:{ln}: unescaped literal newline inside char/byte constant")

    # 3. Full Rust lexer + delimiter balance
    i = 0
    stack: list[tuple[str, int]] = []
    pairs = {")": "(", "]": "[", "}": "{"}
    while i < n:
        c = s[i]
        if c == "/" and i + 1 < n and s[i + 1] == "/":
            nl = s.find("\n", i)
            i = n if nl == -1 else nl + 1
            continue
        if c == "/" and i + 1 < n and s[i + 1] == "*":
            depth = 1
            i += 2
            while i < n and depth > 0:
                if s[i] == "/" and i + 1 < n and s[i + 1] == "*":
                    depth += 1
                    i += 2
                elif s[i] == "*" and i + 1 < n and s[i + 1] == "/":
                    depth -= 1
                    i += 2
                else:
                    i += 1
            if depth != 0:
                errors.append(f"{path}: unterminated block comment")
            continue
        if c == "r" or (c == "b" and i + 1 < n and s[i + 1] == "r"):
            j = i + (2 if c == "b" else 1)
            prev_ok = i == 0 or not (s[i - 1].isalnum() or s[i - 1] == "_")
            if prev_ok and j < n and s[j] in ("#", '"'):
                hashes = 0
                while j < n and s[j] == "#":
                    hashes += 1
                    j += 1
                if j < n and s[j] == '"':
                    j += 1
                    end_pat = '"' + "#" * hashes
                    end_idx = s.find(end_pat, j)
                    if end_idx == -1:
                        errors.append(f"{path}: unterminated raw string at byte {i}")
                        return
                    i = end_idx + len(end_pat)
                    continue
        if c == "b" and i + 1 < n and s[i + 1] == "'" and (i == 0 or not (s[i - 1].isalnum() or s[i - 1] == "_")):
            j = i + 2
            if j < n and s[j] == "\\":
                j += 2
                if j < n and s[j - 1] == "x":
                    j += 2
            else:
                j += 1
            if j >= n or s[j] != "'":
                ln = s[:i].count("\n") + 1
                errors.append(f"{path}:{ln}: malformed byte literal near {s[i:i+10]!r}")
                i += 2
                continue
            i = j + 1
            continue
        if c == '"':
            i += 1
            while i < n:
                if s[i] == "\\":
                    i += 2
                    continue
                if s[i] == '"':
                    i += 1
                    break
                i += 1
            else:
                errors.append(f"{path}: unterminated string")
                return
            continue
        if c == "'":
            if i + 2 < n and s[i + 1] == "\\":
                j = i + 3
                while j < n and j < i + 12 and s[j] != "'" and s[j] != "\n":
                    j += 1
                if j < n and s[j] == "'":
                    i = j + 1
                    continue
            elif i + 2 < n and s[i + 1] not in ("'", "\n") and s[i + 2] == "'":
                i += 3
                continue
            elif i + 2 < n and s[i + 1] == "\n" and s[i + 2] == "'":
                ln = s[:i].count("\n") + 1
                errors.append(f"{path}:{ln}: literal newline in char constant")
                i += 3
                continue
            i += 1
            continue
        if c in "([{":
            stack.append((c, i))
        elif c in ")]}":
            if not stack or stack[-1][0] != pairs[c]:
                ln = s[:i].count("\n") + 1
                errors.append(f"{path}:{ln}: unmatched {c!r}")
                return
            stack.pop()
        i += 1
    if stack:
        ch, pos = stack[-1]
        ln = s[:pos].count("\n") + 1
        errors.append(f"{path}:{ln}: unclosed {ch!r}")


def main() -> int:
    rs_files = sorted(glob.glob("src/**/*.rs", recursive=True) + glob.glob("tests/**/*.rs", recursive=True))
    errors: list[str] = []
    for f in rs_files:
        check_file(f, errors)

    static_total = 0
    regex_total = 0
    for target_rs in ["src/guard/loop_bounds.rs", "src/guard.rs", "src/guard/interval.rs"]:
        body = open(target_rs, encoding="utf-8").read()
        statics = re.findall(r"(?m)^static\s+([A-Z0-9_]+)\s*:", body)
        static_total += len(statics)
        seen = set()
        for st in statics:
            if st in seen:
                errors.append(f"{target_rs}: duplicate static {st}")
            seen.add(st)
        regex_pats = re.findall(r'Regex::new\(r"((?:[^"]|\\")*)"\)', body)
        regex_total += len(regex_pats)
        for idx, pat in enumerate(regex_pats):
            try:
                re.compile(pat)
            except re.error as e:
                errors.append(f"{target_rs}: regex #{idx} compile error: {e}")

    # Grep-level check that every pattern claimed for Round 15 appears in tests/round15_stress_regression_hunt_tests.rs
    r15_path = "tests/round15_stress_regression_hunt_tests.rs"
    r15_txt = open(r15_path, encoding="utf-8").read()
    required_patterns = [
        "def compute_mean(xs: list) -> float:",
        "return sum(xs) / len(xs) if xs else 0.0",
        "d = y;",
        "let d = y;",
        "d -= d;",
        "d %= y;",
        "i += 1;",
        "i -= 1;",
        "let (i, _) = (999, 0);",
        "[xs, ys] = [ys, xs];",
        "std::mem::swap(&mut ys, &mut zs);",
        "let is_doc = i < len && (bytes[i] == b'/' || bytes[i] == b'!');",
    ]
    for pat in required_patterns:
        if pat not in r15_txt:
            errors.append(f"{r15_path}: missing claimed pattern `{pat}`")

    r16_path = "tests/round16_max_clamp_and_final_audit_tests.rs"
    r16_txt = open(r16_path, encoding="utf-8").read()
    r16_patterns = [
        "const ratio = x / Math.max(1, count);",
        "hash % arr.len().max(1)",
        "return x / max(1, count)",
        "d = max(1, count)",
        ".max(f32::EPSILON)",
        "let mut d = y.max(1);",
    ]
    for pat in r16_patterns:
        if pat not in r16_txt:
            errors.append(f"{r16_path}: missing claimed pattern `{pat}`")

    r17_path = "tests/round17_bound_max_clamp_single_line_tests.rs"
    r17_txt = open(r17_path, encoding="utf-8").read()
    r17_patterns = [
        "pub fn f(x: f64, count: f64) -> f64 { let d = count.max(1.0); x / d }",
        "function f(x, count) { const d = Math.max(1, count); return x / d; }",
        "function f(x, count) { let d = Math.max(1, count); return x / d; }",
        "function f(x, count) { var d = Math.max(1, count); return x / d; }",
    ]
    for pat in r17_patterns:
        if pat not in r17_txt:
            errors.append(f"{r17_path}: missing claimed pattern `{pat}`")

    total_pats = len(required_patterns) + len(r16_patterns) + len(r17_patterns)
    print(f"static_self_check: checked {len(rs_files)} .rs files, {static_total} statics, {regex_total} regexes, {total_pats} claimed patterns -> {len(errors)} error(s)")
    for e in errors:
        print("  ERROR:", e)
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
