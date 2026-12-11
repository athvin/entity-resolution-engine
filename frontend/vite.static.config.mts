import { readdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { brotliCompressSync, constants, gzipSync } from "node:zlib";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

const here = (relative: string) => fileURLToPath(new URL(relative, import.meta.url));

export default defineConfig({
  root: here("./workspace"),
  base: "/app-assets/",
  publicDir: false,
  plugins: [
    react(),
    {
      name: "precompress-workspace-assets",
      async closeBundle() {
        // Vite rewrites preload references and CSS URLs as it writes output.
        // Compress the final files so every encoding serves the same bytes.
        const dir = here("./out/workspace/assets");
        for (const name of await readdir(dir)) {
          if (!/\.(css|js)$/.test(name)) continue;
          const file = join(dir, name);
          const content = await readFile(file);
          await Promise.all([
            writeFile(file + ".gz", gzipSync(content)),
            writeFile(
              file + ".br",
              brotliCompressSync(content, {
                params: { [constants.BROTLI_PARAM_QUALITY]: 8 },
              }),
            ),
          ]);
        }
      },
    },
  ],
  resolve: {
    alias: {
      "@/lib/tour/sample-paths": here("./workspace/sample-paths.ts"),
      "@/lib/api/workspace-prefix": here("./workspace/workspace-prefix.ts"),
      "@": here("./src"),
      "next/link": here("./workspace/link.tsx"),
      "next/navigation": here("./workspace/navigation.ts"),
      "next/image": here("./workspace/image.tsx"),
    },
  },
  build: {
    outDir: here("./out/workspace"),
    emptyOutDir: true,
    rolldownOptions: {
      input: [
        here("./workspace/index.html"),
        here("./workspace/login.html"),
        here("./workspace/reset.html"),
        here("./workspace/invite.html"),
        here("./workspace/join.html"),
        here("./workspace/welcome.html"),
      ],
    },
  },
});
