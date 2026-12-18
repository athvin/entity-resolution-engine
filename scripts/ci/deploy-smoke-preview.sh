#!/usr/bin/env bash
# Smoke-test the inactive colour THROUGH ITS PREVIEW SERVICES.
#
# The preview Services select the inactive colour. Hitting the live ones would
# test what is already in production and pass for the wrong reason — the
# failure that would make this whole blue/green mechanism decorative without
# looking broken. So the hostnames here are `er-api-preview` and
# `er-web-preview`, never the live names.
#
# Readiness already proves er-server reached the control plane and the BFF
# reached er-server (#437 pointed both probes at checks that can fail). This
# adds the one thing a probe cannot: that the answer arrives THROUGH A
# SERVICE, over the network path a real request takes.
#
# Run as a pod in the namespace rather than with `kubectl port-forward`: a
# forward would prove the pod answers, not that the Service routes to it,
# which is the only thing in question here.
#
# The inner script is single-quoted and runs in the curl image's `sh`, so it
# must stay POSIX. The response codes belong to the pod's shell.
#
# Inputs (env): CI_NAMESPACE, TARGET (the colour, for the closing line),
# GITHUB_RUN_ID (names the pod so concurrent runs cannot collide).
# Run: bash scripts/ci/deploy-smoke-preview.sh
set -euo pipefail

: "${CI_NAMESPACE:?CI_NAMESPACE must be set}"
: "${TARGET:?TARGET must name the colour under test}"

# Read the digests from the image and check the same lazy chunks over HTTP.
workspace_assets() {
    kubectl -n "$CI_NAMESPACE" exec "deployment/web-api-$1" -c er-server -- \
        sh -ec '
            cd /workspace/assets
            sha256sum command-palette-*.js
            for file in sources-*.js login-*.js duplicates-content-*.js records-browser-*.js entity-view-*.js config-studio-content-*.js dashboard-content-*.js datasets-content-*.js new-dataset-wizard-*.js; do
                if [ -f "$file" ]; then
                    sha256sum "$file"
                elif [ "$1" = required ]; then
                    echo "missing workspace script: $file" >&2
                    exit 1
                fi
            done
            if [ "$1" = required ] || [ -s /workspace/reference/api.html ]; then
                sha256sum reference-*
            fi
        ' sh "$2"
}
marketing_checksums() {
    kubectl -n "$CI_NAMESPACE" exec "deployment/web-api-$1" -c er-server -- \
        sh -ec '
            if [ "$1" = optional ] && [ ! -e /workspace/marketing/manifest.json ]; then exit 0; fi
            cd /workspace/marketing
            test -s manifest.json
            if [ "$1" = required ]; then
                find pages -type f -name "*.html" -exec sha256sum {} +
            fi
            # Sample one archived chunk in each release in addition to verifying every document.
            file=$(find assets -type f -name "*.js" | sort | head -n 1)
            test -n "$file"
            sha256sum "$file"
        ' sh "$2"
}
target_marketing="$(marketing_checksums "$TARGET" required)"
live_marketing=""
target_assets="$(workspace_assets "$TARGET" required)"
target_reference="$(kubectl -n "$CI_NAMESPACE" exec "deployment/web-api-$TARGET" -c er-server -- \
    sh -ec '
        test -s /workspace/marketing-paths.json
        cd /workspace
        sha256sum login.html reset.html invite.html welcome.html join.html reference/api.html reference/openapi.json reference/legal-privacy.html reference/legal-cookies.html \
            reference/legal-terms.html reference/legal-refunds.html
        test -s crawl/origin.txt
        web_origin=${ER_BROWSER_ORIGIN:-${ERWEB_PUBLIC_BASE_URL:-}}
        robots=crawl/robots-preview.txt
        if [ "${web_origin%/}" = "$(cat crawl/origin.txt)" ]; then robots=crawl/robots.txt; fi
        sha256sum "$robots" crawl/sitemap.xml
    ')"
live_assets=""
if [[ "${LIVE_BROWSER:-false}" == true ]]; then
    live_assets="$(workspace_assets "${LIVE:?live colour is required}" optional)"
    live_marketing="$(marketing_checksums "$LIVE" optional)"
