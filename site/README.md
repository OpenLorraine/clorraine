# Clorraine documentation site

The public site is a VitePress package. It is separate from `docs/`, which holds
internal findings and review records. Do not point VitePress at `docs/`.

## Local development

From the repository root:

```sh
make site-dev
```

Or from this directory:

```sh
npm ci
npm run docs:dev
```

The dev server prints a local URL. The production build is:

```sh
make site-check
```

`site-check` performs a clean install and a production build. VitePress fails
the build on a dead internal link, so a green build is also a link check.

## Deployment

`.github/workflows/docs.yml` builds the site on every pull request that touches
it and deploys from `main` with GitHub Pages. The repository setting must use
**GitHub Actions** as the Pages source.

The production URL is <https://openlorraine.github.io/clorraine/>. The `base` in
`.vitepress/config.ts` is `/clorraine/`; change it only with a custom domain.

The README links to the site only after a deployment is verified at the
production URL.

## Content rules

- The current license is **Apache 2.0 with the Clorraine Output Exception**.
  v1.1.2 and earlier were published under MIT. Do not describe the current
  source as MIT.
- The compiler is a **developer preview**. Do not claim production readiness.
- Use only real acceptance captures. Do not present a mockup as an Amiga
  screenshot.
- Do not use Workbench or Kickstart screenshots as marketing images.
- Do not publish ROMs, Workbench media, the NDK archive, private email
  addresses, plans, or internal findings.
- Keep the trademark footer on every page; it is configured in
  `.vitepress/config.ts`.
- Test code samples before publishing. The complete runnable samples on the
  types, generics, lambdas, and MMIO pages were compiled and run with the
  driver; the ownership page's rejection is the documented compile-fail case.

## Blog

Posts live in `blog/`, one Markdown file each. The file name is the URL slug:
`blog/lorraine-again.md` is published at `/blog/lorraine-again`. The blog
index lists every post newest first from its front matter, through the data
loader in `.vitepress/theme/blog.data.ts`, so publishing a post is adding one
file:

```md
---
title: "Post title"
description: "One sentence for the index card and search results."
date: 2026-11-28
author: Your name
lastUpdated: false
---
```

`date` is required; the build fails without it. The theme puts a link back to
the index, the date, and the author above each post's title. Posts follow the
content rules above.

## Assets

- Screenshots are derived from `docs/amiga-sdk/*.png`, the First Light, Boing,
  and Prism Copperline captures, and the Kickstart 3.1 GUI and shell captures;
  they live in `public/screenshots/`.
- `hello-intro.webp` is a real FS-UAE capture of the installer's Amiga hello
  (`share/clorraine/examples/hello-amiga.clo`), run with the installer's own
  command on an A1200/Kickstart 3.1 under a private Xvfb display. The
  `vscode-*.webp` images are real captures of VS Code with the Marketplace
  extension, taken in an isolated profile: the `clorraine new` starter project
  and `examples/ownership-fail.clo`. They are captured at 1x in a 686-px-wide
  window, the width of a figure in the article column, so the browser shows
  them pixel for pixel; a wider capture is scaled down and its text blurs.
  Re-take them when the editor or the intro changes visibly.
- The social preview is `public/og.png` (1200×630).
- The logo and favicon are `public/logo.svg` and `public/favicon.svg`.
- Inter and JetBrains Mono are served locally from
  `.vitepress/theme/fonts/`; their OFL texts are in `public/licenses/`.
- The canonical editor grammar in `editors/clorraine.tmLanguage.json` is loaded
  for syntax highlighting, so there is one grammar for the site and the VS Code
  extension.

## Live demo assets

The First Light player is a pinned, self-hosted Copperline 1.1.0 bundle:

| Path | Contents |
|---|---|
| `public/copperline/pkg/` | Copperline browser JavaScript and WebAssembly |
| `public/copperline/aros/` | AROS ROMs, license, acknowledgements |
| `public/demos/first-light.clstate` | Saved Copperline machine state |
| `public/demos/first-light.adf` | Bootable A500 ADF of the same build |
| `public/demos/boing.clstate` | Saved Copperline machine state |
| `public/demos/boing.adf` | Bootable A500 ADF of the same build |
| `public/demos/prism.clstate` | Saved Copperline machine state (running game) |
| `public/demos/prism.adf` | Bootable A500 ADF of the same build |

The states are tied to the bundle. If you update `public/copperline/`,
regenerate every state and ADF from the same Copperline build; otherwise the
player may refuse a state or run a different demo. The provenance and
regeneration steps are in `public/copperline/NOTICE.md`. The ADFs are built from
their sources with the `--release --profile hosted-amiga-13` options.

The example pages link to the ADFs directly. `site/.env` registers `adf` in
`VITE_EXTRA_EXTENSIONS`, so VitePress's client router leaves those clicks to the
browser. Without it, the router treats the link as a documentation page and
opens the 404 page instead of downloading the file.
