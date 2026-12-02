#!/usr/bin/env bash
# The piped-grep-q guard must FAIL on a planted violation before its clean pass
# is trusted — a detector breaks by noticing nothing (#641).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
printf '%s\n' '#!/usr/bin/env bash' 'set -o pipefail' 'printf x | grep -qF x' > "$tmp/bad.sh"  # piped-grep-q: intentional (the planted violation)
{
	printf '%s\n' '#!/usr/bin/env bash' '# printf x | grep -q x  (a comment)'  # piped-grep-q: intentional (fixture text)
	printf '%s\n' 'printf x | grep -F x >/dev/null'
	printf '%s\n' 'printf x | grep -q x  # piped-grep-q: intentional'  # piped-grep-q: intentional (fixture text)
} > "$tmp/good.sh"
if bash "$here/piped-grep-q-check.sh" "$tmp/bad.sh" >/dev/null 2>&1; then
	echo "FAIL: the guard passed a piped grep -q"; exit 1
fi
echo "PASS: a piped grep -q fails the guard"
bash "$here/piped-grep-q-check.sh" "$tmp/good.sh" >/dev/null
echo "PASS: comments, the drained form and a marked exception pass"
