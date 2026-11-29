#!/usr/bin/env bash
# frontend-baselines.yml's one step: regenerate the committed visual baselines
# in the pinned Playwright image and push them to the branch the workflow was
# dispatched on. The CI twin of scripts/frontend-dev/update-baselines.sh, for a
# session with no Docker daemon to run that in.
#
# Runs from the repository root, after `pnpm install` and `pnpm build`.
#
# Inputs (env):
#   BRANCH  the branch to push to (github.ref_name). `main` is refused: a
#           baseline lands through a pull request like any other change.
#   SPECS   optional, space-separated spec file names under
#           frontend/tests/functional (e.g. "dashboard.spec.ts runs.spec.ts").
#           Empty regenerates every @visual test. Treated as data: each name is
#           matched against a strict pattern before it reaches a command line.
#   STARTS_CI  "true" when the checkout used the CI-trigger token. Anything
#           else means the push was made with the workflow's own token, which
#           starts no workflow; the summary then says the commit needs a
#           following push before the pull request's checks report.
set -euo pipefail

branch="${BRANCH:?BRANCH is required}"
if [ "$branch" = main ]; then
  echo "refusing to regenerate baselines on main: dispatch this on a pull request's branch" >&2
  exit 1
fi

specs=()
for name in ${SPECS:-}; do
  if ! [[ $name =~ ^[a-z0-9-]+\.spec\.ts$ ]]; then
    echo "not a spec file name: $name" >&2
    exit 1
  fi
  specs+=("tests/functional/$name")
done

# `=all`, not the default `changed`: `changed` honours the diff tolerance, so a
# real change smaller than it is neither failed nor rewritten and the committed
# baseline silently stops depicting the app (update-baselines.sh has the case).
(
  cd frontend
  UPDATE_BASELINES=1 pnpm test:e2e "${specs[@]}" --update-snapshots=all --grep @visual
)

# The job runs in the Playwright container as a user that does not own the
# checkout, and checkout's own safe.directory entry lives under a temporary
# HOME that is gone by this step. Without this the first git command dies with
# "detected dubious ownership" (run 46311044468, after all 99 tests had passed).
git config --global --add safe.directory "$PWD"

git add -- ':(glob)frontend/tests/**/*-snapshots/*.png'
if git diff --cached --quiet; then
  echo "No baseline changed on \`$branch\`; nothing was pushed." >> "$GITHUB_STEP_SUMMARY"
  exit 0
fi

{
  echo "Baselines regenerated on \`$branch\`:"
  echo
  echo '```'
  git diff --cached --stat
  echo '```'
} >> "$GITHUB_STEP_SUMMARY"

git -c user.name="github-actions[bot]" \
  -c user.email="41898282+github-actions[bot]@users.noreply.github.com" \
  commit -m "test(frontend): regenerate visual baselines in the pinned Playwright image"
git push origin "HEAD:refs/heads/$branch"

if [ "${STARTS_CI:-false}" != true ]; then
  {
    echo
    echo "**This push started no CI.** The repository has no \`GH_AW_CI_TRIGGER_TOKEN\`"
    echo "secret, so the commit was pushed with the workflow's own token. The pull"
    echo "request's required checks report on the next push to \`$branch\`."
  } >> "$GITHUB_STEP_SUMMARY"
fi
