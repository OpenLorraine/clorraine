import { readFileSync } from "node:fs";

import { defineConfig, type HeadConfig } from "vitepress";

import { isoPostDate } from "./theme/blog-date";

/**
 * The canonical editor grammar is the single source for Clorraine syntax
 * highlighting. Reading it here keeps the site and the VS Code extension in
 * step instead of maintaining a second grammar.
 */
const clorraineGrammar = JSON.parse(
  readFileSync(
    new URL("../../editors/clorraine.tmLanguage.json", import.meta.url),
    "utf8",
  ),
) as Record<string, unknown>;

// Shiki derives the primary language id from the grammar name (`Clorraine`).
// The lowercase aliases are what fenced code blocks and editors use.
clorraineGrammar.aliases = ["clorraine", "clo"];

/** The link-preview text every page uses, except blog posts. */
const SITE_SOCIAL = {
  title: "Clorraine — a safe systems language for the Amiga",
  ogDescription:
    "Rust-style ownership and modern tooling for 68K Amiga programming, with plain C99 output for the toolchains and emulators you already use.",
  twitterDescription:
    "Rust-style ownership, plain C99 output, native 68K. Developer preview.",
};

/**
 * Builds the Open Graph and Twitter tags that differ per page. A blog post
 * previews as an article with its own title and description, so a shared post
 * link shows the post rather than the site; every other page keeps the site's
 * preview text.
 */
function socialTags(
  relativePath: string,
  frontmatter: Record<string, unknown>,
): HeadConfig[] {
  const isPost =
    relativePath.startsWith("blog/") && relativePath !== "blog/index.md";
  if (!isPost) {
    return [
      ["meta", { property: "og:type", content: "website" }],
      ["meta", { property: "og:title", content: SITE_SOCIAL.title }],
      ["meta", { property: "og:description", content: SITE_SOCIAL.ogDescription }],
      ["meta", { name: "twitter:title", content: SITE_SOCIAL.title }],
      ["meta", { name: "twitter:description", content: SITE_SOCIAL.twitterDescription }],
    ];
  }
  const title = String(frontmatter.title ?? SITE_SOCIAL.title);
  const description = String(frontmatter.description ?? SITE_SOCIAL.ogDescription);
  const tags: HeadConfig[] = [
    ["meta", { property: "og:type", content: "article" }],
    ["meta", { property: "og:title", content: title }],
    ["meta", { property: "og:description", content: description }],
    ["meta", { name: "twitter:title", content: title }],
    ["meta", { name: "twitter:description", content: description }],
  ];
  if (frontmatter.date) {
    tags.push([
      "meta",
      {
        property: "article:published_time",
        content: isoPostDate(frontmatter.date as string | Date),
      },
    ]);
  }
  if (frontmatter.author) {
    tags.push(["meta", { property: "article:author", content: String(frontmatter.author) }]);
  }
  return tags;
}

/**
 * Public documentation site for Clorraine.
 *
 * The site is deployed as a GitHub Pages project site, so every internal link
 * and public asset URL must include the `/clorraine/` base path. Change `base`
 * and the absolute metadata URLs together if a custom domain is adopted.
 */
