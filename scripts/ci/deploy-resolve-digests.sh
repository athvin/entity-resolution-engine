#!/usr/bin/env bash
# Resolve the server, web and workspace asset image digests for deploy.yml.
#
# §14.2: a deploy passes a DIGEST, never a tag, and gates on that digest being
# present in the registry first. Promotion-by-digest is only a property if the
# thing being deployed is identified by content.
#
# Images are tagged by full sha and built only when their own tree moved, so
# for any given commit one of them may legitimately have no sha tag. In that
# case reuse the newest digest already in the repo — that IS what is running —
# and say so. Nothing is deployed by tag either way, and an empty result is
# fatal.
#
# Inputs (env): DEPLOY_SHA. Must run from a checkout with full history —
# the staleness guard diffs `<built-from sha>..<DEPLOY_SHA>`, and a depth-1
# clone would make it abstain on every deploy.
# Outputs use the repository names with underscores, plus matching reused outputs.
set -euo pipefail

for repo in er-api er-web er-workspace-assets; do
	d="$(aws ecr describe-images --repository-name "$repo" \
		--image-ids "imageTag=$DEPLOY_SHA" \
		--query 'imageDetails[0].imageDigest' --output text 2>/dev/null || true)"
	if [ -z "$d" ] || [ "$d" = "None" ]; then
		# --output json, NOT text: with text output the CLI applies --query
		# to each PAGE, so once the repo holds more than one page of images
		# "the newest" is one digest per page, the output line splits, and
		# GitHub rejects the stray line (#1223). JSON output aggregates every
		# page before the query runs, so this is the true newest.
		#
		# Tagged images only (#1225): an untagged digest is a platform child
		# of a tagged index, and it carries no sha, so the staleness guard
		# below could not verify it and would silently abstain.
		#
		# And the newest image BUILT FROM AN ANCESTOR of DEPLOY_SHA, not
		# merely the newest one. A dev-only release (deploy.yml's
		# `environment: dev`) pushes an image tagged with an unmerged
		# commit. That image is newer than every main build, so "newest"
		# picked it for the next frontend-only merge, and the staleness guard
		# then correctly refused: two dev AND prod deploys failed on
		# 2026-12-03 (runs 47007375189, 47009130317). A digest built from
		# outside DEPLOY_SHA's history is never what main is running. The
		# plain newest stays as the fallback, so the guard below still
		# decides when no ancestor qualifies (e.g. a tag that is not a
		# commit in this checkout).
		d=""
		while IFS=$'\t' read -r tag digest; do
			[ -n "$tag" ] && [ -n "$digest" ] || continue
			if git cat-file -e "${tag}^{commit}" 2>/dev/null &&
				git merge-base --is-ancestor "$tag" "$DEPLOY_SHA" 2>/dev/null; then
				d="$digest"
				break
			fi
		done < <(aws ecr describe-images --repository-name "$repo" \
			--query 'reverse(sort_by(imageDetails[?imageTags],&imagePushedAt))[:100].[imageTags[0],imageDigest]' \
			--output json 2>/dev/null | jq -r '.[] | @tsv' || true)
		if [ -z "$d" ]; then
			d="$(aws ecr describe-images --repository-name "$repo" \
				--query 'reverse(sort_by(imageDetails[?imageTags],&imagePushedAt))[0].imageDigest' \
				--output json 2>/dev/null | tr -d '"' || true)"
			echo "::warning title=$repo has no image built from an ancestor of $DEPLOY_SHA::fell back to the newest tagged digest ($d); the staleness check below decides"
		fi
		# A WARNING, not just a log line. Reusing a digest is correct when
		# that tree genuinely did not change — but it also happens when the
		# build that should have produced one was skipped or never ran, and
		# then a GREEN deploy ships code from an arbitrary number of commits
		# back. Observed: the images run carrying the telemetry exporter died
		# in an outage, the next merge was frontend-only so er-api was
		# correctly skipped, and the deploy reported success while rolling an
		# image nine commits stale.
		#
		# The annotation puts it in the run summary where it is read, rather
		# than 140 lines into a step log where it was not. Two cases reach
		# here. The push path's quieter ::notice fork left with the trigger
		# (#661): every deploy now arrives through a completed `images` run,
		# where a missing image is either a tree that genuinely did not change
		# (a platform-only commit — both build jobs skipped by design) or a
		# build that was skipped when it should not have been. The staleness
		# REFUSE below is what separates those two; this annotation only has to
		# stay visible.
		echo "::warning title=$repo reused a stale digest::no image tagged $DEPLOY_SHA; rolled the newest digest built from its history instead ($d). Correct if that tree did not change in this commit — but if its build was skipped or failed, this deploy shipped older code than $DEPLOY_SHA."
		echo "$repo: no image tagged $DEPLOY_SHA — REUSED newest ancestor-built digest $d"
		echo "reused_${repo//-/_}=1" >> "$GITHUB_OUTPUT"

		# REFUSE, rather than warn, when the tree that builds this image
		# actually moved between what is running and what is being deployed.
		#
		# The warning above was not enough, and the evidence is specific: it
		# fired on four deploys on 2026-11-05 — P12's metrics, P15's
		# structured logging, P22's gate and P7's action header all merged,
		# green, and absent from the running binary — and nobody read it,
		# including the person who added it for exactly this failure.
		# Something that must not be missed has to fail a check, not annotate
		# one.
		#
		# The question is answerable because the reused digest carries the sha
		# it WAS built from. `git diff <that sha>..<DEPLOY_SHA>` over the
		# image's own source paths says whether this deploy would ship older
		# code than it claims. No image tag and no source change is the
		# legitimate case (a platform-only commit, or a tree that genuinely
		# did not move); no image tag WITH a source change is the bug.
		built_from="$(aws ecr describe-images --repository-name "$repo" \
			--image-ids "imageDigest=$d" \
			--query 'imageDetails[0].imageTags[0]' --output text 2>/dev/null || true)"
		case "$repo" in
		er-api) watched="rust Dockerfile entities" ;;
		er-web|er-workspace-assets) watched="frontend" ;;
		*) watched="" ;;
		esac
		if [ -n "$built_from" ] && [ "$built_from" != "None" ] && [ -n "$watched" ]; then
			# shellcheck disable=SC2086
			if ! git cat-file -e "${built_from}^{commit}" 2>/dev/null; then
				echo "::warning title=$repo cannot verify the reused digest::its tag '$built_from' is not a commit in this checkout, so the staleness check could not run"
			elif changed="$(git diff --name-only "$built_from".."$DEPLOY_SHA" -- $watched)" && [ -n "$changed" ]; then
				echo "::error title=$repo would ship older code than $DEPLOY_SHA::the newest digest in ECR was built from $built_from, and these paths changed between it and $DEPLOY_SHA. Refusing to deploy rather than reporting success on a stale image. Build it with: gh workflow run images.yml -f ref=$DEPLOY_SHA"
				echo "$changed" | head -20
				exit 1
			else
				echo "$repo: reuse verified — no change under '$watched' between $built_from and $DEPLOY_SHA"
			fi
		fi
	else
		echo "$repo: $DEPLOY_SHA -> $d"
		echo "reused_${repo//-/_}=0" >> "$GITHUB_OUTPUT"
	fi
	if [ -z "$d" ] || [ "$d" = "None" ] || [ "$d" = "null" ]; then
		echo "::error::no digest in ECR for $repo; refusing to deploy by tag"
		exit 1
	fi
	# Exactly one digest, or nothing is deployed: a value with a second line
	# would split the output and deploy whatever the first line happened to be.
	if ! [[ "$d" =~ ^sha256:[0-9a-f]{64}$ ]]; then
		echo "::error::$repo resolved to something that is not one sha256 digest; refusing to deploy: $(printf '%q' "$d")"
		exit 1
	fi
	echo "${repo//-/_}=$d" >> "$GITHUB_OUTPUT"
done
