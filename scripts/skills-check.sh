#!/usr/bin/env bash
# The agent-skill gate. Two modes, split by what their output derives from —
# which is what makes the gate correct rather than decorative.
#
#   lint   Validates the skills themselves against the Agent Skills authoring
#          rules (frontmatter limits, body size, one-level references, resolving
#          links, an evals.md per skill). Pure shell: no cargo, no node, no
#          network. This mode MUST run on skills-only PRs, which is why CI puts
#          it in a job that does not gate on `detect`.
#
#   regen  Rewrites the GENERATED blocks inside skill reference files from the
#          source of truth (entities/, the crate tree, the workflows and the
#          frontend config) and reports any drift. Needs the
#          repo, not a toolchain. Generated content derives from CODE, so it can
#          only go stale when code changes — and a code change always runs the
#          full gate.
#
# Why generated blocks exist at all: `entity-framework/SKILL.md` claimed "25
# entities" while the tree held 30. Hand-written counts in this repo rot within
# days, so no skill states a count in prose; counts live here.
#
# Usage: skills-check.sh [lint|regen|check|all]
#   lint  = authoring rules
#   check = regen + fail on drift (what CI runs)
#   all   = lint + check (what `make skills-check` runs)

set -euo pipefail

# Pin collation. Every generated block is built by piping `find` through `sort`,
# and some of those sorts compare PATHS — `entities/webhook/entity.yaml` against
# `entities/webhook_delivery/entity.yaml` differ at `/` (0x2F) versus `_` (0x5F).
# Under LC_ALL=C the `/` sorts first, which is what is committed and what CI
# (a C locale) regenerates. Under a UTF-8 locale punctuation drops to a lower
# collation level, so the comparison falls through to `d` versus `e` and
# `webhook_delivery` sorts first instead.
#
# Without this the gate's verdict depends on the developer's locale: `make check`
# reported a two-line `entities-index.md` diff on a macOS en_US.UTF-8 shell while
# CI was clean. That is a false-POSITIVE generator — the mirror of this repo's
# false-green rule, and worse in one way, because the obvious response is to
# commit the reordered file, which makes CI stale instead. One tree, one answer.
export LC_ALL=C

repo_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$repo_root"

skills_dir=".claude/skills"
fail=0

red() { printf '\033[31m%s\033[0m\n' "$*"; }
note() { printf '  %s\n' "$*"; }
err() {
	red "FAIL $*"
	fail=1
}

# `err` for a caller whose STDOUT is a generated payload. `run_regen` runs every
# generator as `gen_x >"$tmp"`, so a generator that reports its own failure
# through `err` writes the words "FAIL regen: …" INTO the reference and splices
# them in as content — a corrupted block, committed, with the gate green on the
# next run because the file now matches the generator. Observed exactly once,
# which was enough. Diagnose on stderr; leave stdout empty so `splice` refuses.
err_quiet() {
	red "FAIL $*" >&2
	fail=1
}

# A finding that is true but must not fail the gate. The description cap is the
# only user: most skills already sit inside the warning band, so erroring would
# fail a clean tree, and the point is to be told BEFORE the edit that breaches
# it rather than by a red PR afterwards.
#
# Note this writes to STDOUT, unlike `err_quiet` above. That is safe only
# because no generator calls it: a warning spliced into a generated block would
# be the same corruption that function exists to prevent.
warn_count=0
warn() {
	printf '  warning: %s\n' "$*"
	((warn_count += 1)) || true
}

# A gate that dies silently reads exactly like a gate that passed. `pipefail`
# plus a `find` over a directory that happens not to exist is enough to do it,
# so name the line instead of exiting mute.
trap 'red "skills-check: aborted unexpectedly at line $LINENO"; exit 1' ERR

# `find` over a path that may not exist returns non-zero, and under `pipefail`
# that aborts the script. Entities legitimately have no `delete/` directory.
count_sql() {
	if [[ -d $1 ]]; then
		find "$1" -name '*.sql' | wc -l | tr -d ' '
	else
		echo 0
	fi
}

# ---------------------------------------------------------------------------
# lint
# ---------------------------------------------------------------------------

# Read one top-level scalar out of a SKILL.md frontmatter block. Values may be
# folded across continuation lines (a long `description:` usually is), so a
# continuation is any following line that is indented and not itself a key.
frontmatter_value() {
	local file=$1 key=$2
	awk -v key="$key" '
		NR == 1 && $0 != "---" { exit }
		NR == 1 { infm = 1; next }
		infm && $0 == "---" { exit }
		!infm { next }
		$0 ~ "^" key ":" {
			sub("^" key ": *", "")
			buf = $0
			found = 1
			next
		}
		found && /^[a-z_-]+:/ { found = 0 }
		found && /^[[:space:]]+[^[:space:]]/ {
			sub(/^[[:space:]]+/, " ")
			buf = buf $0
		}
		END { if (buf != "") print buf }
	' "$file"
}

# Every TOP-LEVEL key in a SKILL.md frontmatter block, one per line. Leading
# whitespace is what excludes a nested mapping's keys, so `stageshow`'s
# `metadata:` block contributes `metadata` and not `version`.
frontmatter_keys() {
	awk 'NR == 1 && $0 != "---" { exit }
	     NR == 1 { infm = 1; next }
	     infm && $0 == "---" { exit }
	     infm && /^[A-Za-z][A-Za-z0-9_-]*:/ { sub(/:.*/, ""); print }' "$1"
}

