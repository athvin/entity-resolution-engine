# frontend — the standalone cloud UI

The web application over the erserver control plane, implementing
[.claude/skills/frontend-design-system/references/frontend-design.md](../.claude/skills/frontend-design-system/references/frontend-design.md). A **standalone pnpm
project**, mirroring how `server/` is a standalone uv project: own lockfile,
own CI job, nothing at the repo root references this directory at runtime.

Next.js (App Router) serves both the UI and the **BFF** — the only network
boundary the browser ever sees. The BFF holds sessions, org API keys, the
operator token, and the Anthropic key server-side; there are deliberately no
`NEXT_PUBLIC_*` variables in this project. Erserver types are generated from
the server's OpenAPI schema and committed (`pnpm gen:api` regenerates;
CI fails on drift).

## Layout

| Path       | Role                                                                                                                                                                                  |
| ---------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `src/app/` | Routes: `(auth)` login, `(tenant)/[org]/…` the nine tenant screens, `(admin)` super-admin console, `api/` the BFF route handlers                                                      |
| `src/lib/` | `api/` typed erserver client + committed schema, `db/` Drizzle schema for the BFF-owned `erweb` tables + credential vault, `bff/` proxy/error envelope, `env.ts` validated server env |
| `drizzle/` | Committed SQL migrations for the `erweb` schema (control-plane Postgres)                                                                                                              |
| `dev/`     | The dev/e2e substrate: compose file, boot script, tenant seed                                                                                                                         |
| `tests/`   | `unit`/`component` (Vitest), `functional` (Playwright vs mock erserver), `e2e` (full stack), `mock-erserver/`                                                                         |

## Development

```sh
make frontend-dev    # the control-plane Postgres + erweb migrations + er-server and er-dispatcher on the host
cd frontend && corepack pnpm dev   # Next.js on :3000
```

The host stack runs **no job** (#645: jobs run only as Kubernetes Jobs), so it
serves the API but cannot provision, resolve or seed — `make frontend-seed`
stops within two minutes and says so. Anything that needs a job running is the
full-stack tier's, on kind (below).

`dev/compose.yaml` replaces the three ad-hoc `docker run` containers
`server/README.md` documents (same ports 5433/5434/9000, same credentials) —
the two setups are mutually exclusive on one machine. `make frontend-dev-reset`
tears everything down, volumes included. Dev-only keys land in
`dev/.state/keys.json`; nothing under `dev/.state/` is ever committed.

Seeded logins (dev stack and the mock tier alike; password `password-123!`):
`root@er.dev` (super admin, no memberships — views tenants via the operator
token), `admin@acme.dev`, `steward@acme.dev`, `viewer@acme.dev`. The dev stack
also seeds a basic convenience login for manual poking — `admin@dupezone.com` /
`asdfasdf` (org admin on the seeded tenant); the E2E specs still use the personas.

## Tests

Which tier a change belongs in, and what each gate is for, is
[.claude/skills/frontend-testing/references/frontend-testing.md](../.claude/skills/frontend-testing/references/frontend-testing.md).

```sh
# bare (seconds, no services): lib logic, components, BFF handlers.
# The coverage FLOOR is enforced here — `pnpm check` runs --coverage.
corepack pnpm test

# + mock erserver (~minutes, no Docker): the bulk of coverage — every screen and
# flow, error/empty states, visual baselines, all three device projects
# (desktop Chromium 1440x900, iPhone 15 WebKit, Pixel 7)
corepack pnpm build && corepack pnpm test:e2e

# + a real PostgreSQL: the postgres.js driver contract, and nothing else.
# Outside vitest.config.ts's include, so `pnpm check` never runs it.
ERWEB_DATABASE_URL=postgresql://… corepack pnpm test:driver

# the supply chain (needs network): HIGH/CRITICAL advisories + the licence
# allowlist — the frontend's cargo-deny equivalent
make frontend-audit
```

**The full-stack tier (`tests/e2e/`) is a release gate, not a PR gate.** It is
one command, `make frontend-e2e`: the er-platform chart in a local kind cluster
(so jobs really run), the seeded tenant, the app built, then the specs from the
host. It needs Docker, kind, kubectl and helm; `make frontend-e2e-down` deletes
what it made. See
[.claude/skills/frontend-testing/references/frontend-testing.md](../.claude/skills/frontend-testing/references/frontend-testing.md#the-full-stack-tier).

The gate runs on every PR and **blocks the merge**: `lint + types + unit`,
`playwright functional tier`, `pnpm audit + licenses` and
`postgres.js driver contract` are required status checks. `make frontend` covers
the first two locally; it does **not** run the driver tier, so a green
`make frontend` cannot speak for that last context.

The mock tier exists because BFF→erserver calls happen server-side, where
browser-level route interception can't reach: `tests/mock-erserver/server.mjs`
serves deterministic fixtures and the BFF points at it via `ERSERVER_BASE_URL`.

**Visual baselines are Linux-only.** They are generated in CI's Ubuntu runner or
via `make frontend-baselines` (which runs `--update-snapshots` inside the pinned
`mcr.microsoft.com/playwright` image); on macOS the comparison is skipped
(`ignoreSnapshots`), so local runs never fight font rendering. The full-stack
tier never pixel-compares — each journey step saves a full-page screenshot
(`tests/e2e/helpers.ts` `snap()`) as the visual record instead.

## Environment

See `.env.example`. `ERWEB_*` is the BFF's own surface (database URL for the
`erweb` schema, session secret, AES-256-GCM credential-vault key);
`ERSERVER_BASE_URL`/`ERSERVER_OPERATOR_TOKEN` point at the control plane;
`ANTHROPIC_API_KEY` powers the assistant. Env is zod-validated at first use
(`src/lib/env.ts`) — missing settings fail loudly, in the erserver style.
