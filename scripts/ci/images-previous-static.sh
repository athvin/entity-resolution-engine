#!/usr/bin/env bash
# Copy the nearest ancestor's immutable Next chunks into the image build context.
set -euo pipefail

CURRENT_SHA="${CURRENT_SHA:-$(git rev-parse HEAD)}"
PARENT="$(git rev-parse --verify "$CURRENT_SHA^" 2>/dev/null || true)"
if [ -z "$PARENT" ] && [ "$(git rev-parse --is-shallow-repository)" = true ]; then
	git fetch --no-tags --unshallow origin "$CURRENT_SHA"
	PARENT="$(git rev-parse --verify "$CURRENT_SHA^" 2>/dev/null || true)"
fi
[ -n "$PARENT" ] || exit 0
ECR="${ECR:-797781631727.dkr.ecr.us-east-2.amazonaws.com}"

while IFS=$'\t' read -r tag digest; do
	[ -n "$tag" ] && [ -n "$digest" ] || continue
	if ! git cat-file -e "${tag}^{commit}" 2>/dev/null; then
		git fetch --no-tags origin "$tag"
	fi
	if git cat-file -e "${tag}^{commit}" 2>/dev/null &&
		git merge-base --is-ancestor "$tag" "$PARENT" 2>/dev/null; then
		rm -rf frontend/previous-static
		mkdir -p frontend/previous-static
		container="$(docker create --platform linux/amd64 "$ECR/er-web@$digest")"
		trap 'docker rm "$container" >/dev/null' EXIT
		docker cp "$container:/app/.next/static/." frontend/previous-static/
		touch frontend/previous-static/.gitkeep
		printf 'previous web build: %s (%s)\n' "$tag" "$digest"
		if [ -n "${GITHUB_OUTPUT:-}" ]; then
			printf 'previous_sha=%s\n' "$tag" >> "$GITHUB_OUTPUT"
		fi
		exit 0
	fi
done < <(aws ecr describe-images --repository-name er-web \
	--query 'reverse(sort_by(imageDetails[?imageTags],&imagePushedAt))[:].[imageTags[?length(@) == `40`],imageDigest]' \
	--output json | jq -r '.[] | .[0][] as $tag | [$tag, .[1]] | @tsv')

printf 'no ancestor web image; building without previous chunks\n'
