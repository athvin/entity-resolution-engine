import { createHash } from "node:crypto";
import { cp, mkdir, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { gzipSync } from "node:zlib";

import { JSDOM } from "jsdom";

async function packageAssetTree(source, target) {
  await mkdir(target, { recursive: true });
  for (const entry of await readdir(source, { withFileTypes: true })) {
    const from = join(source, entry.name);
    const to = join(target, entry.name);
    if (entry.isDirectory()) {
      await packageAssetTree(from, to);
    } else if (entry.isFile()) {
      const bytes = await readFile(from);
      await writeFile(to, bytes);
      if (/\.(css|js)$/.test(entry.name)) await writeFile(to + ".gz", gzipSync(bytes));
    } else {
      throw new Error(`Unexpected marketing asset ${from}`);
    }
  }
}

export async function packageMarketing(frontend, exported, release) {
  const workspace = join(frontend, "out/workspace");
  const marketing = join(workspace, "marketing");
  const direct = JSON.parse(
    await readFile(join(frontend, "src/lib/site/static-documents.json"), "utf8"),
  );
  const indexed = JSON.parse(await readFile(join(workspace, "marketing-paths.json"), "utf8"));
  const origin = (await readFile(join(workspace, "crawl/origin.txt"), "utf8")).trim();
  const paths = indexed.filter((path) => !Object.hasOwn(direct, path)).sort();
  if (!paths.includes("/") || new Set(paths).size !== paths.length) {
    throw new Error("The marketing sitemap must contain the home page and each page once");
  }
  await rm(marketing, { recursive: true, force: true });
  const pages = [];
  const prefix = `/app-assets/marketing/${release}/_next/static/`;
  for (const path of paths) {
    if (!/^\/(?:[a-z0-9-]+(?:\/[a-z0-9-]+)*)?$/.test(path)) {
      throw new Error(`Unexpected marketing path ${path}`);
    }
    const file = path === "/" ? "index.html" : path.slice(1) + ".html";
    const bytes = await readFile(join(exported, file));
    const { window } = new JSDOM(bytes.toString("utf8"));
    const { document } = window;
    const canonical = document.querySelector('link[rel="canonical"]')?.getAttribute("href");
    if (!canonical || new URL(canonical).href !== new URL(path, origin).href) {
      throw new Error(`The exported canonical URL differs from the sitemap for ${path}`);
    }
    const scripts = [...document.scripts];
    const external = scripts.filter((script) => script.hasAttribute("src"));
    if (
      external.length === 0 ||
      external.some((script) => !script.getAttribute("src").startsWith(prefix))
    ) {
      throw new Error(`Unexpected script URL in the exported page ${path}`);
    }
    const scriptHashes = [
      ...new Set(
        scripts
          .filter((script) => !script.hasAttribute("src") && script.type !== "application/ld+json")
          .map((script) => createHash("sha256").update(script.textContent).digest("base64")),
      ),
    ];
    window.close();

    const destination = join(marketing, "pages", file);
    await mkdir(dirname(destination), { recursive: true });
    await writeFile(destination, bytes);
    await writeFile(destination + ".gz", gzipSync(bytes));
    pages.push({ path, scriptHashes });
  }

  await packageAssetTree(
    join(exported, "_next/static"),
    join(marketing, "assets", release, "_next/static"),
  );
  const publicFiles = join(marketing, "public");
  await mkdir(publicFiles);
  for (const name of [
    "brand",
    "favicon.ico",
    "icon.svg",
    "opengraph-image.png",
    "samples",
    "screenshots",
  ]) {
    await cp(join(exported, name), join(publicFiles, name), { recursive: true });
  }

  await writeFile(join(marketing, "manifest.json"), JSON.stringify({ release, pages }));
  console.log(`Packaged marketing release ${release} with ${pages.length} public pages`);
}
