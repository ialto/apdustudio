// The site's address and its pages: read by astro.config.mjs (the sidebar) and by scripts/sync-docs.mjs (which
// writes the pages from the repository's Markdown). The Markdown stays the one source of the text.

export const SITE = 'https://ialto.github.io';
export const BASE = '/apdustudio';
export const REPO = 'https://github.com/ialto/apdustudio';

// Each page: its slug (its address under BASE), its label in the sidebar, and the Markdown it is made of, in order.
// A part is a whole file, or some of the README's `##` sections, named as written. A part's file or section may be
// missing (`optional`): an older or newer README is still built. Every README section must land somewhere: on a
// page, on the home (HOME_SECTIONS) or in LEFT_OUT, or the sync stops.
// `title` sets the page's title; without it, the first part's heading is the title. `description` is the page's
// summary for search engines; without it, its first paragraph.
// `figures` lays screenshots (public/screens/, from scripts/screenshots.mjs) at the top of the page or after a section.
export const GROUPS = [
  {
    label: 'Start here',
    pages: [
      {
        slug: 'download',
        label: 'Download',
        description: 'The latest ApduStudio for Windows, macOS and Linux: the files of each release, how to check them, and what each system asks at the first start.',
        parts: [{ file: 'README.md', sections: ['Download'] }],
      },
      {
        slug: 'build',
        label: 'Build and run',
        description: "Build ApduStudio from source with Rust on Windows, Linux or macOS, what changes from one system to another, and the window's command-line options.",
        parts: [{ file: 'README.md', sections: ['Build and run'] }],
      },
    ],
  },
  {
    label: 'Use it',
    pages: [
      {
        slug: 'window',
        label: 'The window',
        description: "ApduStudio's window: the connection bar, the script, the exchanges and their detail decoded by the standards, the command line, the help, the settings and the log file.",
        parts: [{ file: 'README.md', sections: ['The window', 'Settings', 'The log file'] }],
        figures: [
          { shot: 'window', at: 'top', alt: 'ApduStudio after a run that passed: the script, the exchanges and the detail of an answer' },
          { shot: 'help', after: 'The window', alt: "The help beside the work: its topics, a search box and the overview's text" },
        ],
      },
      {
        slug: 'apdu-scripts',
        label: '.apdu scripts',
        description: 'The .apdu format: a fixed sequence of commands, each with the answer it expects, and how a run judges each answer.',
        parts: [{ file: 'README.md', sections: ['Scripts (`.apdu`)'] }],
        figures: [{ shot: 'script', at: 'top', alt: "The Script panel after a run of examples/demo.apdu: each command with its step, its expected answer and its result, a missing record and an unfilled PIN failing" }],
      },
      {
        slug: 'js-scripts',
        label: 'JavaScript scripts',
        description: "JavaScript scripts compute what can't be written in advance: cryptograms, secure messaging, loops, decisions on the card's answers.",
        parts: [{ file: 'README.md', sections: ['JavaScript scripts (`.js`)'] }],
      },
      {
        slug: 'cli',
        label: 'Command line',
        description: 'apdustudio-cli runs scripts without a window, from a terminal, on a test bench or in CI: its options, its report, JSON lines and exit codes.',
        parts: [{ file: 'README.md', sections: ['Running scripts from a terminal'] }],
      },
      {
        slug: 'agents',
        label: 'Agents (MCP)',
        description: 'apdustudio-cli mcp lets an agent (Claude Code, Codex, Gemini CLI, VS Code...) work with a test card: reading commands at once, any other with your approval.',
        parts: [{ file: 'README.md', sections: ['Agents (MCP)'] }],
      },
    ],
  },
  {
    label: 'Reference',
    pages: [
      {
        slug: 'js-api',
        label: 'JavaScript API',
        parts: [{ file: 'docs/js-api.md' }],
      },
    ],
  },
  {
    label: 'Project',
    pages: [
      {
        slug: 'changelog',
        label: 'Changelog',
        parts: [{ file: 'CHANGELOG.md' }],
      },
      {
        slug: 'contributing',
        label: 'Contributing',
        title: 'Contributing',
        description: "How ApduStudio's code is laid out, its tests, the checks before pushing, the workflows and how a release is published.",
        parts: [
          { file: 'CONTRIBUTING.md', optional: true },
          // Before CONTRIBUTING.md, the README held the code's layout and the tests
          { file: 'README.md', sections: ['Code', 'Tests'], optional: true },
          { file: 'README.md', sections: ['Licence'] },
        ],
      },
      {
        // The maintainers' design, its decisions and the alternatives left: not the reference a script's author needs
        slug: 'js-design',
        label: 'JavaScript design',
        description: "Why ApduStudio's JavaScript scripts are built as they are: the engine, the API, the decisions and the alternatives left.",
        parts: [{ file: 'docs/js-scripts.md' }],
      },
    ],
  },
];

// The README's sections the home shows (src/content/docs/index.mdx imports them from src/generated/)
export const HOME_SECTIONS = ['Try it'];

// The README's sections no page needs: the site has a page for what they point to
export const LEFT_OUT = ['Contributing'];
