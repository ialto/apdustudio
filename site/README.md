# ApduStudio's site

The documentation site, <https://ialto.github.io/apdustudio/>: [Astro](https://astro.build) with its documentation
theme, [Starlight](https://starlight.astro.build) (search, sidebar, code blocks with a copy button).

## One source for the text

The text stays in the repository's Markdown: `README.md`, `docs/system-setup.md`, `docs/js-api.md`,
`docs/phone-link.md`, `docs/js-scripts.md`, `docs/privacy.md`, `CHANGELOG.md` and `CONTRIBUTING.md`. Before each build,
`scripts/sync-docs.mjs` writes the pages from them into `src/content/docs/` (git-ignored): it splits the README into
pages by its `##` sections, gives each page its title, and rewrites the relative links, to a page of the site when they
point to a Markdown file it publishes, to GitHub otherwise. `site.config.mjs` says which section goes on which page, the
sidebar's order, and where each screenshot goes. The privacy policy of ApduStudio for Android is at `/privacy/`, an
address Google Play holds: it must not change. The studies (`docs/studies/`) aren't published: a link to one goes to
GitHub.

The sync stops, and the build with it, on:

- a link to a file or a heading that doesn't exist;
- a README `##` section that no page holds: a new section needs its line in `site.config.mjs`;
- a screenshot whose place is gone: the heading or the paragraph `site.config.mjs` lays it by was reworded;
- a README without the sections the home shows ("Try it").

Then `starlight-links-validator` checks every link of the built pages.

The home, `src/content/docs/index.mdx`, is the only page written by hand: what ApduStudio does, who makes it and why,
each part with what shows it (a screenshot, an example, a run), and links to the pages. What it takes from the
repository (the README's "Try it", the version and its date in `CHANGELOG.md`, the release's file names) comes from
`src/generated/`, which the sync writes. Its `.apdu` example is the repository's `examples/first-steps.apdu`, the run
its screenshot and its terminal show, and the README's picture too.

The Android app's link to Google Play follows the README: once its section on phones holds
`https://play.google.com/store/apps/details?id=com.ialto.apdustudio`, the home gives it, beside the phone and among the
downloads. Until then, the home says no release ships the app yet. The sync stops if the link's identifier isn't the
app's (`applicationId`). Put the link in the README once the page is open to everyone, not before.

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

## Colours and fonts

`src/styles/apdustudio.css` holds the look: petrol for the structure and the links, the icon's amber for what counts,
each theme with all of its colours. What lies on petrol in both themes (the head of the pages, the home's top) has one
set of them.

The text is in Ubuntu and the code in Ubuntu Mono, as in the window and the Android app. `public/fonts/` holds them cut
down to the characters the pages use, made by `scripts/fonts.py` from the fonts in `assets/fonts` and in the app; the
site asks no other server for a font. They are modified versions under the
[Ubuntu Font Licence 1.0](public/fonts/UFL.txt), which is published beside them: their names say so, as it asks.

## Screenshots

`public/screens/` holds the window's screenshots, in both themes, made with the demo reader by
`scripts/screenshots.mjs`, and `public/og.jpg` the picture a shared link shows. The window and its exchanges show
`examples/first-steps.apdu`, a run that passes (`apdustudio-cli` checks it first); the Script panel shows
`examples/demo.apdu`, whose failures show how a run names a difference; the approval is the window's sample
(`--show approval`), the VERIFY an agent asks for; the pairing's code (`--show pairing`) and Card info
(`--show card-info`) are the demo phone's. The same script records
`src/data/first-steps-run.txt`, the run of `examples/first-steps.apdu` as `apdustudio-cli` prints it, which the home
shows. Make them again when the window or the MCP server
changes, before a release, and look at each one. The help shows the version: make them once `Cargo.toml` has the new
one.

```sh
cargo build                                     # in the repository: target/debug/ApduStudio
npm run screenshots                             # here, with that build
npm run screenshots -- --exe PATH --repo DIR    # another build, another checkout's examples
npm run screenshots -- --android DIR            # with the Android app's screens
npm run screenshots -- --og                     # only the shared link's picture, for a change of its words
```

The Android app's pictures (`android-*.webp`) come from the screens its tests draw with made-up values, in
`android/app/build/screenshots` ([android/README.md](../android/README.md) says how to run them): `--android` takes that
folder. Without it, they stay as they are.

The window opens with `--demo` only (a window without it would take the agents' MCP calls), with settings of its own in
a scratch folder for each picture. It opens a dozen times, two at once, in about a minute, and takes the focus each
time: leave the mouse and the keyboard alone meanwhile.

## Publishing

`.github/workflows/pages.yml` builds the site and publishes it on GitHub Pages by hand, apart from the releases:
Actions, Pages, Run workflow, with the branch, tag or commit to publish (`main` when left as it is). Its Markdown and
its `site/` make the pages, whose GitHub links point to that ref. The home's version, date and downloads are the
latest release's, which the workflow asks of GitHub (`LATEST_RELEASE`); on one's machine, they are the checkout's
version and the README's file names. A text written for a version not yet released waits for it: publish `main`
once the release is out, or the release's tag. The build stops on a text ahead of the latest release: a version not
released yet, or changes under `CHANGELOG.md`'s `[Unreleased]`. For these, tick **unreleased** when the text can go
before them, a fix to the site say.

