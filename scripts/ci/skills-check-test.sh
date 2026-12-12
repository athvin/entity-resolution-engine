#!/usr/bin/env bash
# Regression tests for the skill gate's warning, YAML, and verdict behavior.
set -euo pipefail

SCRIPT="${1:-scripts/skills-check.sh}"
[ -f "$SCRIPT" ] || {
    printf 'skills-check-test: cannot find %s (run from the repository root)\n' "$SCRIPT" >&2
    exit 2
}

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

pass=0
fail=0
ok() {
    pass=$((pass + 1))
    printf '  PASS  %s\n' "$1"
}
no() {
    fail=$((fail + 1))
    printf '  FAIL  %s\n' "$1" >&2
    [ -n "${2:-}" ] && printf '        %s\n' "$2" >&2
    return 0
}

extract() { sed -n "/^$1()/,/^}/p" "$SCRIPT"; }

piped_q=$(grep -n '| *grep -q' "$SCRIPT" | grep -v "printf '%s' \"\$desc\"" | grep -cv 'head -3' || true)
if [ "${piped_q:-0}" -eq 0 ]; then
    ok "no unbounded writer is piped into 'grep -q' in $SCRIPT"
else
    no "an unbounded writer is piped into 'grep -q' in $SCRIPT" \
        "$(grep -n '| *grep -q' "$SCRIPT" | grep -v "printf '%s' \"\$desc\"" | grep -v 'head -3')"
fi

if [ -z "$(extract warn)" ]; then
    no "warn() not found in $SCRIPT — was it renamed?"
elif extract warn | grep 'fail=1' >/dev/null; then
    no "warn() sets fail=1 — a warning that fails the gate is an error" "$(extract warn)"
else
    ok "warn() reports without failing the gate"
fi

cap_line=$(grep -n 'from the 1024 cap' "$SCRIPT" | head -1 || true)
if [ -z "$cap_line" ]; then
    no "the description-headroom check is gone from $SCRIPT"
elif printf '%s' "$cap_line" | grep 'err ' >/dev/null; then
    no "the headroom check calls err, not warn" "$cap_line"
else
    ok "the description-headroom check calls warn, not err"
fi

if grep -q 'err "\$slug: description is \${#desc} chars (max 1024)"' "$SCRIPT"; then
    ok "the hard 1024-char cap is still an error"
else
    no "the hard 1024-char cap no longer calls err"
fi

if [ -z "$(extract desc_truncated_by_yaml_comment)" ]; then
    no "desc_truncated_by_yaml_comment() not found in $SCRIPT — was it renamed?"
else
    eval "$(extract desc_truncated_by_yaml_comment)"
    yaml_bad=""
    for s in 'board — the surface for user-owned project #2 "Product Roadmap" and the scope' \
        'closes #823' \
        'trailing #'; do
        desc_truncated_by_yaml_comment "$s" || yaml_bad="$yaml_bad
    missed: $s"
    done
    for s in 'the C# comparison level' \
        'a tag#value pair' \
        'Explains the board. Use when asked what is on it.' \
        ''; do
        if desc_truncated_by_yaml_comment "$s"; then
            yaml_bad="$yaml_bad
    false positive: $s"
        fi
    done
    if [ -n "$yaml_bad" ]; then
        no "desc_truncated_by_yaml_comment() does not discriminate" "$yaml_bad"
    else
        ok "desc_truncated_by_yaml_comment() flags ' #' and only ' #'"
    fi
fi

if grep -q 'desc_truncated_by_yaml_comment "\$desc"' "$SCRIPT" &&
    grep -A1 'if desc_truncated_by_yaml_comment "\$desc"; then' "$SCRIPT" | grep 'err ' >/dev/null; then
    ok "the YAML-comment rule is wired into the lint as an error"
else
    no "the YAML-comment rule is not called from the lint, or no longer calls err"
fi

if [ -z "$(extract frontmatter_scalar_breaks_yaml)" ]; then
    no "frontmatter_scalar_breaks_yaml() not found in $SCRIPT — was it renamed?"
else
    eval "$(extract frontmatter_scalar_breaks_yaml)"
    strict_bad=""
    while IFS= read -r s; do
        [ -n "$s" ] || continue
        frontmatter_scalar_breaks_yaml "$s" || strict_bad="$strict_bad
    missed: $s"
    done <<'STRICT_FLAG'