fi

kubectl -n "$CI_NAMESPACE" run "smoke-${GITHUB_RUN_ID:-local}" --rm -i --restart=Never \
	--image=curlimages/curl:8.11.1 --quiet -- \
	sh -ec '
	  check_asset() {
	    service=$1
	    checksum=$2
	    name=${checksum#*  }
	    digest=${checksum%% *}
	    case "$name" in
	      command-palette-*.js|sources-*.js|login-*.js|reference-*) ;;
	      duplicates-content-*.js|records-browser-*.js|entity-view-*.js|config-studio-content-*.js) ;;
	      dashboard-content-*.js|datasets-content-*.js|new-dataset-wizard-*.js) ;;
	      *) exit 1 ;;
	    esac
	    curl -fsS --compressed --max-time 15 --output /tmp/asset "http://$service:8002/app-assets/assets/$name"
	    echo "$digest  /tmp/asset" | sha256sum -c -
	    echo "$service served the original bytes of $name"
	  }
	  check_assets() {
	    printf "%s\n" "$2" | while IFS= read -r checksum; do
	      check_asset "$1" "$checksum"
	    done
	  }
	  check_assets er-browser-preview "$1"
	  if [ -n "$2" ]; then
	    check_assets er-browser-preview "$2"
	    check_assets er-browser "$1"
	  fi
	  printf "%s\n" "$3" | while IFS= read -r checksum; do
	    case "${checksum#*  }" in
	      login.html) path=/login ;;
	      reset.html) path=/reset ;;
	      invite.html) path=/invite/fixture-invitation-link ;;
	      welcome.html) path=/welcome ;;
	      join.html) path=/join ;;
	      reference/api.html) path=/docs/api ;;
	      reference/openapi.json) path=/api/openapi ;;
	      reference/legal-privacy.html) path=/legal/privacy ;;
	      reference/legal-terms.html) path=/legal/terms ;;
	      reference/legal-refunds.html) path=/legal/refunds ;;
	      reference/legal-cookies.html) path=/legal/cookies ;;
	      crawl/robots.txt|crawl/robots-preview.txt) path=/robots.txt ;;
	      crawl/sitemap.xml) path=/sitemap.xml ;;
	      *) exit 1 ;;
	    esac
	    digest=${checksum%% *}
	    curl -fsS --compressed --max-time 15 --output /tmp/reference "http://er-browser-preview:8002$path"
	    echo "$digest  /tmp/reference" | sha256sum -c -
	    echo "er-browser-preview served the original bytes of $path"
	  done
	  check_marketing() {
	    service=$1
	    printf "%s\n" "$2" | while IFS= read -r checksum; do
	      name=${checksum#*  }
	      digest=${checksum%% *}
	      case "$name" in
	        pages/index.html) path=/ ;;
	        pages/*.html) path=/${name#pages/}; path=${path%.html} ;;
	        assets/*/_next/static/*.js) path=/app-assets/marketing/${name#assets/} ;;
	        *) exit 1 ;;
	      esac
	      curl -fsS --compressed --max-time 15 -D /tmp/marketing-headers \
	        -o /tmp/marketing "http://$service:8002$path"
	      echo "$digest  /tmp/marketing" | sha256sum -c -
	      case "$name" in
	        pages/*)
	          grep -iE "^cache-control: no-store[[:space:]]*$" /tmp/marketing-headers >/dev/null
	          grep -iE "^content-security-policy: .*script-src .*sha256-" /tmp/marketing-headers >/dev/null ;;
	        assets/*)
	          grep -iE "^cache-control: public, max-age=31536000, immutable[[:space:]]*$" /tmp/marketing-headers >/dev/null ;;
	      esac
	      echo "$service served the original marketing bytes of $path"
	    done
	  }
	  check_marketing er-browser-preview "$4"
	  if [ -n "$5" ]; then
	    check_marketing er-browser-preview "$5"
	    target_chunk=$(printf "%s\n" "$4" | sed -n "/  assets\//p")
	    check_marketing er-browser "$target_chunk"
	  fi
	  code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 http://er-browser-preview:8002/readyz)
	  echo "er-browser-preview /readyz -> $code"
	  [ "$code" = "200" ] || exit 1
	  code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 http://er-browser-preview:8002/app-api/auth/session)
	  echo "er-browser-preview /app-api/auth/session without a session -> $code"
	  [ "$code" = "401" ] || exit 1
	  curl -fsS --max-time 10 -o /tmp/sign-in-options http://er-browser-preview:8002/app-api/auth/sign-in-options
	  grep -E "\"signupEnabled\":(true|false)" /tmp/sign-in-options >/dev/null
	  code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 --data "{}" http://er-browser-preview:8002/api/auth/login)
	  echo "er-browser-preview rejected the originless password request -> $code"
	  [ "$code" = "403" ] || exit 1
	  code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 --data "{}" \
	    http://er-browser-preview:8002/api/orgs/preview/datasets/default/segments/export)
	  echo "er-browser-preview rejected the originless segment export request -> $code"
	  [ "$code" = "403" ] || exit 1
	  code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 http://er-browser-preview:8002/api/admin/orgs)
	  echo "er-browser-preview refused the signed-out staff request -> $code"
	  [ "$code" = "401" ] || exit 1
	  code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 http://er-browser-preview:8002/preview/settings/usage)
	  echo "er-browser-preview workspace without a session -> $code"
	  [ "$code" = "307" ] || exit 1
	  check_browser_status() {
	    code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 -X "$2" "http://er-browser-preview:8002$3")
	    echo "er-browser-preview $3 -> $code"
	    [ "$code" = "$1" ] || exit 1
	  }
	  check_browser_status 403 POST /api/impersonation
	  check_browser_status 403 DELETE /api/impersonation
	  check_browser_status 401 GET /api/orgs/preview/ai-settings
	  check_browser_status 403 PUT /api/orgs/preview/ai-settings
	  check_browser_status 403 POST /api/orgs/preview/datasets/default/assistant
	  check_browser_status 401 GET /api/orgs/preview/usage
	  check_browser_status 401 GET /api/orgs/preview/datasets
	  check_browser_status 403 POST /api/orgs/preview/datasets
	  check_browser_status 401 GET /api/orgs/preview/datasets/default/config/versions
	  check_browser_status 403 POST /api/orgs/preview/datasets/default/config/versions
	  check_browser_status 403 POST /api/orgs/preview/datasets/default/config/starter
	  check_browser_status 403 POST /api/orgs/preview/datasets/default/config/draft-from-prose
	  check_browser_status 403 POST /api/orgs/preview/datasets/default/config/promote
	  check_browser_status 403 PUT /api/orgs/preview/datasets/default/lexicon
	  check_browser_status 403 PUT /api/orgs/preview/datasets/default/ignore-words
	  check_browser_status 401 GET /api/orgs/preview/datasets/default/jobs
	  check_browser_status 403 POST /api/orgs/preview/datasets/default/jobs/submit
	  check_browser_status 403 POST /api/orgs/preview/datasets/default/jobs/job/tasks/standardize/clear
	  check_browser_status 403 POST /api/orgs/preview/datasets/default/imports
	  check_browser_status 401 GET /api/orgs/preview/datasets/default/golden-records
	  check_browser_status 401 GET /api/orgs/preview/datasets/default/golden-records/entity
	  check_browser_status 401 GET /api/orgs/preview/datasets/default/duplicates
	  check_browser_status 401 GET /api/orgs/preview/datasets/default/records
	  check_browser_status 401 GET /api/orgs/preview/datasets/default/entities/entity/links
	  check_browser_status 401 GET /api/orgs/preview/datasets/default/merge-plans
	  check_browser_status 403 POST /api/orgs/preview/datasets/default/entity-links
	  check_browser_status 401 GET /app-api/orgs/preview/datasets/default/results/field-edit/fields
	  check_browser_status 403 POST /app-api/orgs/preview/datasets/default/results/field-edit/preview
	  check_browser_status 403 POST /app-api/orgs/preview/datasets/default/results/field-edit/confirm
	  check_browser_status 403 POST /api/orgs/preview/datasets/default/mass-update
	  check_browser_status 403 POST /api/orgs/preview/datasets/default/enrich
	  check_browser_status 403 POST /api/orgs/preview/tags
	  check_browser_status 403 DELETE /api/orgs/preview/tags/fixture-tag
	  check_browser_status 403 POST /api/orgs/preview/datasets/default/tags/fixture-tag/apply
	  check_browser_status 403 POST /api/orgs/preview/datasets/default/tags/fixture-tag/unapply
	  check_browser_status 403 POST /app-api/orgs/preview/datasets/default/tags/create-and-apply
	  check_browser_status 403 POST /api/orgs/preview/datasets/default/merges
	  check_browser_status 403 POST /app-api/orgs/preview/datasets/default/results/manual-merge/preview
	  check_browser_status 403 POST /app-api/orgs/preview/datasets/default/results/manual-merge/confirm

	  check_browser_status 307 GET /preview
	  check_browser_status 307 GET /preview/default/dashboard
	  check_browser_status 307 GET /preview/datasets
	  check_browser_status 307 GET "/preview/datasets/new?sample=1"
	  check_browser_status 401 GET /app-api/orgs/preview/datasets/default/dashboard/jobs
	  check_browser_status 401 GET /api/orgs/preview/datasets/default/data-quality
	  check_browser_status 401 GET "/api/me/onboarding?org=preview"
	  check_browser_status 403 PATCH /api/me/onboarding
	  check_browser_status 200 GET /app-api/auth/onboarding/join
	  curl -fsS --max-time 10 http://er-browser-preview:8002/app-api/auth/onboarding/join |
	    grep -F "\"redirect\":\"/login?error=sso_state\"" >/dev/null
	  check_browser_status 401 GET "/api/auth/signup/status?org=preview"
	  check_browser_status 403 POST /api/auth/join
	  check_browser_status 403 POST /api/auth/signup/workspace
	  check_browser_status 403 POST /api/auth/signup/retry

	  check_browser_status 200 GET /reset
	  check_browser_status 200 GET /reset/fixture-reset-link
	  check_browser_status 200 GET /invite/fixture-invitation-link
	  check_browser_status 401 GET /api/auth/identities
	  check_browser_status 403 DELETE /api/auth/identities
	  check_browser_status 403 POST /api/auth/password
	  check_browser_status 403 POST /api/auth/password-reset
	  check_browser_status 403 POST /api/invites/fixture-invitation-link

	  for phase in merge/preview merge/confirm split/preview split/confirm unmerge; do
	    check_browser_status 403 POST "/api/orgs/preview/datasets/default/golden-records/entity/$phase"
	  done
	  for action in suppress unsuppress protect unprotect verify unverify delete undelete unmatch; do
	    check_browser_status 403 POST "/api/orgs/preview/datasets/default/records/$action"
	  done
	  for path in /preview/default/sources /preview/default/sources/new \
	    /preview/default/duplicates /preview/default/records /preview/default/records/entity \
	    /preview/default/settings/config; do
	    check_browser_status 307 GET "$path"
	  done
	  for endpoint in er-browser-preview:8002 er-web-preview:3000; do
	    curl -fsS --max-time 10 "http://$endpoint/api/contact" > "/tmp/contact-$endpoint"
	  done
	  cmp /tmp/contact-er-browser-preview:8002 /tmp/contact-er-web-preview:3000
	  case "$(cat /tmp/contact-er-browser-preview:8002)" in
	    "{\"enabled\":true}") contact_status=403 ;;
	    "{\"enabled\":false}") contact_status=503 ;;
	    *) exit 1 ;;
	  esac
	  # A request without an Origin header cannot queue a submission.
	  for endpoint in er-browser-preview:8002 er-web-preview:3000; do
	    code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 \
	      -H "Content-Type: application/json" --data "{}" "http://$endpoint/api/contact")
	    echo "$endpoint /api/contact (no origin) -> $code"
	    [ "$code" = "$contact_status" ] || exit 1
	  done
	  # Neither request records a page count in the deployed environment.
	  for endpoint in er-browser-preview:8002 er-web-preview:3000; do
	    code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 \
	      -X POST -H "Sec-Fetch-Site: same-origin" -H "X-DupeZero-Page: /docs/api" \
	      "http://$endpoint/api/site-analytics")
	    [ "$code" = "403" ] || exit 1
	    code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 \
	      -X POST -H "Sec-Fetch-Site: same-origin" -H "X-DupeZero-Page: /legal/terms" \
	      -H "Cookie: er_privacy_v1=essential+pages" "http://$endpoint/api/site-analytics")
	    [ "$code" = "400" ] || exit 1
	    echo "$endpoint refused page counts without consent or outside the public sitemap"
	  done
	  source_api=/app-api/orgs/preview/datasets/default
	  for path in "" /sources /sources/activations/01234567-1234-1234-1234-0123456789ab /s3-ingest /imports/receipts; do
	    check_browser_status 401 GET "$source_api$path"
	  done
	  for path in /sources/mapping /sources/drafts /sources/analysis /sources/activations /imports; do
	    check_browser_status 403 POST "$source_api$path"
	  done
	  code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 http://er-customer-api-preview:8001/readyz)
	  echo "er-customer-api-preview /readyz -> $code"
	  [ "$code" = "200" ] || exit 1
	  code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 http://er-api-preview:8000/readyz)
	  echo "er-api-preview /readyz -> $code"
	  [ "$code" = "200" ] || exit 1
	  code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 http://er-web-preview:3000/api/healthz)
	  echo "er-web-preview /api/healthz -> $code"
	  [ "$code" = "200" ] || exit 1
	  # Release the calculator after both the website relay and direct Rust
	  # listener serve the same result. The public edge moves separately.
	  check_pricing() {
	    records=$1
	    state=$2
	    payload=$(printf "{\"quote\":{\"records\":%s,\"term\":\"monthly\",\"support\":false}}" "$records")
	    for endpoint in er-browser-preview:8002 er-web-preview:3000; do
	      curl -fsS --max-time 10 -H "Content-Type: application/json" --data "$payload" \
	        "http://$endpoint/api/pricing/estimate" > "/tmp/estimate-$endpoint"
	    done
	    cmp /tmp/estimate-er-browser-preview:8002 /tmp/estimate-er-web-preview:3000
	    grep -F "\"status\":\"$state\"" /tmp/estimate-er-browser-preview:8002 >/dev/null
	    echo "both preview services returned the same $state estimate for $records records"
	  }
	  check_pricing 150 free
	  check_pricing 25000 priced
	  # An absent cookie would short-circuit in the web adapter. An unissued
	  # cookie exercises the Rust session lookup and its PostgreSQL schema.
	  code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 \
	    --cookie "er_session=unissued-deployment-readiness-cookie" http://er-web-preview:3000/api/auth/session)
	  echo "er-web-preview /api/auth/session (unissued cookie) -> $code"
	  [ "$code" = "401" ] || exit 1
	  # An unissued session cannot change state. Checking the private route
	  # here also distinguishes the new Rust handler from the prior image.
	  code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 \
	    -X DELETE -H "Authorization: Session unissued-deployment-readiness-cookie" \
	    http://er-api-preview:8000/internal/web/impersonation)
	  echo "er-api-preview /internal/web/impersonation (unissued session) -> $code"
	  [ "$code" = "401" ] || exit 1
	  # The new browser adapter asks Rust to validate this empty JSON object.
	  # It cannot create a session, send mail, or touch an existing account.
	  code=$(curl -sS -o /dev/null -w "%{http_code}" --max-time 10 \
	    -H "Content-Type: application/json" --data "{}" http://er-web-preview:3000/api/auth/login)
	  echo "er-web-preview /api/auth/login (empty credentials) -> $code"
	  [ "$code" = "422" ] || exit 1
	' sh "$target_assets" "$live_assets" "$target_reference" "$target_marketing" "$live_marketing"
echo "the $TARGET colour serves through its own Services"