export default defineConfig({
  title: "Clorraine",
  titleTemplate: ":title · Clorraine",
  description:
    "A safe systems language for the Amiga. Rust-style ownership, plain C99 output, native 68K.",
  lang: "en",
  base: "/clorraine/",
  cleanUrls: true,
  // `README.md` documents the site package and `public/` holds static assets;
  // neither should be rendered as a documentation page.
  srcExclude: ["README.md", "public/**"],
  // Downloadable demo media lives in `public/demos/`; the dead-link checker
  // only understands pages, so exclude those binary assets from it.
  ignoreDeadLinks: [/^\/demos\//],
  lastUpdated: true,
  sitemap: {
    hostname: "https://openlorraine.github.io/clorraine/",
  },
  transformHead({ pageData }) {
    // Clean URLs drop the `.md` suffix and the `index` segment. The canonical
    // and Open Graph URL must match the deployed path, not the source path.
    const relative = pageData.relativePath
      .replace(/(^|\/)index\.md$/, "")
      .replace(/\.md$/, "");
    const pageUrl = `https://openlorraine.github.io/clorraine/${relative}`;
    return [
      ["link", { rel: "canonical", href: pageUrl }],
      ["meta", { property: "og:url", content: pageUrl }],
      ...socialTags(pageData.relativePath, pageData.frontmatter),
    ];
  },
  // The per-page preview tags (type, title, description) come from
  // `socialTags` in `transformHead`; only the shared ones are listed here.
  head: [
    ["link", { rel: "icon", href: "/clorraine/favicon.svg", type: "image/svg+xml" }],
    ["meta", { name: "theme-color", content: "#0b0f14" }],
    ["meta", { name: "author", content: "OpenLorraine" }],
    ["meta", { property: "og:site_name", content: "Clorraine" }],
    [
      "meta",
      {
        property: "og:image",
        content: "https://openlorraine.github.io/clorraine/og.png",
      },
    ],
    ["meta", { property: "og:image:width", content: "1200" }],
    ["meta", { property: "og:image:height", content: "630" }],
    [
      "meta",
      {
        property: "og:image:alt",
        content:
          "Clorraine wordmark on a dark panel with the tagline and a Hello, Amiga code sample.",
      },
    ],
    ["meta", { name: "twitter:card", content: "summary_large_image" }],
    [
      "meta",
      {
        name: "twitter:image",
        content: "https://openlorraine.github.io/clorraine/og.png",
      },
    ],
  ],
  markdown: {
    lineNumbers: false,
    languages: [clorraineGrammar],
    theme: {
      light: "vitesse-light",
      dark: "vitesse-dark",
    },
  },
  themeConfig: {
    logo: "/logo.svg",
    siteTitle: "Clorraine",
    nav: [
      { text: "Guide", link: "/guide/quick-start", activeMatch: "/guide/" },
      { text: "Language", link: "/language/", activeMatch: "/language/" },
      { text: "Amiga", link: "/amiga/", activeMatch: "/amiga/" },
      { text: "Examples", link: "/examples/", activeMatch: "/examples/" },
      { text: "Project", link: "/project/brief", activeMatch: "/project/" },
      { text: "Reference", link: "/reference/cli", activeMatch: "/reference/" },
      { text: "Blog", link: "/blog/", activeMatch: "/blog/" },
      {
        text: "GitHub",
        link: "https://github.com/OpenLorraine/clorraine",
      },
    ],
    sidebar: {
      "/guide/": [
        {
          text: "Start here",
          items: [
            { text: "Quick start", link: "/guide/quick-start" },
            { text: "Install on Linux", link: "/guide/quick-start#install-on-linux" },
            { text: "Install on Windows", link: "/guide/quick-start#install-on-windows" },
            { text: "Status", link: "/status" },
            { text: "Roadmap", link: "/guide/roadmap" },
            { text: "Known limitations", link: "/guide/known-limitations" },
          ],
        },
      ],
      "/language/": [
        {
          text: "Language tour",
          items: [
            { text: "Overview", link: "/language/" },
            { text: "Ownership", link: "/language/ownership" },
            { text: "Types and modules", link: "/language/types" },
            { text: "Generics", link: "/language/generics" },
            { text: "Lambdas and closures", link: "/language/lambdas" },
            { text: "Volatile and MMIO", link: "/language/mmio" },
            { text: "Profiles", link: "/language/profiles" },
            { text: "From C to Clorraine", link: "/language/from-c" },
          ],
        },
      ],
      "/amiga/": [
        {
          text: "Amiga",
          items: [
            { text: "Overview", link: "/amiga/" },
            { text: "Profiles", link: "/amiga/profiles" },
            { text: "SDK coverage", link: "/amiga/sdk-coverage" },
            { text: "Emulator workflow", link: "/amiga/emulator" },
            { text: "Screenshots", link: "/amiga/screenshots" },
          ],
        },
      ],
      "/examples/": [
        {
          text: "Examples",
          items: [
            { text: "First Light (live)", link: "/examples/first-light" },
            { text: "Prism (arcade)", link: "/examples/prism" },
            { text: "Boing (live)", link: "/examples/graphics" },
            { text: "Overview", link: "/examples/" },
            { text: "Hello, Amiga", link: "/examples/hello" },
            { text: "String parser", link: "/examples/string-parser" },
            { text: "Intuition GUI", link: "/examples/gui" },
          ],
        },
      ],
      "/project/": [
        {
          text: "Project",
          items: [
            { text: "Project brief", link: "/project/brief" },
            { text: "Licensing and provenance", link: "/project/licensing" },
            { text: "Credits and thanks", link: "/project/credits" },
            { text: "Verification", link: "/project/verification" },
            { text: "Contributing", link: "/project/contributing" },
            { text: "About", link: "/project/about" },
          ],
        },
      ],
      "/reference/": [
        {
          text: "Reference",
          items: [
            { text: "Command line", link: "/reference/cli" },
            { text: "Diagnostics", link: "/reference/diagnostics" },
            { text: "Standard library", link: "/reference/stdlib" },
          ],
        },
      ],
    },
    search: {
      provider: "local",
    },
    outline: {
      level: [2, 3],
    },
    editLink: {
      pattern: "https://github.com/OpenLorraine/clorraine/edit/main/site/:path",
      text: "Edit this page",
    },
    lastUpdated: {
      text: "Last updated",
      formatOptions: { dateStyle: "medium" },
    },
    docFooter: {
      prev: "Previous",
      next: "Next",
    },
    socialLinks: [
      { icon: "github", link: "https://github.com/OpenLorraine/clorraine" },
      {
        icon: "discord",
        link: "https://discord.gg/7ckPjharmD",
        ariaLabel: "Clorraine channel on the AmigaDev Discord",
      },
    ],
    footer: {
      message:
        "Clorraine is an independent project. Amiga, AmigaOS, Kickstart, and Workbench are trademarks of Amiga Corporation. Not affiliated with or endorsed by Amiga Corporation or Hyperion Entertainment.",
      // The footer is raw HTML, so its link carries the `/clorraine/` base.
      copyright: 'Apache 2.0 · © 2026 OpenLorraine · <a href="/clorraine/project/credits">Credits and thanks</a>',
    },
  },
});
