#!/usr/bin/env bash
# No `writer | grep -q` in any tracked shell script (#641).
#
# Under `set -o pipefail`, `grep -q` exits the instant it matches and closes the
# pipe; a writer still producing output takes SIGPIPE and the pipeline returns
# 141, so a needle that WAS present reads as absent. It loses that race rarely,
# which is why it survives review and fails an unrelated PR instead.
#
# Use `writer | grep PATTERN >/dev/null` (grep without -q drains its input), or
# capture first and match with `[[ $out == *needle* ]]`. A deliberate exception
# carries `# piped-grep-q: intentional` on the same line.
#
# Usage: piped-grep-q-check.sh [FILE...]   (default: every tracked *.sh)
set -euo pipefail
if [ "$#" -gt 0 ]; then
	files=("$@")
else
	files=()
	while IFS= read -r f; do files+=("$f"); done < <(git ls-files '*.sh')
fi
hits=$(grep -nHE '\|[[:space:]]*grep[[:space:]]+-[A-Za-z]*q' "${files[@]}" |
	grep -vE '^[^:]+:[0-9]+:[[:space:]]*#' |
	grep -vF '# piped-grep-q: intentional' || true)
if [ -n "$hits" ]; then
	printf '%s\n' "$hits"
	echo "::error::piped 'grep -q' under pipefail can SIGPIPE its writer and report a FOUND match as missing; use 'grep PATTERN >/dev/null' (see scripts/ci/piped-grep-q-check.sh)" >&2
	exit 1
fi
echo "piped-grep-q: ok (${#files[@]} files)"
