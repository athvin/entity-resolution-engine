import { createHash } from "node:crypto";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { extname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";

import { build as bundle } from "esbuild";
import { JSDOM } from "jsdom";

import { canonicalRobots, previewRobots, serializeRobots } from "../src/lib/site/crawl-policy.mjs";

const frontend = fileURLToPath(new URL("../", import.meta.url));
const build = join(frontend, ".next");
const workspace = join(frontend, "out/workspace");
const assets = join(workspace, "assets");
const reference = join(workspace, "reference");
const crawl = join(workspace, "crawl");
const origin = "https://reference.invalid";
const assetPrefix = "/app-assets/assets/";
const staticDocuments = JSON.parse(
  await readFile(join(frontend, "src/lib/site/static-documents.json"), "utf8"),
);

const original = await readFile(join(build, "server/app/docs/api.html"), "utf8");
const spec = await readFile(join(frontend, "src/lib/api/openapi.public.json"));
const document = new JSDOM(original).window.document;
const contract = JSON.parse(spec.toString("utf8"));
const operations = Object.values(contract.paths)
  .flatMap((path) => Object.values(path))
  .filter((operation) => operation.operationId);
const operationCount = document.querySelectorAll("[data-testid=api-operation]").length;
const schemaCount = document.querySelectorAll("#api-schemas details.docs-schema").length;
if (
  !operations.length ||
  operationCount !== operations.length ||
  schemaCount !== Object.keys(contract.components.schemas).length
) {
  throw new Error("The prerendered API reference differs from the public OpenAPI document");
}

await mkdir(assets, { recursive: true });
await mkdir(reference, { recursive: true });

async function publish(content, extension) {
  const hash = createHash("sha256").update(content).digest("hex").slice(0, 24);
  const name = `reference-${hash}${extension}`;
  await writeFile(join(assets, name), content);
  return assetPrefix + name;
}

function sourceFile(url) {
  const parsed = new URL(url, origin);
  if (parsed.origin !== origin) throw new Error(`Unexpected reference asset origin: ${url}`);
  const path = decodeURIComponent(parsed.pathname);
  if (path === "/favicon.ico" || path === "/icon.svg") {
    return join(frontend, "src/app", path.slice(1));
  }
  const staticAsset = path.startsWith("/_next/static/");
  const directory = staticAsset ? build : join(frontend, "public");
  const file = resolve(directory, staticAsset ? path.slice(7) : `.${path}`);
  if (relative(directory, file).startsWith("..")) {
    throw new Error(`Invalid reference asset: ${url}`);
  }
  return file;
}

async function packageAsset(url) {
  const file = sourceFile(url);
  const extension = extname(file);
  if (extension !== ".css") return publish(await readFile(file), extension);
  const stylesheet = await readFile(file, "utf8");
  const cssUrls = [...stylesheet.matchAll(/url\(\s*(?:(['"])(.*?)\1|([^\s)]+))\s*\)/g)];
  let css = stylesheet;
  for (const match of cssUrls) {
    const value = match[2] ?? match[3];
    if (value.startsWith("data:") || value.startsWith("#")) continue;
    const resource = new URL(value, new URL(url, origin)).pathname;
    const dependency = sourceFile(resource);
    css = css.replace(
      match[0],
      `url("${await publish(await readFile(dependency), extname(dependency))}")`,
    );
  }
  return publish(css, ".css");
}

async function packageDocument(document, name, countable, scriptSrc) {
  // Keep the markup and styles from the same page the website serves.
  for (const script of document.querySelectorAll("script:not([type='application/ld+json'])")) {
    script.remove();
  }
  for (const link of document.querySelectorAll(
    'link[rel="preload"][as="script"], link[rel="modulepreload"]',
  )) {
    link.remove();
  }
  for (const link of document.querySelectorAll(
    'link[rel~="stylesheet"], link[rel~="icon"], link[rel="preload"][as="style"], link[rel="preload"][as="image"]',
  )) {
    const href = link.getAttribute("href");
    if (href) link.setAttribute("href", await packageAsset(href));
  }
  for (const image of document.querySelectorAll("img")) {
    const src = image.getAttribute("src");
    if (src) image.setAttribute("src", await packageAsset(src));
    const srcset = image.getAttribute("srcset");
    if (srcset) {
      const choices = await Promise.all(
        srcset.split(",").map(async (choice) => {
          const [url, descriptor] = choice.trim().split(/\s+/, 2);
          return [await packageAsset(url), descriptor].filter(Boolean).join(" ");
        }),
      );
      image.setAttribute("srcset", choices.join(", "));
    }
  }

  const consent = document.querySelector("[aria-label='Website analytics preferences']");
  if (consent) {
    consent.hidden = true;
    const status = document.createElement("p");
    status.dataset.pageCountStatus = "";
    status.setAttribute("role", "status");
    status.textContent = "Your browser could not save this choice.";
    status.hidden = true;
    consent.firstElementChild?.append(status);
  }

  document.documentElement.toggleAttribute("data-page-countable", countable);
  const script = document.createElement("script");
  script.defer = true;
  script.src = scriptSrc;
  document.head.append(script);

  const html = "<!doctype html>\n" + document.documentElement.outerHTML;
  const compressed = gzipSync(html);
  await Promise.all([
    writeFile(join(reference, name + ".html"), html),
    writeFile(join(reference, name + ".html.gz"), compressed),
  ]);
  return compressed.length;
}

const client = await bundle({
  absWorkingDir: frontend,
  entryPoints: ["src/static/reference-client.ts"],
  bundle: true,
  write: false,
  minify: true,
  format: "iife",
  target: "es2022",
});
const scriptSrc = await publish(client.outputFiles[0].contents, ".js");

// The deployed sitemap and page-count allowlist come from the same XML.
const sitemapBytes = await readFile(join(build, "server/app/sitemap.xml.body"));
const sitemap = new JSDOM(sitemapBytes.toString("utf8"), {
  contentType: "text/xml",
}).window.document;
const sitemapUrls = [...sitemap.querySelectorAll("url > loc")].map(
  (location) => new URL(location.textContent),
);
const canonicalOrigin = sitemapUrls[0]?.origin;
if (!canonicalOrigin || sitemapUrls.some((url) => url.origin !== canonicalOrigin)) {
  throw new Error("The public sitemap must use one canonical origin");
}
const marketingPaths = sitemapUrls.map((url) => url.pathname);
if (!marketingPaths.includes("/docs/api")) {
  throw new Error("The public sitemap is missing the API reference");
}

for (const [path, name] of Object.entries(staticDocuments)) {
  const page =
    path === "/docs/api"
      ? document
      : new JSDOM(await readFile(join(build, "server/app", path.slice(1) + ".html"), "utf8")).window
          .document;
  const compressed = await packageDocument(page, name, marketingPaths.includes(path), scriptSrc);
  console.log(`Static document ${path}: ${String(compressed)} gzipped HTML bytes`);
}
await mkdir(crawl, { recursive: true });
await Promise.all([
  writeFile(join(reference, "openapi.json"), spec),
  writeFile(join(workspace, "marketing-paths.json"), JSON.stringify(marketingPaths)),
  writeFile(join(crawl, "origin.txt"), canonicalOrigin + "\n"),
  writeFile(join(crawl, "sitemap.xml"), sitemapBytes),
  writeFile(
    join(crawl, "robots.txt"),
    serializeRobots(canonicalRobots(new URL("/sitemap.xml", canonicalOrigin).href)),
  ),
  writeFile(join(crawl, "robots-preview.txt"), serializeRobots(previewRobots())),
]);
console.log(
  `Public API reference: ${String(operationCount)} operations, ${String(schemaCount)} schemas`,
);
