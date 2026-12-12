# The er-web image (infrastructure.md S11): the Next.js BFF as standalone output
# on Node 22. The build context is this directory (`docker build frontend/` --
# in CI, `context: frontend`), so every COPY path below is frontend-relative.
#
# Node is pinned by digest like docker/Dockerfile's Go build image; the digest is
# an index digest so it resolves on both amd64 CI and arm64 developer machines.
# pnpm comes from corepack reading `packageManager` in package.json -- one pin,
# the same one the CI frontend job uses.

# ---- builder ----
FROM node:22-bookworm-slim@sha256:c3de60bf2f9dd0ac6370e6117950ff62d6e339527e7472301c9c78a017978392 AS builder
ARG GIT_SHA=development
WORKDIR /app
RUN corepack enable

# Dependencies only -- the expensive layer Docker caches across source edits.
# Dev dependencies are needed here: `next build` runs TypeScript and Tailwind.
COPY package.json pnpm-lock.yaml ./
RUN pnpm install --frozen-lockfile

COPY . .
# ER_WEB_STANDALONE flips `output: "standalone"` on in next.config.ts for this
# build only; the dev stack never sets it.
ENV ER_WEB_STANDALONE=1 \
    NEXT_TELEMETRY_DISABLED=1 \
    GIT_SHA=$GIT_SHA
RUN pnpm build
# Compile the public pages into the same artifact staged by the browser listener.
RUN node scripts/build-marketing-preview.mjs --production

# The browser listener's init container needs the compiled files and cp.
FROM debian:bookworm-slim@sha256:734a72b3d6142a71993b4bc580ca01d8ca687f77a2c422d96a961d3376b179bc AS workspace-assets
COPY --from=builder --chown=1000:1000 /app/out/workspace/ /app/workspace/
USER 1000:1000
CMD ["/bin/cp", "-R", "/app/workspace/.", "/workspace"]

# ---- runtime ----
FROM node:22-bookworm-slim@sha256:c3de60bf2f9dd0ac6370e6117950ff62d6e339527e7472301c9c78a017978392 AS runtime
ADD --checksum=sha256:90a6f1a7978a1b1b096dca6c57511ca48d3b8cf052f8e704baf358f34ea2f21b https://truststore.pki.rds.amazonaws.com/global/global-bundle.pem /etc/ssl/rds/global-bundle.pem
# Set the file mode separately: ADD --chmod also changes created parent directories.
RUN chmod 644 /etc/ssl/rds/global-bundle.pem
ENV NODE_ENV=production \
    PORT=3000 \
    HOSTNAME=0.0.0.0 \
    KEEP_ALIVE_TIMEOUT=65000
WORKDIR /app
# Standalone output carries server.js plus the traced subset of node_modules;
# static assets are copied in beside it, where server.js serves them itself.
# Owned by the non-root `node` user (uid 1000, shipped with the base image):
# the server writes its runtime cache under .next/ (infrastructure.md S5.6).
COPY --from=builder --chown=node:node /app/.next/standalone ./
COPY --from=builder --chown=node:node /app/.next/static ./.next/static
# `public/` (the brand logos, product screenshots) is NOT part of standalone
# output either; without this line every /brand/* and /screenshots/* request is
# a 404 in production while working in `next dev`. Next's standalone guide
# copies both directories for this reason.
COPY --from=builder --chown=node:node /app/public ./public
# The workspace bundle is copied into the browser listener's read-only asset mount.
COPY --from=builder --chown=node:node /app/out/workspace ./workspace
COPY --chown=node:node previous-static /previous-static
RUN cp -R /previous-static/. /app/.next/static/ && rm -rf /previous-static
USER node
# Exercise OpenSSL startup and bundle traversal as the deployed non-root user.
RUN node -e "require('node:fs').readFileSync('/etc/ssl/rds/global-bundle.pem')"
EXPOSE 3000
CMD ["node", "server.js"]
