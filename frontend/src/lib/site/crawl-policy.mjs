/**
 * AI TRAINING CRAWLERS: the one setting. `true` lets model-training crawlers
 * read the public marketing pages; `false` disallows the whole site to them.
 * Search engines and answer-retrieval bots (which fetch a page to cite it in an
 * answer) are unaffected either way. A business decision, not a technical
 * one: owner chose to allow, 2026-11-20.
 */
const ALLOW_AI_TRAINING = true;

/** Behind the session, or there only to bounce someone into it. Never indexed. */
const PRIVATE = [
  "/api/",
  "/admin",
  "/app",
  "/login",
  "/reset",
  "/invite",
  "/join",
  "/welcome",
  "/widget/",
  "/v1/",
];

/** Search engines and answer-retrieval bots: always allowed the public site. */
const SEARCH_AND_RETRIEVAL = [
  "Googlebot",
  "Bingbot",
  "DuckDuckBot",
  "Applebot",
  "OAI-SearchBot",
  "ChatGPT-User",
  "PerplexityBot",
  "Perplexity-User",
  "Claude-SearchBot",
  "Claude-User",
];

/** Crawlers that collect content to train models. */
const AI_TRAINING = [
  "GPTBot",
  "ClaudeBot",
  "Google-Extended",
  "CCBot",
  "Applebot-Extended",
  "Meta-ExternalAgent",
  "Bytespider",
];

/** @param {string} sitemap */
export function canonicalRobots(sitemap) {
  // Specific crawler groups repeat the private paths on purpose.
  return {
    rules: [
      { userAgent: "*", allow: "/", disallow: PRIVATE },
      { userAgent: SEARCH_AND_RETRIEVAL, allow: "/", disallow: PRIVATE },
      ALLOW_AI_TRAINING
        ? { userAgent: AI_TRAINING, allow: "/", disallow: PRIVATE }
        : { userAgent: AI_TRAINING, disallow: "/" },
    ],
    sitemap,
  };
}

export function previewRobots() {
  return { rules: [{ userAgent: "*", disallow: "/" }] };
}

/** @param {ReturnType<typeof canonicalRobots> | ReturnType<typeof previewRobots>} policy */
export function serializeRobots(policy) {
  const groups = policy.rules.map((group) => {
    const agents = [group.userAgent].flat().map((agent) => `User-Agent: ${agent}`);
    const allows = "allow" in group && group.allow ? [`Allow: ${group.allow}`] : [];
    const disallows = [group.disallow].flat().map((path) => `Disallow: ${path}`);
    return [...agents, ...allows, ...disallows].join("\n");
  });
  if ("sitemap" in policy) groups.push(`Sitemap: ${policy.sitemap}`);
  return groups.join("\n\n") + "\n";
}