# A ` #` inside an unquoted YAML scalar opens a comment, so the value ENDS
# there — silently, with no parse error, in every YAML reader. `project-board`
# carried `user-owned project #2 "Product Roadmap"` and lost 872 of its 989
# characters: its whole trigger vocabulary and all four routing clauses, in both
# Claude Code and Codex. `frontmatter_value` reads the raw line, which is why
# the cap check and the description-budget table both reported the full length
# while the model was being shown a 117-character stub.
#
# Its own function so `skills-check-test.sh` can lift it and feed it both sides.
# The risk this rule carries is a predicate that quietly stops matching, and a
# rule that matches nothing is indistinguishable from a clean tree.
desc_truncated_by_yaml_comment() {
	[[ $1 == *' #'* ]]
}

# The sibling of the rule above, one character apart and the more expensive of
# the two: a ` #` truncates a value, this drops the whole SKILL.md.
#
# A `: ` inside an UNQUOTED plain scalar is not text, it is a parse error — YAML
# cannot distinguish it from a nested mapping key. The three agents that read
# these files disagree about it, which is why it survived so long: Claude Code
# and Codex both accept it, and Kimi Code CLI — a separate binary from
# `codex --profile kimi`, reading the same `.agents/skills/` bridge — rejects the
# file and loads nothing. A skill can be bridged correctly and still be
# invisible in one of the three agents.
#
# Deliberately NOT a YAML parser — reimplementing one in bash would be the
# bigger risk. It covers the shapes that actually break a plain scalar:
#
#   - it contains `: `, or ends in `:`
#   - it opens a flow collection that is not the whole value:
#     `argument-hint: [a] [b]` is two juxtaposed sequences
#
# A quoted scalar is legal whatever it holds, so that returns false first. The
# bracket walk tracks depth rather than finding the first `]`, so a legitimately
# nested `[a, [b]]` is not failed; a bracket inside a quoted string inside a
# flow collection would still fool it, and no frontmatter here is that shape.
#
# Its own function so skills-check-test.sh can lift it and feed it both sides.
frontmatter_scalar_breaks_yaml() {
	local v=$1
	# No value means a block mapping follows (`metadata:`), not a scalar.
	[[ -n $v ]] || return 1
	# A quoted scalar may contain anything, including the above.
	case $v in
	'"'* | "'"*) return 1 ;;
	esac
	[[ $v == *': '* ]] && return 0
	[[ $v == *: ]] && return 0
	case $v in
	\[* | \{*)
		local i ch depth=0 closed=-1
		for ((i = 0; i < ${#v}; i++)); do
			ch=${v:$i:1}
			case $ch in
			'[' | '{') depth=$((depth + 1)) ;;
			']' | '}')
				depth=$((depth - 1))
				((depth > 0)) || { closed=$i; break; }
				;;
			esac
		done
		((closed < 0)) && return 0
		[[ ${v:$((closed + 1))} =~ [^[:space:]] ]] && return 0
		;;
	esac
	return 1
}

# Body = everything after the closing frontmatter delimiter.
body_line_count() {
	awk 'NR==1 && $0=="---" { infm=1; next }
	     infm && $0=="---" { infm=0; started=1; next }
	     started { n++ }
	     END { print n+0 }' "$1"
}

# Every relative markdown link target in a file, one per line.
relative_links() {
	grep -oE '\]\([^)#][^)]*\)' "$1" 2>/dev/null |
		sed -e 's/^](//' -e 's/)$//' |
		grep -vE '^(https?|mailto):' || true
}

lint_one_skill() {
	local dir=$1 name slug desc body_lines
	slug=$(basename "$dir")
	local skill_md="$dir/SKILL.md"

	# A vendored third-party skill (the agent-skills standard, "Vendored skills") is
	# kept byte-identical to its pinned upstream commit so a refresh is a plain
	# re-copy. The house authoring rules (evals.md, linked references, TOCs) are
	# not applied to it; its provenance record is checked instead.
	if [[ -f $dir/VENDORED.md ]]; then
		local field
		[[ -f $skill_md ]] || err "$slug: vendored skill has no SKILL.md"
		for field in Source Commit License Refresh Doing; do
			grep -qE "^\*\*$field:\*\*" "$dir/VENDORED.md" ||
				err "$slug: VENDORED.md has no '**$field:**' line"
		done
		return
	fi

	if [[ ! -f $skill_md ]]; then
		err "$slug: no SKILL.md"
		return
	fi

	# --- frontmatter ---------------------------------------------------------
	if [[ $(head -1 "$skill_md") != "---" ]]; then
		err "$slug: SKILL.md must open with '---' on line 1"
		return
	fi
	if [[ $(awk 'NR>1 && $0=="---" {print "y"; exit}' "$skill_md") != "y" ]]; then
		err "$slug: frontmatter is never closed with '---'"
		return
	fi

	name=$(frontmatter_value "$skill_md" name)
	desc=$(frontmatter_value "$skill_md" description)

	if [[ -z $name ]]; then
		err "$slug: frontmatter has no 'name'"
	else
		# The open spec requires name == directory name; Claude Code resolves
		# the slash command from one or the other, so a mismatch is ambiguous.
		[[ $name == "$slug" ]] || err "$slug: name '$name' != directory '$slug'"
		((${#name} <= 64)) || err "$slug: name is ${#name} chars (max 64)"
		[[ $name =~ ^[a-z0-9-]+$ ]] || err "$slug: name must be lowercase letters, digits and hyphens"
		case $name in
		*claude* | *anthropic*) err "$slug: name contains a reserved word" ;;
		esac
	fi

	if [[ -z $desc ]]; then
		err "$slug: frontmatter has no 'description'"
	else
		((${#desc} <= 1024)) || err "$slug: description is ${#desc} chars (max 1024)"
		# The cap is a cliff, and routing tails are what walk a description up to
		# it: every audit that closes an overlap appends "For X see y" to BOTH
		# sides, so unrelated work converges on the same line. Warn while there
		# is still room to trim deliberately, instead of discovering the limit as
		# a failed gate on an unrelated change.
		if ((${#desc} <= 1024)) && ((${#desc} > 964)); then
			warn "$slug: description is ${#desc} chars, $((1024 - ${#desc})) from the 1024 cap — trim before adding another routing tail"
		fi
		# First person in a description is injected into the system prompt and
		# measurably hurts discovery.
		if printf '%s' "$desc" | grep -iE '(^| )(I |I'\''m|I can|we can|you can use this)' >/dev/null; then
			err "$slug: description must be third person (no 'I'/'you can use this')"
		fi
		# The cap above bounds how much of the description is too much. This one
		# bounds how much of it EXISTS: see desc_truncated_by_yaml_comment.
		if desc_truncated_by_yaml_comment "$desc"; then
			err "$slug: description contains ' #', which YAML reads as a comment — every character after it is discarded before the model sees it; reword (\"project number 2\") or quote the whole scalar"
		fi
	fi

	# Every top-level scalar, not only `description`: `argument-hint` needs the
	# same YAML validation even though no other rule here reads it.
	local fm_key fm_val
	while IFS= read -r fm_key; do
		[[ -n $fm_key ]] || continue
		fm_val=$(frontmatter_value "$skill_md" "$fm_key")
		if frontmatter_scalar_breaks_yaml "$fm_val"; then
			err "$slug: frontmatter '$fm_key' is not valid YAML — an unquoted plain scalar may not contain ': ' or end in ':', and a flow sequence must be the whole value. Claude Code and Codex tolerate it; Kimi Code CLI drops the entire skill. Reword it (' — ' reads the same), or quote the scalar."
		fi
	done < <(frontmatter_keys "$skill_md")

	# --- body size -----------------------------------------------------------
	body_lines=$(body_line_count "$skill_md")
	((body_lines < 500)) || err "$slug: SKILL.md body is $body_lines lines (max 500)"

	# --- evals ---------------------------------------------------------------
	if [[ ! -f $dir/evals.md ]]; then
		err "$slug: no evals.md (three scenarios required)"
	else
		local scenarios
		scenarios=$(grep -cE '^## ' "$dir/evals.md" || true)
		((scenarios >= 3)) || err "$slug: evals.md has $scenarios scenarios (minimum 3)"
	fi

	# --- links ---------------------------------------------------------------
	local f target path
	while IFS= read -r f; do
		[[ -n $f ]] || continue
		while IFS= read -r target; do
			[[ -n $target ]] || continue
			case $target in
			*\\*) err "$slug: ${f#"$dir/"} links with a backslash path ('$target')" ;;
			esac
			# Test the path without any `#fragment`, but report what was
			# written — a link to a heading in another file is legitimate.
			path=${target%%#*}
			[[ -n $path ]] || continue
			if [[ ! -e $(dirname "$f")/$path ]]; then
				err "$slug: ${f#"$dir/"} links to a missing file ('$target')"
			fi
		done < <(relative_links "$f")
	done < <(find "$dir" -name '*.md' -type f | sort)

	# --- reference depth -----------------------------------------------------
	# Claude partially reads files reached through another reference, so every
	# reference must hang directly off SKILL.md. A reference linking to a
	# sibling reference is the shape that breaks.
	#
	# All three spellings of that link have to be caught. This rule used to test
	# only the `references/`-prefixed forms, which missed the one an author is
	# actually most likely to write: from inside `references/`, the natural way
	# to point at a sibling is its bare filename.
	if [[ -d $dir/references ]]; then
		local base rel
		while IFS= read -r f; do
			base=$(basename "$f")
			while IFS= read -r target; do
				[[ -n $target ]] || continue
				rel=${target%%#*}            # drop any #fragment
				[[ -n $rel ]] || continue    # a bare #anchor is same-file
				rel=${rel#./}
				case $rel in
				references/*)
					# `references/x.md` or `./references/x.md`
					err "$slug: ${f#"$dir/"} links to a sibling reference ('$target') — references must be one level deep from SKILL.md"
					;;
				../*)
					# Upward — `../SKILL.md` is legitimate and worth encouraging.
					;;
				*/*)
					# Some other nested path; the missing-file check covers it.
					;;
				"$base")
					# A self-link, e.g. to one of this file's own headings.
					;;
				*)
					# No slash at all: a bare filename resolves inside this same
					# references/ directory, so it is a sibling link.
					err "$slug: ${f#"$dir/"} links to a sibling reference ('$target') — references must be one level deep from SKILL.md"
					;;
				esac
			done < <(relative_links "$f")
		done < <(find "$dir/references" -name '*.md' -type f | sort)

		# The other half of "one level deep": every reference must actually hang
		# off SKILL.md. A reference nothing links to is unreachable — Claude
		# never loads it, so it goes stale invisibly while still reading like
		# documentation. Only the no-sibling half of this rule was enforced
		# before, so the orphan half had never been checked.
		while IFS= read -r f; do
			if ! grep -qF "](references/$(basename "$f"))" "$dir/SKILL.md"; then
				err "$slug: references/$(basename "$f") is not linked from SKILL.md — an unreachable reference is never read"
			fi
		done < <(find "$dir/references" -name '*.md' -type f | sort)

		# --- table of contents on long references ---------------------------
		while IFS= read -r f; do
			local lines
			lines=$(wc -l <"$f" | tr -d ' ')
			if ((lines > 100)) && ! grep -qE '^## Contents' "$f"; then
				err "$slug: ${f#"$dir/"} is $lines lines and needs a '## Contents' table of contents"
			fi
		done < <(find "$dir/references" -name '*.md' -type f | sort)
	fi
}

run_lint() {
	echo "skills-check: lint"
	local found=0 dir
	for dir in "$skills_dir"/*/; do
		[[ -d $dir ]] || continue
		found=$((found + 1))
		lint_one_skill "${dir%/}"
	done
	# A gate that silently examines nothing is worse than no gate: the same
	# rename-detection reasoning as check-bff-authz.mjs.
	if ((found == 0)); then
		red "FAIL skills-check examined 0 skills — is $skills_dir still the right path?"
		exit 2
	fi
	if ((warn_count > 0)); then
		note "examined $found skills, $warn_count warning(s)"
	else
		note "examined $found skills"
	fi
}

# ---------------------------------------------------------------------------
# generators
# ---------------------------------------------------------------------------

gen_entities_index() {
	local total statements
	total=$(find entities -name entity.yaml | wc -l | tr -d ' ')
	statements=$(find entities -name '*.sql' | wc -l | tr -d ' ')
	echo "**${total} entities, ${statements} declared statements.**"
	echo
	echo "| Entity | Relation | Store | Key | Natural key | History |"
	echo "|---|---|---|---|---|---|"
	local f
	for f in $(find entities -name entity.yaml | sort); do
		local prefix=""
		[[ $f != entities/erweb/* ]] || prefix="erweb."
		awk -v prefix="$prefix" '
			/^name:/        { sub(/^name: */, ""); name = $0 }
			/^relation:/    { sub(/^relation: */, ""); rel = $0 }
			/^key:/         { sub(/^key: */, ""); key = $0 }
			/^natural_key:/ { sub(/^natural_key: */, ""); nk = $0 }
			/^  stores:/    { sub(/^  stores: */, ""); st = $0 }
			/^  history:/   { sub(/^  history: */, ""); hist = $0 }
			END {
				gsub(/[\[\]"]/, "", key); gsub(/[\[\]"]/, "", nk); gsub(/[\[\]"]/, "", st)
				nkcell = (nk == "") ? "—" : "`" nk "`"
				hist = (hist == "true") ? "yes" : "—"
				printf "| `%s` | `%s` | %s | `%s` | %s | %s |\n", name, prefix rel, st, key, nkcell, hist
			}
		' "$f"
	done
	echo
	echo "Declared statements per entity and operation:"
	echo
	echo "| Entity | create | read | update | delete |"
	echo "|---|---|---|---|---|"
	local d ent c r u x
	for d in $(find entities -name entity.yaml | sort); do
		ent=$(dirname "$d")
		c=$(count_sql "$ent/create")
		r=$(count_sql "$ent/read")
		u=$(count_sql "$ent/update")
		x=$(count_sql "$ent/delete")
		if ((c + r + u + x > 0)); then
			printf '| `%s` | %s | %s | %s | %s |\n' "$(basename "$ent")" "$c" "$r" "$u" "$x"
		fi
	done
}

gen_crate_map() {
	local count
	count=$(find rust/crates -maxdepth 1 -mindepth 1 -type d | wc -l | tr -d ' ')
	echo "**${count} crates.** The cargo workspace root is \`rust/\`, not the repo root."
	echo
	echo "| Crate | Purpose |"
	echo "|---|---|"
	local d name src line
	for d in $(find rust/crates -maxdepth 1 -mindepth 1 -type d | sort); do
		name=$(basename "$d")
		src="$d/src/lib.rs"
		[[ -f $src ]] || src="$d/src/main.rs"
		line=""
		if [[ -f $src ]]; then
			# The crate's own summary is its leading `//!` block. Accumulate
			# until the first sentence ends, so a purpose that wraps across
			# two lines doesn't get cut mid-clause.
			# Stop at a line-ending period, not at any period: section and
			# version tokens (`S4.7`, `0.1.2`) are full of interior dots.
			line=$(awk '
				/^\/\/!/ {
					s = $0
					sub(/^\/\/![[:space:]]?/, "", s)
					if (s == "" && buf == "") next
					if (s == "") { print buf; exit }
					buf = (buf == "") ? s : buf " " s
					n++
					if (s ~ /\.$/ || n >= 4) { print buf; exit }
					next
				}
				buf != "" { print buf; exit }
			' "$src")
			# Keep the first sentence only, and normalise table-breaking pipes.
			line=${line%%. *}
			line=${line%.}
			line=${line//|/\\|}
		fi
		[[ -n $line ]] || line=$(awk -F'"' '/^description *=/ { print $2; exit }' "$d/Cargo.toml" 2>/dev/null || true)
		[[ -n $line ]] || line="—"
		printf '| `%s` | %s |\n' "$name" "$line"
	done
	echo
	echo "Pinned versions that carry a reason (from \`rust/Cargo.toml\`):"
	echo
	echo '```toml'
	grep -E '^(rust-version|edition) *=' rust/Cargo.toml || true
	grep -E '^(duckdb|arrow|axum|tower|utoipa|tokio-postgres|tokio-postgres-rustls|rustls|sqlparser|thiserror|anyhow|reqwest) *=' rust/Cargo.toml || true
	echo '```'
	echo
	echo "## Workspace lints"
	echo
	echo "The policy, from \`[workspace.lints]\` and applied per crate via"
	echo "\`[lints] workspace = true\`:"
	echo
	echo '```toml'
	grep -E '^(unsafe_code|all|pedantic) *=' rust/Cargo.toml || true
	echo '```'
	echo
	echo "Every \`allow\` and the comment that justifies it. The reason is the"
	echo "comment in \`Cargo.toml\`, so an allow added without one shows up here as"
	echo "a blank cell:"
	echo
	echo "| Allowed | Why |"
	echo "|---|---|"
	# One row per comment block: an allow's reason is the comment above it, and
	# consecutive allows under one comment share it. Deriving the pairing rather
	# than restating the table in prose is the point — an allow added to
	# Cargo.toml lands here, and one added without a comment lands here visibly
	# unexplained.
	awk '
		/^\[workspace\.lints\.clippy\]/ { inblk = 1; next }
		inblk && /^\[/                  { inblk = 0 }
		!inblk                          { next }
		function flush() {
			if (keys != "") { printf "| %s | %s |\n", keys, why }
			keys = ""
		}
		/^#/ {
			s = $0
			sub(/^#[[:space:]]?/, "", s)
			if (keys != "") { flush(); why = "" }
			why = (why == "") ? s : why " " s
			next
		}
		/^[a-z_]+ *= *"allow"/ {
			keys = (keys == "") ? "`" $1 "`" : keys ", `" $1 "`"
			next
		}
		END { flush() }
	' rust/Cargo.toml
}

# The composition of `make check`, derived from the `check:` target rather than
# copied from it. The skill body said `fmt + lint + entities-check + test` for
# as long as that was true and kept saying it after `doc` and `skills-check`
# were added — the step list is exactly the kind of fact that drifts silently,
# because nothing fails when prose and Makefile disagree.
gen_rust_gates() {
	local prereqs step recipe pg
	prereqs=$(awk -F: '/^check:/ { print $2; exit }' Makefile)
	# shellcheck disable=SC2086 # deliberate word splitting into the step list
	set -- $prereqs
	printf '**`make check` = %s** — the `check:` target'"'"'s prerequisites, in order.\n' "$(
		printf '%s + ' "$@" | sed 's/ + $//'
	)"
	echo
	echo "| Step | Command |"
	echo "|---|---|"
	for step in "$@"; do
		recipe=$(awk -v t="$step" '
			$0 ~ "^"t":" { grab = 1; next }
			grab && /^\t/ { s = $0; sub(/^\t/, "", s); print s; next }
			grab          { exit }
		' Makefile | paste -sd';' - | sed 's/;/; /g')
		printf '| `%s` | `%s` |\n' "$step" "$recipe"
	done
	echo
	pg=$(grep -lF 'ER_TEST_PG_DSN' rust/crates/*/tests/*.rs 2>/dev/null | wc -l | tr -d ' ')
	printf '**%s test files read `ER_TEST_PG_DSN`** and self-skip without it.\n' "$pg"
}

# The invariant column for one E0xx code, out of the design doc's table.
# Long entries are clipped at a word boundary — these are signposts to the full
# rule, not a replacement for it.
gen_required_checks() {
	echo "Branch protection is repository configuration, not a file in the tree, so"
	echo "the required set cannot be derived here. What *is* derived: every job, the"
	echo "display name that becomes its status-check context, its timeout, and its"
	echo "\`if:\` condition verbatim — a job gated off pull requests can never be a"
	echo "required check. A \`detect\`-gated job reports \`skipped\`, which branch"
	echo "protection accepts as satisfied; that is the whole reason the pattern"
	echo "exists instead of a workflow-level \`paths:\` filter."
	echo
	echo "A context below containing \`\${{ matrix.* }}\` is a MATRIX job, and its"
	echo "per-leg names (\`plan (core)\`, …) **cannot be required**: when the job is"
	echo "skipped by its \`if:\`, GitHub reports one check-run under the literal,"
	echo "uninterpolated name shown here, so the per-leg contexts never report and"
	echo "a PR that skips the tier blocks forever. Require a non-matrix aggregator"
	echo "job instead — \`terraform plan\` is the worked example."
	echo
	local wf
	for wf in .github/workflows/*.yml; do
		# Skip COMPILER OUTPUT. `gh aw compile` writes `*.lock.yml` plus
		# `agentics-maintenance.yml`, all of which match this glob, carry a
		# dozen machine-generated jobs each, and are rewritten by every gh-aw
		# version bump — so enumerating them would churn this file and fail
		# both the `skills` job and `lint`'s drift step for no reader's
		# benefit. The agentic workflows are summarised from their `.md`
		# sources below instead, which is the file a human actually edits.
		#
		# Detected by the generated-file marker rather than by filename:
		# `*.lock.yml` alone missed `agentics-maintenance.yml`, and a
		# filename list would miss whatever the next gh-aw release adds.
		# Both markers are checked because the two files word it differently.
		if head -3 "$wf" | grep -iE 'DO NOT EDIT|automatically generated' >/dev/null; then
			continue
		fi
		echo "### \`$(basename "$wf")\`"
		echo
		echo "| Job | Status-check context | Timeout | Condition |"
		echo "|---|---|---|---|"
		# Only keys inside the top-level `jobs:` mapping are jobs. Matching
		# two-space keys anywhere also catches `on:`'s triggers and
		# `defaults:`'s children.
		awk '
			/^[a-z][a-z0-9_-]*:/ { injobs = ($0 ~ /^jobs:/) ? 1 : 0 }
			!injobs { next }
			# A folded or literal `if:` carries its value on the FOLLOWING
			# lines, so it has to be collected rather than read off the key.
			# Without this the table reported the block indicator `>-` as the
			# condition — a generated reference stating something false, which
			# is the one thing a generated reference exists to prevent.
			incond {
				if ($0 ~ /^[[:space:]]*$/) next
				if ($0 ~ /^      /) {
					line = $0
					sub(/^[[:space:]]+/, "", line)
					cond = (cond == "") ? line : cond " " line
					next
				}
				incond = 0
			}
			/^  [a-z][a-z0-9_-]*:[[:space:]]*$/ {
				if (job != "") emit()
				job = $1; sub(/:$/, "", job)
				name = ""; tmo = "—"; cond = "always"
			}
			/^    name:/ { sub(/^    name: */, ""); name = $0 }
			/^    timeout-minutes:/ { sub(/^    timeout-minutes: */, ""); tmo = $0 }
			/^    if:/ {
				sub(/^    if: */, "")
				if ($0 ~ /^[|>][-+0-9]*[[:space:]]*$/) { cond = ""; incond = 1; next }
				cond = $0
			}
			END { if (job != "") emit() }
			function emit() {
				if (name == "") name = job
				# Escape and truncate at emit time: a collected block scalar is
				# not complete until the next key is reached.
				gsub(/\|/, "\\|", cond)
				if (length(cond) > 90) cond = substr(cond, 1, 90) " …"
				printf "| `%s` | %s | %s | `%s` |\n", job, name, tmo, cond
			}
		' "$wf"
		echo
	done

	# Agentic workflows, summarised from the `.md` sources rather than from the
	# `.lock.yml` the compiler emits. Two columns, because they are the two
	# questions a reviewer has: what fires it, and what it is permitted to do.
	# None of these may ever be a required check — they are non-deterministic by
	# construction, so a required one would make every merge wait on a model.
	# That is also why they are the only workflows here allowed a `paths:`
	# filter, which `rust.yml` and `frontend.yml` may not have.
	if compgen -G ".github/workflows/*.md" >/dev/null; then
		echo "### Agentic workflows (\`gh aw\`)"
		echo
		echo "Compiled to \`*.lock.yml\` by \`gh aw compile\`; edit the \`.md\`. **Never"
		echo "required checks** — a required check that waits on a model would gate every"
		echo "merge on a non-deterministic run, which is also why these are the only"
		echo "workflows in this repo permitted a \`paths:\` filter."
		echo
		echo "**Mode** is \`staged\` when the workflow sets \`safe-outputs.staged\`, meaning"
		echo "every output below is previewed in the run summary rather than applied: no"
		echo "comment posted, no branch pushed, no issue opened. That is how an agent is"
		echo "watched before it is trusted — remove the key to make it act."
		echo
		echo "| Workflow | Mode | Triggers | Safe outputs |"
		echo "|---|---|---|---|"
		local awf
		for awf in .github/workflows/*.md; do
			awk -v file="$(basename "$awf")" '
				# Frontmatter only. The body below the closing `---` is prose
				# and may legitimately contain lines that look like YAML keys.
				NR == 1 && /^---[[:space:]]*$/ { infm = 1; next }
				infm && /^---[[:space:]]*$/ { exit }
				!infm { next }
				# A column-0 key ends whichever section was being collected.
				/^[a-z][a-z0-9_-]*:/ {
					key = $0; sub(/:.*$/, "", key)
					section = (key == "on" || key == "safe-outputs") ? key : ""
					# `on: push` — an inline value, so there are no children.
					if (section == "on" && $0 ~ /^on:[[:space:]]*[^[:space:]]/) {
						val = $0; sub(/^on:[[:space:]]*/, "", val)
						add("on", val)
						section = ""
					}
					next
				}
				section != "" && /^  [a-z][a-z0-9_-]*:/ {
					k = $1; sub(/:$/, "", k)
					add(section, k)
				}
				END {
					printf "| `%s` | %s | %s | %s |\n", file,
						(staged ? "**staged**" : "live"),
						(trig == "" ? "—" : trig), (out == "" ? "—" : out)
				}
				function add(sec, v) {
					if (sec == "on") {
						trig = trig (trig == "" ? "" : ", ") "`" v "`"
						return
					}
					# `staged` previews every output instead of applying it, so
					# it belongs in the Mode column — it is the difference
					# between an agent that acts and one that rehearses.
					if (v == "staged") { staged = 1; return }
					# Config keys that can appear under `safe-outputs:` but are
					# not outputs. Not exhaustive by design: if a new one shows
					# up in the Safe outputs column of the generated table, that
					# is the signal to add it here.
					if (v ~ /^(github-token|github-app|target-repo|allowed-repos|allowed-domains|env|messages|jobs|scripts|steps|threat-detection|environment|max-bot-mentions|failure-issue-repo|report-failure-as-issue|report-failed-jobs)$/) return
					out = out (out == "" ? "" : ", ") "`" v "`"
				}
			' "$awf"
		done
		echo
	fi

	echo "### Advisory ignores in \`rust/deny.toml\`"
	echo
	echo "Each entry carries a prose justification in the file itself. These gates are"
	echo "**time-dependent** — they fail on advisories and yanks published since the"
	echo "last green run, so a failure is usually not caused by the diff."
	echo
	echo '```toml'
	awk '/^ignore *= *\[/ { p = 1 } p { print } /^\]/ { if (p) exit }' rust/deny.toml
	echo '```'
	echo
	echo "Allowed licenses (mirrored **verbatim** into"
	echo "\`frontend/scripts/check-licenses.mjs\` as \`DENY_TOML_ALLOW\`, then unioned"
	echo "with npm-specific additions — keep the two in step):"
	echo
	echo '```toml'
	awk '/^allow *= *\[/ { p = 1 } p { print } /^\]/ { if (p) exit }' rust/deny.toml
	echo '```'
}

gen_tiers_and_thresholds() {
	echo "### Coverage floor"
	echo
	echo "From \`frontend/vitest.config.ts\`, enforced per-PR by \`pnpm check\`"
	echo "(\`vitest run --coverage\`) and scoped to \`src/lib/**\`:"
	echo
	echo '```ts'
	grep -E 'thresholds:' frontend/vitest.config.ts | sed -e 's/^ *//' || true
	echo '```'
	echo
	echo "### The Playwright pin must match in two places"
	echo
	echo "The committed visual baselines were rendered inside the container image, so"
	echo "the image tag and the dependency version have to agree. Both are shown here"
	echo "so a divergence shows up as a diff in this file:"
	echo
	printf '%s\n' "- \`frontend/package.json\` → \`$(awk -F'"' '/"@playwright\/test"/ { print $4; exit }' frontend/package.json || true)\`"
	printf '%s\n' "- \`.github/workflows/frontend.yml\` → \`$( (grep -oE 'mcr\.microsoft\.com/playwright:v[0-9.]+-[a-z]+' .github/workflows/frontend.yml || true) | head -1)\`"
	echo
	echo "### Test tiers"
	echo
	echo "| Tier | Directory | Command |"
	echo "|---|---|---|"
	# Assigned with a plain case, never inside a command substitution: a
	# backtick-quoted command name nested in $(...) is parsed as a nested
	# substitution and gets EXECUTED. This generator is pure text.
	#
	# The tiers are listed in pipeline order rather than derived, because the
	# order carries meaning a glob would lose. The set difference below is what
	# makes the list safe: `driver` was missing from this table for as long as
	# the tier existed — a required status check with its own Postgres service,
	# absent from the one table that answers "where does this test go".
	local t cmd dir
	for t in unit component functional driver e2e; do
		[[ -d frontend/tests/$t ]] || continue
		case $t in
		unit | component) cmd='`pnpm test`' ;;
		functional) cmd='`pnpm test:e2e`' ;;
		driver) cmd='`pnpm test:driver` — needs a real PostgreSQL; outside `vitest.config.ts`'"'"'s `include`' ;;
		e2e) cmd='`make frontend-e2e` — release gate; the chart in a local kind cluster, needs Docker + kind' ;;
		*) cmd='—' ;;
		esac
		printf '| %s | `frontend/tests/%s/` | %s |\n' "$t" "$t" "$cmd"
	done
	# Any test directory this generator does not know about. `mock-erserver`
	# and `support` are fixtures rather than tiers; anything else is a tier
	# nobody added here, and it says so in the table instead of being absent.
	for dir in frontend/tests/*/; do
		t=$(basename "${dir%/}")
		case $t in
		unit | component | functional | driver | e2e | mock-erserver | support) continue ;;
		esac
		printf '| %s | `frontend/tests/%s/` | **unmapped — add it to `gen_tiers_and_thresholds`** |\n' "$t" "$t"
	done
}

splice() {
	local target=$1 id=$2 payload=$3
	local start="<!-- BEGIN GENERATED: $id -->"
	local end="<!-- END GENERATED: $id -->"

	if [[ ! -f $target ]]; then
		err "regen: $target does not exist"
		return
	fi
	if ! grep -qF "$start" "$target" || ! grep -qF "$end" "$target"; then
		err "regen: $target is missing the '$id' GENERATED markers"
		return
	fi
	# An empty payload means the generator broke. Splicing it in would quietly
	# erase the reference and still report success.
	if [[ ! -s $payload ]]; then
		err "regen: the '$id' generator produced no output"
		return
	fi

	# Adding a generator takes TWO edits — the splice call here and an entry in
	# `generated_files`, which is what the drift check iterates. Forgetting the
	# second produces a file that regenerates locally and is never checked for
	# staleness, so a stale committed block passes CI. That is not
	# hypothetical: `infra-coverage` shipped in exactly that state and the hole
	# only surfaced from mutating a source and watching the gate stay green.
	# The splice knows the target, so it can assert the pairing itself.
	local known=0 g
	for g in "${generated_files[@]}"; do
		[[ $g == "$target" ]] && known=1 && break
	done
	if ((known == 0)); then
		err "regen: '$target' is spliced but missing from generated_files, so the drift check would never see it"
		return
	fi

	local tmp
	tmp=$(mktemp)
	awk -v start="$start" -v end="$end" -v payload="$payload" '
		index($0, start) { print; while ((getline line < payload) > 0) print line; close(payload); skip = 1; next }
		index($0, end)   { skip = 0; print; next }
		!skip            { print }
	' "$target" >"$tmp"
	mv "$tmp" "$target"
}

# The files `regen` owns. The drift check diffs ONLY these: diffing the whole
# skills tree would report an author's in-progress prose edits as generated
# staleness, which is exactly the moment the message would be most confusing.
#
generated_files=(
	"$skills_dir/entity-framework/references/entities-index.md"
	"$skills_dir/rust-conventions/references/crate-map.md"
	"$skills_dir/rust-conventions/references/gates.md"
	"$skills_dir/ci-and-supply-chain/references/required-checks.md"
	"$skills_dir/frontend-testing/references/tiers-and-thresholds.md"
)

run_regen() {
	echo "skills-check: regen"
	local tmp
	tmp=$(mktemp)

	gen_entities_index >"$tmp"
	splice "$skills_dir/entity-framework/references/entities-index.md" entities-index "$tmp"

	gen_crate_map >"$tmp"
	splice "$skills_dir/rust-conventions/references/crate-map.md" crate-map "$tmp"

	gen_rust_gates >"$tmp"
	splice "$skills_dir/rust-conventions/references/gates.md" rust-gates "$tmp"

	gen_required_checks >"$tmp"
	splice "$skills_dir/ci-and-supply-chain/references/required-checks.md" required-checks "$tmp"

	gen_tiers_and_thresholds >"$tmp"
	splice "$skills_dir/frontend-testing/references/tiers-and-thresholds.md" tiers-and-thresholds "$tmp"

	rm -f "$tmp"
	note "regenerated ${#generated_files[@]} generated files"
}

# Everything between `<!-- BEGIN GENERATED: … -->` and its END marker, for
# every block in the file, with the markers included so a block that disappears
# is also a difference. Reads stdin.
generated_blocks() {
	awk '
		/<!-- BEGIN GENERATED: /  { inblock = 1 }
		inblock                   { print }
		/<!-- END GENERATED: /    { inblock = 0 }
	'
}

run_drift_check() {
	# Compare only the GENERATED BLOCKS, not the whole files.
	#
	# Whole-file diffs would report in-progress prose edits as generated
	# staleness even when every generated block were byte-identical to HEAD. A
	# gate that fires on prose it does not own teaches people to ignore it.
	#
	# Still HEAD-relative, so a `git add` of a stale file cannot launder it.
	#
	# Two liveness guards, because the per-file comparison below skips anything
	# it cannot read out of HEAD — and a loop that skips everything reports a
	# clean tree. Outside a git repository this check passed, silently, having
	# compared nothing. Same shape as `lint`'s zero-skills exit and
	# check-bff-authz.mjs's zero-routes exit: a gate that cannot tell success
	# from never-ran is worse than no gate.
	if ! git rev-parse --verify HEAD >/dev/null 2>&1; then
		red "FAIL drift check cannot resolve HEAD — not a git repository, or a repository with no commits."
		fail=1
		return
	fi

	local f stale=() compared=0 tmp_head tmp_work
	tmp_head=$(mktemp)
	tmp_work=$(mktemp)
	for f in "${generated_files[@]}"; do
		# Absent from HEAD means newly added: `git diff HEAD` would not have
		# reported it either, so keep that behaviour rather than inventing a
		# new failure for a file this run just created.
		git cat-file -e "HEAD:$f" 2>/dev/null || continue
		compared=$((compared + 1))
		git show "HEAD:$f" | generated_blocks >"$tmp_head"
		generated_blocks <"$f" >"$tmp_work"
		if ! cmp -s "$tmp_head" "$tmp_work"; then
			stale+=("$f")
		fi
	done

	if ((compared == 0)); then
		red "FAIL drift check compared 0 files — every generated_files path is untracked or wrong."
		rm -f "$tmp_head" "$tmp_work"
		fail=1
		return
	fi

	if ((${#stale[@]})); then
		red "FAIL generated skill references are stale. Run 'make skills-check' and commit the diff."
		for f in "${stale[@]}"; do
			printf '  %s\n' "$f"
			# The CONTENT, not just a filename. A bare path gives no way to tell
			# "someone forgot to commit the regen" from "this generator emits
			# different bytes on your machine than on CI" — the second being
			# invisible locally, because locally it always agrees with itself.
			# Telling those apart from a `126 ++---` line alone once cost an hour.
			git show "HEAD:$f" | generated_blocks >"$tmp_head"
			generated_blocks <"$f" >"$tmp_work"
			#
			# `|| true` is load-bearing. `diff` exits 1 when files differ —
			# always, here — and under `set -euo pipefail` that aborted the
			# script MID-LOOP, with three consequences that all hid behind an
			# exit code which happened to still be 1:
			#
			#   - only the FIRST stale file was ever named, so fixing it and
			#     re-running surfaced the next: whack-a-mole with no count;
			#   - the `fail=1` below was never reached (the status came from
			#     `set -e` instead, coincidentally the same value);
			#   - in `all` mode, `run_lint` never ran AT ALL. Drift is stale on
			#     precisely the PRs that edit a skill, which are precisely the PRs
			#     where the authoring rules matter. The gate went quiet exactly
			#     when it should have spoken.
			#
			# Confirmed by committing two stale generated blocks and checking
			# that both are named and both later phases still run.
			diff -u --label "HEAD/$f" --label "regenerated/$f" "$tmp_head" "$tmp_work" | head -40 || true
		done
		fail=1
	else
		note "generated references are current"
	fi
	rm -f "$tmp_head" "$tmp_work"
}

# ---------------------------------------------------------------------------

# WHICH STAGES ACTUALLY ASSERTED SOMETHING, so the verdict cannot over-claim.
#
# `regen` rewrites the generated blocks and checks NOTHING — yet every arm used
# to fall through to one unconditional `skills-check: ok`. That is a verdict the
# run had not earned, and it is read by more than one caller: a person reaching
# for the gate, and `generated-artifact-healer`, whose allow-list includes
# `skills-check.sh regen`.
#
# Measured cost of that line: a red `agent skills (lint + drift)` on #812. The
# author ran `regen`, saw `skills-check: ok`, and pushed a SKILL.md eight lines
# past the 500-line body cap — a `lint` error that `regen` never looks for. The
# gate is `make skills-check`, and the output now says so rather than implying
# the opposite.
checked=()

case "${1:-all}" in
lint)
	run_lint
	checked=(lint)
	;;
regen) run_regen ;;
check)
	run_regen
	run_drift_check
	checked=(drift)
	;;
all)
	run_regen
	run_drift_check
	run_lint
	checked=(drift lint)
	;;
*)
	echo "usage: $0 [lint|regen|check|all]" >&2
	exit 2
	;;
esac

if ((fail)); then
	exit 1
fi

# `${#checked[@]}` is safe on an empty array under `set -u`; `${checked[@]}` is
# NOT on bash 3.2, which is what macOS ships — hence the guard rather than a
# default expansion.
if ((${#checked[@]} == 0)); then
	echo "skills-check: regen done — NOTHING WAS CHECKED. The gate is 'make skills-check'."
else
	joined=$(printf '%s, ' "${checked[@]}")
	echo "skills-check: ok (${joined%, })"
fi
