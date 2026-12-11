// Build an isolated app from the real marketing source; never mutate src/app.
import { randomBytes } from "node:crypto";
import { cp, mkdir, mkdtemp, readFile, rm, symlink, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { spawnSync } from "node:child_process";

import { packageMarketing } from "./package-marketing.mjs";

const frontend = fileURLToPath(new URL("../", import.meta.url));
const production = process.argv[2] === "--production";
const release = production ? randomBytes(16).toString("hex") : "";
const stage = production
  ? await mkdtemp(join(tmpdir(), "er-marketing-"))
  : resolve(frontend, "../.marketing-preview");
if (!production) await rm(stage, { recursive: true, force: true });
try {
  await exportMarketing();
} finally {
  if (production) await rm(stage, { recursive: true, force: true });
}

async function exportMarketing() {
  await mkdir(resolve(stage, "src/app"), { recursive: true });
  for (const name of ["components", "lib"]) {
    await cp(resolve(frontend, "src", name), resolve(stage, "src", name), { recursive: true });
  }
  for (const name of [
    "(marketing)",
    "layout.tsx",
    "providers.tsx",
    "globals.css",
    "icon.svg",
    "favicon.ico",
    "not-found.tsx",
    "opengraph-image.png",
    "opengraph-image.alt.txt",
  ]) {
    await cp(resolve(frontend, "src/app", name), resolve(stage, "src/app", name), {
      recursive: true,
    });
  }
  for (const name of ["public", "package.json", "postcss.config.mjs"]) {
    await cp(resolve(frontend, name), resolve(stage, name), { recursive: true });
  }
  await cp(resolve(frontend, "preview/next.config.mjs"), resolve(stage, "next.config.mjs"));
  await symlink(resolve(frontend, "node_modules"), resolve(stage, "node_modules"), "dir");
  if (production) {
    await cp(resolve(frontend, "workspace/link.tsx"), resolve(stage, "src/native-link.tsx"));
  }
  const tsconfig = JSON.parse(await readFile(resolve(frontend, "tsconfig.json"), "utf8"));
  tsconfig.include = [
    "next-env.d.ts",
    "src/app/**/*.ts",
    "src/app/**/*.tsx",
    ".next/types/**/*.ts",
  ];
  await writeFile(resolve(stage, "tsconfig.json"), JSON.stringify(tsconfig, null, 2));
  if (!production) await configurePreview();
  const build = spawnSync(
    process.execPath,
    [resolve(frontend, "node_modules/next/dist/bin/next"), "build", "--webpack"],
    {
      cwd: stage,
      stdio: "inherit",
      env: {
        ...process.env,
        NEXT_TELEMETRY_DISABLED: "1",
        ERWEB_STATIC_PREVIEW: production ? "0" : "1",
        ERWEB_MARKETING_RELEASE: release,
      },
    },
  );
  if (build.error) throw build.error;
  if (build.status !== 0)
    throw new Error(`Marketing export failed (${build.status ?? build.signal})`);
  if (production) {
    await packageMarketing(frontend, resolve(stage, "out"), release);
  } else {
    console.log(`Marketing preview exported to ${stage}/out`);
  }
}

async function configurePreview() {
  // App CTAs are external in a static preview, preventing Next from prefetching
  // a session route that deliberately is not part of this export.
  const routesFile = resolve(stage, "src/lib/site/routes.ts");
  const routesSource = await readFile(routesFile, "utf8");
  const portalDeclaration = 'export const PORTAL_ENTRY_PATH = "/app";';
  if (!routesSource.includes(portalDeclaration)) {
    throw new Error("PORTAL_ENTRY_PATH changed; update the preview's external app link.");
  }
  const signupDeclaration = 'export const SIGNUP_ENTRY_PATH = "/login?intent=signup";';
  if (!routesSource.includes(signupDeclaration)) {
    throw new Error("SIGNUP_ENTRY_PATH changed; update the preview's external signup link.");
  }
  await writeFile(
    routesFile,
    routesSource
      .replace(
        portalDeclaration,
        'export const PORTAL_ENTRY_PATH = new URL("/app", CANONICAL_ORIGIN).toString();',
      )
      .replace(
        signupDeclaration,
        'export const SIGNUP_ENTRY_PATH = new URL("/login?intent=signup", CANONICAL_ORIGIN).toString();',
      ),
  );
  // The static preview has direct email links and no contact service.
  const contactsFile = resolve(stage, "src/lib/site/contacts.ts");
  const contactsSource = await readFile(contactsFile, "utf8");
  const contactIntakeDeclaration =
    'export const CONTACT_INTAKE_PATH: string | null = "/api/contact";';
  if (!contactsSource.includes(contactIntakeDeclaration)) {
    throw new Error("CONTACT_INTAKE_PATH changed; update static preview contact handling.");
  }
  await writeFile(
    contactsFile,
    contactsSource.replace(
      contactIntakeDeclaration,
      "export const CONTACT_INTAKE_PATH: string | null = null;",
    ),
  );
  const estimateFile = resolve(stage, "src/lib/pricing/estimate.ts");
  const estimateSource = await readFile(estimateFile, "utf8");
  const estimatePath = 'const path: string | null = "/api/pricing/estimate";';
  if (!estimateSource.includes(estimatePath)) {
    throw new Error(
      "The estimate path changed. Update the static preview's pricing configuration.",
    );
  }
  await writeFile(
    estimateFile,
    estimateSource.replace(estimatePath, "const path: string | null = null;"),
  );
  // Cloudflare headers apply even when crawlers ignore robots.txt.
  await writeFile(resolve(stage, "public/robots.txt"), "User-agent: *\nDisallow: /\n");
  await writeFile(
    resolve(stage, "public/_headers"),
    "/*\n  X-Robots-Tag: noindex, nofollow\n  X-Content-Type-Options: nosniff\n  Referrer-Policy: strict-origin-when-cross-origin\n  Content-Security-Policy: frame-src 'none'; object-src 'none'\n",
  );
  await writeFile(
    resolve(stage, "public/_redirects"),
    "/how-it-works /product#how-it-works 301\n/app https://dupezero.com/app 302\n/login https://dupezero.com/login 302\n/api/openapi https://dupezero.com/api/openapi 302\n",
  );
}
