import type { Metadata } from "next";
import Link from "next/link";
import { DocumentLink } from "@/components/document-link";

import { Breadcrumbs, LastUpdated, PAGE_UPDATED, SHARE_IMAGE } from "@/components/marketing/seo";
import { ApiStoryboard } from "@/components/marketing/docs/api-storyboard";
import { CodeExample } from "@/components/marketing/docs/code-example";
import { DeveloperReference } from "@/components/marketing/docs/developer-reference";
import "@/components/marketing/docs/docs.css";
import { MarketingCut } from "@/components/marketing/cut";
import { SceneBeats, ScrollScene } from "@/components/marketing/scene/scroll-scene";
import { PRICING_CONFIG } from "@/lib/pricing/config";
import { SUPPORT_CONTACT_PATH } from "@/lib/site/contacts";

/** The free plan's records, as er-server enforces them (#1619). */
const FREE_PLAN_RECORDS = PRICING_CONFIG.FREE_PLAN_RECORDS.toLocaleString("en-US");

export const dynamic = "force-static";
export const metadata: Metadata = {
  title: "Developer docs",
  description:
    "Organization and dataset concepts, authentication, ingestion, resolution, results, corrections, and the current DupeZero API reference.",
  alternates: { canonical: "/docs" },
  openGraph: { title: "DupeZero developer docs", url: "/docs", images: [SHARE_IMAGE] },
  twitter: {
    card: "summary_large_image",
    title: "DupeZero developer docs",
    images: [{ url: SHARE_IMAGE.url, alt: SHARE_IMAGE.alt }],
  },
};
const CONTENTS: [string, string][] = [
  ["overview", "Start here"],
  ["walkthrough", "The workflow, call by call"],
  ["organizations", "Organizations & datasets"],
  ["authentication", "Authentication & roles"],
  ["configuration", "Sources & configuration"],
  ["ingestion", "Submit records"],
  ["jobs", "Run & monitor"],
  ["results", "Retrieve results"],
  ["corrections", "Review & correct"],
  ["ai", "AI through the API"],
  ["integrations", "Integrations"],
  ["errors", "Errors & retries"],
  ["usage", "Usage & pricing"],
  ["reference", "API reference"],
  ["dataset-reference", "Dataset operations"],
  ["org-reference", "Organization operations"],
  ["operator-reference", "Operator operations"],
  ["schemas", "Schemas & contract gaps"],
];
const links = (
  <>
    {CONTENTS.map(([id, title]) => (
      <a href={`#${id}`} key={id}>
        {title}
      </a>
    ))}
  </>
);

/** The overview's six steps, as the walkthrough's beats. */
const WALKTHROUGH = [
  {
    title: "Obtain a scoped key.",
    body: "An administrator mints an organization-scoped key. The response shows it once, and every later call sends it as a bearer token.",
  },
  {
    title: "Create the dataset.",
    body: "Give it a name and an entity type. The name becomes the path of every call that follows, and the dataset reports active once it can take records.",
  },
  {
    title: "Store a configuration.",
    body: "Post the YAML as a draft. The version number it returns is the one you publish.",
  },
  {
    title: "Publish it, then send records.",
    body: "Publish that version, then upload a source's delivery. The upload answers with the job that processes it.",
  },
  {
    title: "Follow the job, then read the results.",
    body: "Poll the job until it succeeds, then list the duplicate groups: Meridian Supply's three records are one entity.",
  },
  {
    title: "Inspect it, then correct it.",
    body: (
      <>
        Read the entity with its members and lineage, then record a lasting decision: these two
        records always match. It is staged until the next apply.{" "}
        <a className="story-text-link" href="#corrections">
          How corrections apply
        </a>
      </>
    ),
  },
];

/** The page inside its cut: see cut.tsx. */
export default function DocsPage() {
  return (
    <MarketingCut>
      <DocsPageContent />
    </MarketingCut>
  );
}

