# ApduStudio's site

The documentation site, <https://ialto.github.io/apdustudio/>: [Astro](https://astro.build) with its documentation
theme, [Starlight](https://starlight.astro.build) (search, sidebar, code blocks with a copy button).

## One source for the text

The text stays in the repository's Markdown: `README.md`, `docs/js-api.md`, `docs/js-scripts.md`, `CHANGELOG.md` and
`CONTRIBUTING.md`. Before each build, `scripts/sync-docs.mjs` writes the pages from them into `src/content/docs/`
(git-ignored): it splits the README into pages by its `##` sections, gives each page its title, and rewrites the
relative links, to a page of the site when they point to a Markdown file it publishes, to GitHub otherwise.
`site.config.mjs` says which section goes on which page, and the sidebar's order.

The sync stops, and the build with it, on:

- a link to a file or a heading that doesn't exist;
- a README `##` section that no page holds: a new section needs its line in `site.config.mjs`;
- a README without the sections the home shows ("Try it").

Then `starlight-links-validator` checks every link of the built pages.

The home, `src/content/docs/index.mdx`, is the only page written by hand: it shows what ApduStudio does and why it,
and points to the pages. What it takes from the repository (the README's first paragraphs and "Try it", the version,
the release's file names, the examples) comes from `src/generated/`, which the sync writes. Its `.apdu` example is
`scripts/first-steps.apdu`, the run its screenshot shows.

## Build

Node.js 22 or later:

```sh
npm install
npm run dev        # http://localhost:4321/apdustudio/, the pages written again at each start
npm run build      # dist/
npm run preview    # dist/, served as GitHub Pages would
```

`APDUSTUDIO_ROOT=../other-checkout npm run build` builds the site from another checkout's Markdown, to see a
branch's text before it is merged.

## Screenshots

`public/screens/` holds the window's screenshots, in both themes, made with the demo reader by
`scripts/screenshots.mjs`, and `public/og.jpg` the picture a shared link shows. The window and its exchanges show
`scripts/first-steps.apdu`, a run that passes (`apdustudio-cli` checks it first); the Script panel shows
`examples/demo.apdu`, whose failures show how a run names a difference; the approval is the window's sample
(`--show approval`), the VERIFY an agent asks for. The same script records
`src/data/agent-session.json`, the agent's session the home shows: `apdustudio-cli mcp --demo` answers the calls it
lists (`AGENT_CALLS`), the VERIFY refused since no window is open. Make them again when the window or the MCP server
changes, before a release, and look at each one:

```sh
cargo build                                     # in the repository: target/debug/ApduStudio
npm run screenshots                             # here, with that build
npm run screenshots -- --exe PATH --repo DIR    # another build, another checkout's examples
```

The window opens with `--demo` only (a window without it would take the agents' MCP calls), with its settings in a
scratch folder.

## Publishing

`.github/workflows/pages.yml` builds the site and publishes it on GitHub Pages when the Release workflow of a
version tag ends well, so that it documents the released version and its download links find the release's files;
or by hand (Actions, Pages, Run workflow), for a tag given or a branch. The GitHub links of the pages point to the
tag.
