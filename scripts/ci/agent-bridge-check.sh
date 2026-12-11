#!/usr/bin/env bash
# agent-bridge-check — Codex and Claude Code must discover the same skills.
#
# Claude Code discovers project skills at .claude/skills/. Codex discovers them
# at .agents/skills/. Each authored skill has exactly one resolving symlink:
#
#     .agents/skills/<name> -> ../../.claude/skills/<name>
#
# The gate rejects missing, dangling, foreign, or real-directory bridges and
# fails when either tree is absent or empty. Optional $1 is the tree root;
# regression fixtures use it to exercise trees outside the repository.
set -euo pipefail

root="${1:-.}"
claude_skills="$root/.claude/skills"
agents_skills="$root/.agents/skills"
fail=0
checked=0

err() { printf 'FAIL: %s\n' "$*" >&2; fail=1; }

[ -d "$claude_skills" ] || err "$claude_skills is missing (renamed?)"
[ -d "$agents_skills" ] || err "$agents_skills is missing (renamed?)"
[ "$fail" -eq 0 ] || exit 1

shopt -s nullglob

claude_set=()
for d in "$claude_skills"/*; do
    [ -d "$d" ] || { err "non-directory entry under $claude_skills: $d"; continue; }
    claude_set+=("$(basename "$d")")
done
agents_set=()
for d in "$agents_skills"/*; do
    agents_set+=("$(basename "$d")")
done

[ "${#claude_set[@]}" -gt 0 ] || err "no skills under $claude_skills — examining nothing"
[ "${#agents_set[@]}" -gt 0 ] || err "no skills under $agents_skills — examining nothing"
[ "$fail" -eq 0 ] || exit 1

for name in "${claude_set[@]}"; do
    checked=$((checked + 1))
    bridge="$agents_skills/$name"
    if [ ! -e "$bridge" ] && [ ! -L "$bridge" ]; then
        err "missing bridge: .agents/skills/$name (Codex would not see this skill)"
        continue
    fi
    if [ ! -L "$bridge" ]; then
        err ".agents/skills/$name is a real directory, not a symlink — point it at ../../.claude/skills/$name"
        continue
    fi
    if [ ! -e "$bridge" ]; then
        err ".agents/skills/$name is a dangling symlink"
        continue
    fi
    resolved="$(cd "$bridge" 2>/dev/null && pwd -P)" || {
        err ".agents/skills/$name does not resolve to a directory"
        continue
    }
    authored="$(cd "$claude_skills/$name" && pwd -P)"
    if [ "$resolved" != "$authored" ]; then
        err ".agents/skills/$name resolves to $resolved, not the authored skill at $authored"
    fi
done

for name in "${agents_set[@]}"; do
    checked=$((checked + 1))
    bridge="$agents_skills/$name"
    if [ ! -L "$bridge" ]; then
        err ".agents/skills/$name is a real entry, not a symlink"
        continue
    fi
    if [ ! -e "$bridge" ]; then
        err ".agents/skills/$name is a dangling symlink"
        continue
    fi
    case " ${claude_set[*]} " in
        *" $name "*) ;;
        *) err ".agents/skills/$name has no authored skill under $claude_skills" ;;
    esac
done

if [ "$checked" -eq 0 ]; then
    err "examined no skills (rename detection)"
    fail=1
fi

if [ "$fail" -ne 0 ]; then
    printf 'agent-bridge: FAILED (%d skill checks)\n' "$checked" >&2
    exit 1
fi
printf 'agent-bridge: OK (%d skills bridged)\n' "${#claude_set[@]}"
