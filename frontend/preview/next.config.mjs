import { fileURLToPath } from "node:url";

const release = process.env.ERWEB_MARKETING_RELEASE;

/** @type {import('next').NextConfig} */
export default {
  output: "export",
  reactStrictMode: true,
  poweredByHeader: false,
  images: { unoptimized: true },
  ...(release && {
    assetPrefix: `/app-assets/marketing/${release}`,
    generateBuildId: () => release,
    env: { ERWEB_MARKETING_DOCUMENT_LINKS: "1" },
    webpack(config) {
      config.resolve.alias["next/link$"] = fileURLToPath(
        new URL("./src/native-link.tsx", import.meta.url),
      );
      return config;
    },
  }),
};