function DocsPageContent() {
  return (
    <div className="developer-docs" data-testid="developer-docs">
      <aside className="docs-sidebar">
        <p className="story-eyebrow">Developer docs</p>
        <nav aria-label="Documentation contents">{links}</nav>
      </aside>
      <details className="docs-mobile-contents">
        <summary>On this page</summary>
        <nav aria-label="Mobile documentation contents">{links}</nav>
      </details>
      <article className="docs-article">
        <Breadcrumbs path="/docs" label="Docs" />
        <LastUpdated iso={PAGE_UPDATED["/docs"] ?? ""} />
        <section id="overview">
          <p className="story-eyebrow">The details behind the flow</p>
          <h1>Build with DupeZero.</h1>
          <p className="docs-lead">
            Configure a dataset. Submit records. Resolve identities. Retrieve results with their
            evidence.
          </p>
          <p>
            This guide documents the Rust control-plane API as it exists today. The signed-in web
            application calls it through a server-side backend-for-frontend. A browser session
            cookie is not a control-plane API credential.
          </p>
          <p>
            <strong>
              The API is at <code>https://api.dupezero.com</code>.
            </strong>{" "}
            The contract is published, in full, at{" "}
            <DocumentLink href="/docs/api">/docs/api</DocumentLink>, and an organization admin
            creates keys under <em>Settings → API keys</em>. The examples below read the origin, the
            organization, the dataset and the key from environment variables. For integration help,{" "}
            <Link href={SUPPORT_CONTACT_PATH}>contact support</Link>.
          </p>
          <CodeExample label="Client environment">{`# The API origin, without a trailing slash.
export ER_API_ORIGIN='https://api.dupezero.com'
export ER_ORG='your-org'
export ER_DATASET='contacts'
# Set ER_API_KEY through your secret manager or local shell.
# Never put an operator token in browser code.`}</CodeExample>
          <ol>
            <li>Provision an organization and obtain a scoped key.</li>
            <li>Create or select a dataset and wait for it to become active.</li>
            <li>Configure sources, identity comparisons, review policy, and survivorship.</li>
            <li>Publish a validated configuration, then submit a source delivery.</li>
            <li>Monitor the returned job and retrieve results after success.</li>
            <li>Inspect evidence and apply corrections through reconciliation.</li>
          </ol>
        </section>
        <section id="walkthrough">
          <p className="story-eyebrow">Watch the calls</p>
          <h2>The workflow, call by call.</h2>
          <p>
            The same six steps as the requests a client makes. Each response hands the next call
            what it needs, outlined where it is returned and where it is used. Values are
            illustrative and responses abbreviated; every field is in the reference below.
          </p>
          <ScrollScene name="api-storyboard" beats={WALKTHROUGH.length} stage={<ApiStoryboard />}>
            <SceneBeats beats={WALKTHROUGH} />
          </ScrollScene>
        </section>
        <section id="organizations">
          <h2>One organization. Multiple datasets.</h2>
          <p>
            An organization is the ownership and authorization boundary. It contains datasets, keys,
            connections, and organization-level settings. A dataset is a separate resolution
            workspace with its own source mappings, configuration versions, models, jobs, and
            results. The same upstream system can feed several datasets through their separately
            configured mappings.
          </p>
          <p>
            Paths use the organization and dataset routing names:{" "}
            <code>
              /v1/orgs/{"{org}"}/datasets/{"{ds}"}
            </code>
            . Do not substitute a display name or assume a dataset’s entity identifiers belong to
            another dataset.
          </p>
          <p>
            Dataset creation supports <code>person</code> and <code>account</code> entity types,
            fixed at creation. An organization admin key creates a dataset; the service provisions
            its storage and seeds a starter configuration as version 1. Supplying infrastructure
            paths and lake settings requires operator access.
          </p>
          <CodeExample label="Create a person dataset">{`curl --fail-with-body -X POST \
  "$ER_API_ORIGIN/v1/orgs/$ER_ORG/datasets" \
  -H "Authorization: Bearer $ER_API_KEY" \
  -H 'Content-Type: application/json' \
  --data '{"name":"contacts","display_name":"Contacts","entity_type":"person"}'`}</CodeExample>
          <p>
            Creation returns 202 with a <code>job_id</code>: poll that job, or fetch the dataset
            until its <code>state</code> is <code>active</code>, before publishing configuration or
            submitting work. A dataset still provisioning refuses publication with 409. If
            auto-provisioning is unavailable, have the operator configure the environment; inventing
            a lake path is not a client-side workaround.
          </p>
        </section>
        <section id="authentication">
          <h2>Authentication and roles</h2>
          <p>
            Send <code>Authorization: Bearer &lt;credential&gt;</code> on control-plane requests.
            Organization API keys have the form <code>erk_&lt;key_id&gt;_&lt;secret&gt;</code>. The
            server derives organization scope and role from the stored key. Headers cannot promote a
            caller.
          </p>
          <table>
            <thead>
              <tr>
                <th>Role</th>
                <th>Typical authority</th>
              </tr>
            </thead>
            <tbody>
              <tr>
                <td>viewer</td>
                <td>Read datasets, results, and evidence.</td>
              </tr>
              <tr>
                <td>steward</td>
                <td>Submit deliveries and jobs; record review decisions and corrections.</td>
              </tr>
              <tr>
                <td>admin</td>
                <td>
                  Manage configuration and organization settings; create auto-provisioned datasets.
                </td>
              </tr>
              <tr>
                <td>operator</td>
                <td>Provision infrastructure and operate cross-organization service surfaces.</td>
              </tr>
            </tbody>
          </table>
          <p>
            The hierarchy is viewer → steward → admin → operator. Each endpoint still applies its
            own guard. An invalid or missing credential returns 401; insufficient authority within
            the organization returns 403; an organization outside the key’s scope returns 404.
          </p>
          <CodeExample label="List datasets">{`curl --fail-with-body \
  "$ER_API_ORIGIN/v1/orgs/$ER_ORG/datasets" \
  -H "Authorization: Bearer $ER_API_KEY"`}</CodeExample>
          <p>
            This endpoint returns a bare JSON array, not an <code>items</code> envelope. Keep keys
            in server-side integrations, rotate them yourself (an organization admin creates and
            revokes keys under <em>Settings → API keys</em>), and use the least role your workflow
            needs.
          </p>
        </section>
        <section id="configuration">
          <h2>Sources, matching, and survivorship</h2>
          <p>
            A published dataset configuration defines the source names, mapped fields,
            standardization, blocking, comparisons, model behavior, and survivorship used by
            resolution. Uploads reference a source name already present in that active
            configuration. Adding a source to the marketing example does not configure a real
            dataset.
          </p>
          <p>
            Read the active configuration at{" "}
            <code>
              GET /v1/orgs/{"{org}"}/datasets/{"{ds}"}/config
            </code>
            . Changing it is three steps, each with an admin key: validate a candidate, store it as
            a draft version, then publish that version. Validation stores nothing and queues
            nothing; it runs every check publication runs and reports all of them at once.
          </p>
          <CodeExample label="Validate a candidate configuration">{`# config.yaml is your dataset configuration.
python3 -c 'import json; print(json.dumps({"yaml": open("config.yaml").read()}))' > config-request.json
curl --fail-with-body -X POST \
  "$ER_API_ORIGIN/v1/orgs/$ER_ORG/datasets/$ER_DATASET/config/validate" \
  -H "Authorization: Bearer $ER_API_KEY" \
  -H 'Content-Type: application/json' \
  --data-binary @config-request.json
# {"valid":false,"problems":["source \`crm\` maps \`emial\`, which is not a canonical person attribute (one of: …)"],
#  "config_hash":"…","tier":"C","changed_blocks":["sources"]}`}</CodeExample>
          <CodeExample label="Store and publish a draft">{`curl --fail-with-body -X POST \
  "$ER_API_ORIGIN/v1/orgs/$ER_ORG/datasets/$ER_DATASET/config/versions" \
  -H "Authorization: Bearer $ER_API_KEY" \
  -H 'Content-Type: application/json' \
  --data-binary @config-request.json          # -> {"version": 2, "state": "draft", ...}
curl --fail-with-body -X POST \
  "$ER_API_ORIGIN/v1/orgs/$ER_ORG/datasets/$ER_DATASET/config/versions/2/publish" \
  -H "Authorization: Bearer $ER_API_KEY"      # -> {"tier": "C", "jobs_enqueued": [...], ...}`}</CodeExample>
          <h3>What a customer configuration may contain</h3>
          <ul>
            <li>
              <strong>Sources.</strong> Each <code>sources.&lt;name&gt;</code> entry maps your own
              column names onto canonical attributes, and names the column carrying the record key (
              <code>record_id_column</code>) and the change timestamp (
              <code>updated_at_column</code>). Person datasets map <code>given_name</code>,{" "}
              <code>family_name</code>, <code>email</code>, <code>phone</code>,{" "}
              <code>address_line</code>, <code>addr_city</code>, <code>addr_region</code>,{" "}
              <code>addr_postal</code> and <code>birth_date</code>; account datasets map{" "}
              <code>company_name</code>, <code>domain</code>, <code>phone</code>,{" "}
              <code>addr_street</code>, <code>addr_city</code>, <code>addr_region</code> and{" "}
              <code>addr_postal</code>. Any other attribute is refused, each of your columns may
              carry one attribute, and every source needs a distinct <code>priority_rank</code>.
            </li>
            <li>
              <strong>Matching.</strong> <code>blocking</code>, <code>constraints</code>,{" "}
              <code>comparisons</code>, <code>comparison_groups</code>, <code>thresholds</code> and{" "}
              <code>models</code> may name only standardized columns of the dataset’s entity type,
              and an ensemble member must have an active model version.
            </li>
            <li>
              <strong>Survivorship.</strong> <code>survivorship</code> and{" "}
              <code>survivorship_groups</code> choose which value reaches the golden record.
            </li>
            <li>
              <strong>Operator-only blocks.</strong> <code>tenant</code>, <code>storage</code>,{" "}
              <code>versions</code>, <code>training</code>, <code>clustering</code>,{" "}
              <code>coherence</code> and <code>generator</code> describe the deployment. An admin
              key may carry them unchanged but not change them; validation reports such a change and
              publication refuses it with 403.
            </li>
          </ul>
          <p>
            The entity type is fixed when the dataset is created, so a configuration declaring the
            other type is refused. Arbitrary entity schemas are not supported: a dataset resolves
            people or accounts through the attributes above.
          </p>
          <h3>What publishing does, and how to roll back</h3>
          <p>
            Publishing classifies what changed against the dataset’s active configuration and queues
            the matching rebuild: a threshold or survivorship change re-clusters (tier A), a
            blocking, constraint or ensemble change re-scores (tier B), and a source,
            standardization or comparison change retrains and rebuilds (tier C, also every first
            publish). Versions are immutable: an edit is a new draft. Every run records the{" "}
            <code>config_hash</code> it executed under, the same value validation and the version
            report, so a later publish never changes what an earlier run meant. To roll back,
            publish an earlier version number again; it is classified and rebuilt like any other
            publish.
          </p>
          <p>
            A saved draft is not the active configuration, and a refused publication needs a
            configuration correction, not a blind retry. Matching decides which records belong
            together. Survivorship decides which field values appear on the resulting golden record.
            Keep these decisions separate.
          </p>
        </section>
        <section id="ingestion">
          <h2>Submit a source delivery</h2>
          <p>
            The file-ingestion endpoint accepts a multipart field named <code>file</code> and a
            required <code>source</code> query parameter. The source must exist in the active
            dataset configuration. The dataset must be active and have a configured delivery
            location.
          </p>
          <CodeExample label="Upload a CSV delivery">{`curl --fail-with-body -X POST \
  "$ER_API_ORIGIN/v1/orgs/$ER_ORG/datasets/$ER_DATASET/imports?source=crm" \
  -H "Authorization: Bearer $ER_API_KEY" \
  -F 'file=@records.csv;type=text/csv'`}</CodeExample>
          <p>
            The server stages an immutable delivery and enqueues its consumer. A successful upload
            returns HTTP 202 with <code>delivery_id</code> and a <code>job</code> object. Record
            both. Accepted means queued, not resolved.
          </p>
          <CodeExample label="Upload response shape (abbreviated)">{`{
  "delivery_id": "<delivery identifier>",
  "job": { "id": "<job identifier>", "state": "queued", "...": "additional job fields" }
}`}</CodeExample>
          <CodeExample label="Push JSON records">{`curl --fail-with-body -X POST \
  "$ER_API_ORIGIN/v1/orgs/$ER_ORG/datasets/$ER_DATASET/records/ingest" \
  -H "Authorization: Bearer $ER_API_KEY" \
  -H 'Content-Type: application/json' \
  -H 'Idempotency-Key: crm-export-2026-11-26' \
  --data '{"source":"crm","records":[{"crm_id":"C1","first_name":"Ada"}]}'`}</CodeExample>
          <h3>Files larger than one request</h3>
          <p>
            A file above the import cap goes through a resumable upload. Open it with the file’s
            exact size and SHA-256; the response gives <code>part_size</code>,{" "}
            <code>part_count</code> and a <code>part_url</code>. PUT each part’s raw bytes (every
            part but the last is exactly <code>part_size</code>), in any order, resending any that
            fail. After an interruption, <code>GET</code> the upload: <code>parts_received</code>{" "}
            lists what you need not send again. Completing checks every part is present and the
            assembled file matches the declared size and digest, then returns the same 202 receipt
            an import does; completing again returns that receipt rather than a second delivery.
          </p>
          <CodeExample label="Resumable upload">{`size=$(wc -c < big.csv); sha=$(shasum -a 256 big.csv | cut -d' ' -f1)
curl --fail-with-body -X POST "$ER_API_ORIGIN/v1/orgs/$ER_ORG/datasets/$ER_DATASET/uploads" \
  -H "Authorization: Bearer $ER_API_KEY" -H 'Content-Type: application/json' \
  --data "{\"source\":\"crm\",\"bytes\":$size,\"sha256\":\"$sha\"}"
# -> {"upload_id":"…","part_size":67108864,"part_count":3,"part_url":"/v1/…/parts/{part}",…}
split -b 67108864 -d -a 5 big.csv part-
n=1; for f in part-*; do
  curl --fail-with-body -X PUT "$ER_API_ORIGIN/v1/orgs/$ER_ORG/datasets/$ER_DATASET/uploads/$UPLOAD/parts/$n" \
    -H "Authorization: Bearer $ER_API_KEY" -H 'Content-Type: application/octet-stream' \
    --data-binary @"$f"; n=$((n+1))
done
curl --fail-with-body -X POST "$ER_API_ORIGIN/v1/orgs/$ER_ORG/datasets/$ER_DATASET/uploads/$UPLOAD/complete" \
  -H "Authorization: Bearer $ER_API_KEY"   # -> 202 {"delivery_id": …, "job": {…}}`}</CodeExample>
          <p>
            A part is at most 64 MiB (and never more than the import cap), an upload at most 10,000
            parts. A wrong-size part is refused with 422; a missing part or a digest mismatch makes
            completion a 422 that names the problem and keeps the parts, so resend the part that
            differs and complete again — each part’s response carries its SHA-256 for comparison. An
            upload expires 24 hours after it opens (410 from then on) and its parts are then
            removed; <code>DELETE</code> abandons one sooner. Uploads are scoped to their dataset:
            another dataset’s upload id is a 404.
          </p>
          <h3>Retrying safely</h3>
          <p>
            Send an <code>Idempotency-Key</code> header on every delivery — 1 to 255 visible ASCII
            characters, scoped to the dataset and source. If a request times out, resend it with the
            same key and the same bytes: you receive the original 202 receipt, the same{" "}
            <code>delivery_id</code> and job, with <code>Idempotent-Replayed: true</code>, and no
            second run is queued. Reusing a key for different bytes returns 409 naming the delivery
            that owns it; new data needs a new key. Without a key every request is a new delivery.
          </p>
          <h3>What a delivery changes</h3>
          <p>
            Deliveries <strong>upsert</strong>: each row adds or replaces the record with its source
            record key, and nothing a delivery omits is deleted, so an interrupted or partial upload
            can never remove data. <code>mode=upsert</code> may be stated explicitly;{" "}
            <code>mode=full_refresh</code> is refused with 422 rather than silently ignored. Remove
            records explicitly with <code>POST …/records/delete</code>.
          </p>
          <h3>From receipt to result</h3>
          <table>
            <thead>
              <tr>
                <th>State</th>
                <th>How you see it</th>
              </tr>
            </thead>
            <tbody>
              <tr>
                <td>accepted</td>
                <td>
                  202 with <code>delivery_id</code> and <code>job</code>: the bytes are stored
                  immutably and the run is queued. The run reads exactly these bytes, under the
                  source mapping published when they were accepted.
                </td>
              </tr>
              <tr>
                <td>rejected</td>
                <td>
                  422 before anything is stored: an undeclared column, a missing source, an empty
                  push, a bad key or mode.
                </td>
              </tr>
              <tr>
                <td>queued / running / failed / succeeded</td>
                <td>
                  <code>GET …/jobs/{"{job_id}"}</code>; a failed job carries{" "}
                  <code>error_class</code> and <code>error_detail</code>, and its{" "}
                  <code>run_id</code> once a run started.
                </td>
              </tr>
              <tr>
                <td>result available</td>
                <td>
                  The job succeeded; read duplicates, golden records and lineage. The delivery also
                  appears in <code>GET …/imports</code>.
                </td>
              </tr>
            </tbody>
          </table>
          <p>
            Limits: a JSON push carries at most 10,000 records; a file import is capped by the
            deployment’s configured import size and returns 413 above it — use a resumable upload
            for anything larger. Files are CSV with a header row naming the source’s mapped columns;
            JSON records are objects keyed by the same column names. Other failures: inactive
            dataset 409, unavailable delivery storage 503 (retry with backoff and the same key).
          </p>
        </section>
        <section id="jobs">
          <h2>Run and monitor</h2>
          <p>
            An upload already returns the job consuming its delivery. Poll that job rather than
            automatically enqueueing a second full run. For separately requested processing, the job
            endpoint accepts <code>kind</code>, optional <code>priority</code>, and an optional
            configured <code>segment</code> name.
          </p>
          <CodeExample label="Request a resolution run">{`curl --fail-with-body -X POST \
  "$ER_API_ORIGIN/v1/orgs/$ER_ORG/datasets/$ER_DATASET/jobs" \
  -H "Authorization: Bearer $ER_API_KEY" \
  -H 'Content-Type: application/json' \
  --data '{"kind":"run_all_full"}'`}</CodeExample>
          <CodeExample label="Read job status">{`curl --fail-with-body \
  "$ER_API_ORIGIN/v1/orgs/$ER_ORG/datasets/$ER_DATASET/jobs/$ER_JOB_ID" \
  -H "Authorization: Bearer $ER_API_KEY"`}</CodeExample>
          <p>
            Track queued, running, succeeded, failed, and canceled states. A successful submission
            is HTTP 202; the eventual job outcome is separate. Inspect task details for failed work.
            Resume, cancel, and task-clear operations have distinct effects; check their reference
            entries instead of recreating jobs indiscriminately.
          </p>
          <p>
            Use a bounded polling interval with backoff in your client. A segment is a name from
            published configuration, not SQL supplied by the request. Unknown segments are rejected
            at submission.
          </p>
        </section>
        <section id="results">
          <h2>Retrieve results and evidence</h2>
          <p>
            Three moments are distinct. A delivery is <strong>accepted</strong> when you hold its
            202 receipt; resolution is <strong>complete</strong> when that receipt’s job succeeds;
            and the results below are then the product — duplicate groups, golden records, lineage
            and exports. Writing results back into your own systems is a separate step: for
            Salesforce, merges, upserts and Lead conversions are previewed, approved and applied
            through their own operations and journal, never as a side effect of a run.
          </p>
          <p>
            The golden-record list is an <strong>Apache Arrow IPC stream</strong>, not JSON. Read{" "}
            <code>application/vnd.apache.arrow.stream</code> with an Arrow-capable client. The
            response headers carry <code>x-er-snapshot</code> and, when another page exists,{" "}
            <code>x-er-next-cursor</code>.
          </p>
          <CodeExample label="Download a golden-record page">{`curl --fail-with-body --get \
  "$ER_API_ORIGIN/v1/orgs/$ER_ORG/datasets/$ER_DATASET/golden-records" \
  -H "Authorization: Bearer $ER_API_KEY" \
  --data-urlencode 'limit=100' \
  --dump-header result-headers.txt \
  --output records.arrow`}</CodeExample>
          <p>
            For the next page, send the returned opaque value as the <code>cursor</code> query
            parameter. Keep query filters such as <code>q</code> consistent across that traversal.
            The cursor pins the snapshot; do not decode, edit, or construct it. An invalid cursor
            returns 422. Historical snapshots may become unavailable after retention and
            maintenance.
          </p>
          <p>
            <code>GET …/golden-records/{"{entity_id}"}</code> returns JSON detail with members,
            lineage, and events. Its optional <code>snapshot</code> parameter requests a historical
            version. Do not parse a list response as if it were a detail response.
          </p>
          <p>
            Other collections vary: some return bare arrays, some wrap rows under a named key, and
            some return pagination metadata. Each reference entry includes the generated envelope
            where available. There is no universal collection wrapper.
          </p>
        </section>
        <section id="corrections">
          <h2>Review, correct, reconcile</h2>
          <p>
            Use match evidence to understand a proposed grouping before deciding. Review policy
            determines which matches can proceed automatically and which need a person. A
            dataset&apos;s <code>review.ai</code> policy is off by default; set to{" "}
            <code>recommend</code>, AI adds a recommendation to each pair, and set to{" "}
            <code>decide</code>, it resolves the pairs it answers at or above{" "}
            <code>min_confidence</code>, at most <code>max_decisions_per_run</code> per run, and
            leaves the rest for a person. Every AI decision is logged under the AI&apos;s name with
            its reasons and can be undone, and turning AI off for the organization stops it.
          </p>
          <p>
            Assertions record that records must match or must remain separate. Unmerge splits
            selected members out of an entity. These changes may be staged until reconciliation
            applies them; an accepted correction is not the same thing as a refreshed golden record.
          </p>
          <CodeExample label="Request an unmerge">{`curl --fail-with-body -X POST \
  "$ER_API_ORIGIN/v1/orgs/$ER_ORG/datasets/$ER_DATASET/golden-records/$ER_ENTITY_ID/unmerge" \
  -H "Authorization: Bearer $ER_API_KEY" \
  -H 'Content-Type: application/json' \
  --data '{"records":["<member-record-key>"],"apply_now":true}'`}</CodeExample>
          <h3>The core review workflow</h3>
          <p>
            Everything a reviewer does in the app is available to an integration with a steward key;
            an admin defines tags. The subset most customers need:
          </p>
          <table>
            <thead>
              <tr>
                <th>Decision</th>
                <th>Operation</th>
              </tr>
            </thead>
            <tbody>
              <tr>
                <td>See what needs a person</td>
                <td>
                  <code>GET …/reviews</code> (filter by <code>status</code>, <code>reason</code>,
                  probability band), <code>GET …/reviews/{"{id}"}</code>
                </td>
              </tr>
              <tr>
                <td>Approve or reject a proposed match</td>
                <td>
                  <code>POST …/reviews/bulk-resolve</code> with <code>match</code>,{" "}
                  <code>no_match</code> or <code>dismiss</code> per review, and{" "}
                  <code>apply_now</code> to reconcile at once
                </td>
              </tr>
              <tr>
                <td>Take a record out of its group for good</td>
                <td>
                  <code>POST …/records/unmatch</code> — it can never re-attach to those members
                </td>
              </tr>
              <tr>
                <td>Split, or force, a grouping</td>
                <td>
                  <code>POST …/golden-records/{"{id}"}/unmerge</code>, <code>POST …/merges</code>,{" "}
                  <code>POST …/assertions</code>
                </td>
              </tr>
              <tr>
                <td>Label entities and reviews</td>
                <td>
                  <code>POST /v1/orgs/{"{org}"}/tags</code>, <code>POST …/tags/{"{id}"}/apply</code>
                  , <code>GET …/taggings</code>
                </td>
              </tr>
              <tr>
                <td>See what changed</td>
                <td>
                  <code>GET …/runs</code>, <code>GET …/runs/{"{run_id}"}/entity-events</code>,{" "}
                  <code>GET …/golden-records/{"{id}"}</code> for lineage
                </td>
              </tr>
            </tbody>
          </table>
          <p>
            A decision with <code>apply_now</code> returns an <code>apply_job</code>; read results
            once that job succeeds. Approving a match here changes resolution results only — merging
            the records in an external system is provider writeback.
          </p>
          <p>
            Inspect the returned state and any queued job before reading the final result. A
            correction preserves the decision history and changes reconciliation; it does not
            retrain the probability model. Conflicting assertions require resolution, not silent
            precedence. The contradiction inspection operation exposes those conflicts.
          </p>
        </section>
        <section id="ai">
          <h2>AI through the API</h2>
          <p>
            Every AI feature in the app is an operation here, with your key. They all follow three
            rules. The model sees what the operation names: statistics, value shapes and config
            text, never your values, except where a pair&apos;s own fields are the question. Nothing
            is applied: a suggestion is something you accept, and a decision is something you can
            undo. If your organization has switched AI off, each operation says so in a documented
            way instead of failing.
          </p>
          <table>
            <thead>
              <tr>
                <th>Question</th>
                <th>Operation</th>
                <th>With AI off</th>
              </tr>
            </thead>
            <tbody>
              <tr>
                <td>Does this pair describe one entity?</td>
                <td>
                  <code>POST …/reviews/{"{id}"}/recommend</code> (steward): a verdict, a confidence
                  and the reason, or an <code>abstention</code>
                </td>
                <td>
                  <code>409</code> with the reason
                </td>
              </tr>
              <tr>
                <td>Let AI decide the uncertain pairs</td>
                <td>
                  <code>review.ai</code> in the dataset config, then <code>POST …/ai-review</code>{" "}
                  (admin) or the next run; <code>GET …/ai-adjudications</code> lists what it
                  decided, and <code>POST …/reviews/{"{id}"}/undo-ai</code> takes one back
                </td>
                <td>
                  <code>409</code>; nothing runs
                </td>
              </tr>
              <tr>
                <td>Which column is the key, and what maps where?</td>
                <td>
                  <code>POST …/source-analysis</code> (steward) with a delivered <code>source</code>{" "}
                  or a <code>sample</code> of column statistics
                </td>
                <td>
                  <code>200</code> from the statistics alone, <code>ai_status: off</code>
                </td>
              </tr>
              <tr>
                <td>Which value should win each golden field?</td>
                <td>
                  <code>POST …/survivorship/suggest</code> (steward); apply what you accept to a
                  draft and send it to <code>POST …/survivorship/preview</code>
                </td>
                <td>
                  <code>200</code> from the statistics alone, <code>ai_status: off</code>
                </td>
              </tr>
              <tr>
                <td>What does this rule do, and can you write the change?</td>
                <td>
                  <code>POST …/config/explain</code> (viewer) with one rule&apos;s text;{" "}
                  <code>POST …/config/draft</code> (admin) with a sentence, or{" "}
                  <code>POST …/config/starter</code> (admin) for starting matching rules. Nothing is
                  stored: send the YAML you keep to <code>POST …/config/versions</code>
                </td>
                <td>
                  <code>409</code> with the reason
                </td>
              </tr>
              <tr>
                <td>What does this profile mean for matching?</td>
                <td>
                  <code>POST …/profile/explain</code> (viewer) with the <code>subject</code>,{" "}
                  <code>source</code> and <code>tier</code> of a stored profile: prose, and draft
                  blocking rules to review
                </td>
                <td>
                  <code>409</code> with the reason
                </td>
              </tr>
              <tr>
                <td>Can this golden record be filled in or tidied?</td>
                <td>
                  <code>POST …/golden-records/{"{entity_id}"}/enrich</code> (steward): suggested
                  values for its fields; apply one you accept as an override
                </td>
                <td>
                  <code>409</code> with the reason
                </td>
              </tr>
            </tbody>
          </table>
          <CodeExample label="Ask about one pair">{`curl --fail-with-body -X POST \
  "$ER_API_ORIGIN/v1/orgs/$ER_ORG/datasets/$ER_DATASET/reviews/$ER_REVIEW_ID/recommend" \
  -H "Authorization: Bearer $ER_API_KEY"`}</CodeExample>
          <p>
            Each call is metered against your organization. If your organization uses its own model
            key, calls through <code>api.dupezero.com</code> use it. Without any key, the operations
            that need one answer <code>503</code> and say why.
          </p>
        </section>
        <section id="integrations">
          <h2>Connect the systems you use</h2>
          <p>
            Source transport, dataset mapping, and destination delivery are separate concerns.
            Salesforce-specific connections and writeback live alongside shared ingestion and result
            contracts. File deliveries, object storage, and custom clients should reuse those shared
            contracts where supported.
          </p>
          <p>
            <strong>Custom integrations:</strong> the landing-page example shows Google Sheets,
            SFTP, Shopify, HubSpot and ZoomInfo as custom integrations, scoped and built with you.
            None is a ready connector. Read access, permitted write operations, field mappings, and
            account entitlements are established per customer before a read or write path is
            promised.
          </p>
          <h3>Amazon S3 connections</h3>
          <p>
            An S3 connection reads deliveries from a bucket in your AWS account, sends results to
            one, or both. DupeZero holds no access key for it. It assumes a role you create, with an
            external ID it generates. Create the connection with the bucket, prefix, region and role
            ARN; the response&apos;s <code>settings.external_id</code> is that ID. DupeZero always
            generates it: a request that supplies <code>settings.external_id</code>, on create or on
            a patch, is refused with a 422, and the ID never changes for the life of the connection.
            Then read <code>GET /v1/orgs/&#123;org&#125;/connections/aws-principal</code> for the
            principal to trust, give the role the trust policy below, and test the connection with{" "}
            <code>POST /v1/orgs/&#123;org&#125;/connections/&#123;id&#125;/test</code>.
          </p>
          <CodeExample label="The role's trust policy">{`{
  "Version": "2012-10-17",
  "Statement": [
    {
      "Effect": "Allow",
      "Principal": { "AWS": "<principal>" },
      "Action": "sts:AssumeRole",
      "Condition": {
        "StringEquals": { "sts:ExternalId": "<the connection's external_id>" }
      }
    }
  ]
}`}</CodeExample>
          <p>
            <code>principal</code> is the one DupeZero role that assumes roles in customer accounts,
            for the environment serving your organization. It is the only principal the policy
            needs: no <code>sts:TagSession</code>, and no account root to narrow. (The response also
            carries <code>principal_arn_like</code>, which is deprecated and always equals{" "}
            <code>principal</code>.) The external ID belongs to one connection, so a role that names
            another connection&apos;s ID refuses this one, and its test fails with STS&apos;s
            reason. Give the role only what the connection carries: <code>s3:ListBucket</code> on
            the bucket (the test lists the prefix), <code>s3:GetObject</code> under the prefix to
            read deliveries, and <code>s3:GetObject</code>, <code>s3:PutObject</code> and{" "}
            <code>s3:DeleteObject</code> under it to receive results, which are staged and then
            copied into place. A 503 from the principal route means the deployment is not set up to
            assume a role in your account.
          </p>
          <p>
            Webhook registration and delivery operations appear in the reference. Confirm configured
            signing, event selection, and delivery behavior before relying on notifications.
            Reconciliation inside DupeZero does not by itself imply a successful write to an
            external system; track the destination operation independently.
          </p>
        </section>
        <section id="errors">
          <h2>Errors, retries, and compatibility</h2>
          <p>
            Control-plane handler errors generally use a JSON <code>detail</code> field. Request
            extraction and infrastructure failures may differ; always inspect HTTP status and
            content type before decoding a response.
          </p>
          <CodeExample label="Authorization error">{`HTTP/1.1 403 Forbidden
Content-Type: application/json

{"detail":"requires admin role"}`}</CodeExample>
          <table>
            <thead>
              <tr>
                <th>Status</th>
                <th>Client action</th>
              </tr>
            </thead>
            <tbody>
              {[
                ["401", "Check the credential; do not retry the same invalid key."],
                ["403", "Use the required role for this operation."],
                [
                  "404",
                  "Check scope and identifiers; a cross-org request is deliberately indistinguishable from absence.",
                ],
                [
                  "409",
                  "Inspect current resource state before resubmitting; on a delivery, a key reused for different bytes.",
                ],
                [
                  "402",
                  "The delivery would take the organization past its record allowance; send fewer records, or deliveries resume once it is raised.",
                ],
                ["413", "Reduce the delivery size to the configured cap."],
                ["422", "Correct the request, configuration, or cursor."],
                [
                  "501 / 503",
                  "Check deployment capabilities and service readiness; distinguish missing setup from transient unavailability.",
                ],
                [
                  "5xx / network error",
                  "For safe reads, use bounded backoff. For writes, verify the outcome before retrying.",
                ],
              ].map(([status, action]) => (
                <tr key={status}>
                  <td>{status}</td>
                  <td>{action}</td>
                </tr>
              ))}
            </tbody>
          </table>
          <p>
            Deliveries accept an <code>Idempotency-Key</code> (see{" "}
            <a href="#ingestion">Submit a source delivery</a>), so a timed-out upload or push can be
            resent unchanged. Other writes have no key: repeating a job submission can create
            another job, so persist returned identifiers and inspect the outcome before issuing a
            replacement.
          </p>
          <p>
            The OpenAPI document declares every public operation and its error statuses, and a
            release that would break the deployed contract is refused. Even so, pin your client to
            the deployed version and test the complete workflow against that environment. No
            live-request console runs from this public page.
          </p>
        </section>
        <section id="usage">
          <h2>Usage and pricing</h2>
          <p>
            The Home slider represents records in an example run. It is not a rate card, throughput
            promise, or invoice calculator. Adding sources redistributes that total; it does not
            imply a per-source charge.
          </p>
          <p>
            Pricing is based only on the total records you connect, added together across every
            system, in tiers set out on the pricing page. It does not depend on the number of
            systems, connectors, orgs or users, or on how many runs you do. Every dataset in an
            organization counts, test data included.
          </p>
          <h3>How usage is measured</h3>
          <p>
            The unit is <strong>connected records</strong>: the standardized source records your
            datasets hold, summed across every dataset at each one’s latest snapshot. A record
            delivered twice, retried with the same <code>Idempotency-Key</code>, or re-delivered
            with changes is still one record. A failed or canceled run lands nothing and adds
            nothing; a run that succeeds counts what it landed. Read it at{" "}
            <code>GET /v1/orgs/{"{org}"}/usage</code> (any role), which reports the total, each
            dataset’s share, the allowance and what remains.
          </p>
          <p>
            Each organization has a record allowance from its plan and, outside the free plan, a
            soft buffer of 10% above it. Past the allowance, deliveries are still accepted and the
            usage read reports <code>over_allowance</code> and the <code>limit</code> where refusals
            start. A delivery that would take the total past that limit is refused whole, and
            nothing is queued: a JSON push, a file import or a completed upload with{" "}
            <strong>402</strong> and a <code>detail</code> naming the total, what the delivery would
            add and the limit; an S3 object stays in its bucket until there is room; a Salesforce
            extract fails with the same reason. A delivery is judged by the records it would add,
            counting those in deliveries accepted but not yet run: a record the dataset already
            holds, or one already on its way, counts once however often it is re-delivered. Nothing
            else stops: reads, reviews, corrections and exports continue, and data already accepted
            keeps resolving. Raising the allowance restores deliveries at once.
          </p>
          <p>
            The free plan has no buffer. A workspace on it holds {FREE_PLAN_RECORDS} records, its{" "}
            <code>limit</code> is its allowance, and a delivery that would take it past{" "}
            {FREE_PLAN_RECORDS} — its first included — is refused with a <strong>402</strong> that
            names the plan and how to upgrade.
          </p>
          <p>
            The web application’s usage panel meters AI calls and token units; those counts are not
            a billing ledger. Bring-your-own model keys can also incur provider charges outside
            DupeZero. Runtime depends on comparisons, candidate generation and configuration, not on
            record volume alone, but it does not change the price.
          </p>
        </section>
        <DeveloperReference />
      </article>
    </div>
  );
}