and two traps: cost-allocation tags never backfill
the rewrite step, `mode: partial` and the planner stubs
why `output: 'export'` and `ensureStatic` are unavailable
the gate cannot mechanise: whether a sentence survives
Read-only: it reports findings and never edits the skill.
[pr-number-or-url] [AUTO_MERGE=true|false] [WATCH_WINDOW=30m]
a value that ends in a colon:
{a, b} with trailing text
STRICT_FLAG
    while IFS= read -r s; do
        [ -n "$s" ] || continue
        if frontmatter_scalar_breaks_yaml "$s"; then
            strict_bad="$strict_bad
    false positive: $s"
        fi
    done <<'STRICT_PASS'
[issue-number]
[dev|prod]
<what the skill should do, or findings to apply>
Explains the design language — the Tailwind v4 CSS-first tokens in globals.css
see https://example.com/x for the rest
"a quoted scalar: with a colon is legal"
'single quoted: also legal'
[a, [b]]
a:b with no space is a legal plain scalar
true
STRICT_PASS
    if frontmatter_scalar_breaks_yaml ""; then
        strict_bad="$strict_bad
    false positive: the empty value"
    fi
    if [ -n "$strict_bad" ]; then
        no "frontmatter_scalar_breaks_yaml() does not discriminate" "$strict_bad"
    else
        ok "frontmatter_scalar_breaks_yaml() flags unparseable plain scalars and only those"
    fi
fi

if [ -z "$(extract frontmatter_keys)" ]; then
    no "frontmatter_keys() not found in $SCRIPT — was it renamed?"
else
    eval "$(extract frontmatter_keys)"
    printf -- '---\nname: house\ndescription: d\nargument-hint: [x]\nmetadata:\n  version: 1.1.1\n---\n\nbody\n' >"$tmp/keys.md"
    got=$(frontmatter_keys "$tmp/keys.md" | tr '\n' ' ')
    if [ "$got" = "name description argument-hint metadata " ]; then
        ok "frontmatter_keys() returns top-level keys only"
    else
        no "frontmatter_keys() returned the wrong set" "got '$got'"
    fi
fi

if grep -q 'frontmatter_scalar_breaks_yaml "\$fm_val"' "$SCRIPT" &&
    grep -A1 'if frontmatter_scalar_breaks_yaml "\$fm_val"; then' "$SCRIPT" | grep 'err ' >/dev/null; then
    ok "the strict-YAML rule is wired into the lint as an error"
else
    no "the strict-YAML rule is not called from the lint, or no longer calls err"
fi

if grep -q 'done < <(frontmatter_keys "\$skill_md")' "$SCRIPT"; then
    ok "the strict-YAML rule iterates every frontmatter key"
else
    no "the strict-YAML rule no longer iterates frontmatter_keys"
fi

stubbed="$tmp/skills-check-stubbed.sh"
awk '
    /^case "\$\{1:-all\}" in$/ { print "run_regen() { note \"regen stubbed by skills-check-test\"; }" }
    { print }
' "$SCRIPT" >"$stubbed"
stub_count=$(grep -cF 'run_regen() { note "regen stubbed by skills-check-test"; }' "$stubbed" || true)
if [ "${stub_count:-0}" -eq 1 ]; then
    ok "the regen stub was inserted exactly once"
else
    no "the regen stub was not inserted" "found ${stub_count:-0}"
fi

if [ "${stub_count:-0}" -eq 1 ]; then
    regen_out=$(bash "$stubbed" regen 2>&1) || true
    bare=$(printf '%s\n' "$regen_out" | grep -cFx 'skills-check: ok' || true)
    if [ "${bare:-0}" -eq 0 ]; then
        ok "regen does NOT print a bare 'skills-check: ok'"
    else
        no "regen printed a bare 'skills-check: ok'" "$(printf '%s' "$regen_out" | tail -3)"
    fi

    if [ "$(printf '%s\n' "$regen_out" | grep -c "make skills-check" || true)" -gt 0 ]; then
        ok "regen names the real gate in its own output"
    else
        no "regen does not name the real gate" "$(printf '%s' "$regen_out" | tail -3)"
    fi

    lint_out=$(bash "$SCRIPT" lint 2>&1) || true
    if [ "$(printf '%s\n' "$lint_out" | grep -c 'skills-check: ok (lint)' || true)" -gt 0 ]; then
        ok "a checking arm still passes, and the verdict names the stage"
    else
        no "the 'lint' arm no longer reports 'ok (lint)'" "$(printf '%s' "$lint_out" | tail -5)"
    fi
fi

printf '\nskills-check-test: %s passed, %s failed\n' "$pass" "$fail"
[ "$fail" -eq 0 ] || exit 1
