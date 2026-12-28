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
// `figures` lays screenshots (public/screens/, from scripts/screenshots.mjs) in the page: at its top (`at: 'top'`),
// after a section (`after`, the section's heading) or before a paragraph (`before`, how its first line begins).
// `caption` says under a picture what it shows; `phone: true` is for a phone's screen, laid narrow.
// `anchors` gives an address to a line that is no heading ({ its anchor: how the line begins }), for the home to link
// to it: the sync stops when no line begins so.
// `wrap: true` breaks the long lines of the page's code blocks: for commands to read whole and to complete, not for
// a program's output, whose columns would no longer line up.
// `closing` ends the page with a line of the site's own, in Markdown, its links written as from the repository's root.
export const GROUPS = [
  {
    label: 'Start here',
    pages: [
      {
        slug: 'download',
        label: 'Download',
        description: 'The latest ApduStudio for Windows, macOS and Linux: the files of each release, how to check them, and what each system asks at the first start.',
        parts: [{ file: 'README.md', sections: ['Download'] }],
        anchors: { macos: '- **macOS' },
      },
      {
        slug: 'system-setup',
        label: 'Set up PC/SC',
        description: 'What may need a setting on Windows, Linux or macOS: escape commands to a USB reader, the commands Windows sends to a card on its own, and who may use pcscd. What you see, what to set, how to check it and how to undo it.',
        parts: [{ file: 'docs/system-setup.md' }],
        wrap: true,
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
        description: 'apdustudio-cli mcp lets an agent (Claude Code, Codex, Gemini CLI, VS Code...) work with a smart card: list the readers, send commands and run scripts, in a session that stays open between its calls.',
        parts: [{ file: 'README.md', sections: ['Agents (MCP)'] }],
      },
      {
        slug: 'phone',
        label: 'Phone as a reader',
        description: "An Android phone with NFC as a contactless reader for ApduStudio, over the local network: pairing it, listening for it, the cards it serves, storage cards included, and what it does differently from a USB reader.",
        parts: [{ file: 'README.md', sections: ['A phone as a contactless reader'] }],
        closing: "**Privacy.** What the app reads, keeps and sends is in [its privacy policy](docs/privacy.md).",
        figures: [
          {
            shot: 'android-live', at: 'top', phone: true,
            alt: "ApduStudio for Android, linked to a PC: its lamps, the last command, a VERIFY an agent sent and the person approved, its time, and the card in place",
            caption: 'ApduStudio for Android, linked, with a test card. The values are made up, the PIN too.',
          },
          { shot: 'pairing', before: '**Pairing.**', alt: "The Phones dialog while a phone pairs: the QR code to scan, the PC's address, the port and the fingerprint of its key" },
          { shot: 'card-info', before: '- **Card info** shows', alt: "Card info for the demo's phone: a type A card's UID, ATQA and SAK, each decoded" },
          {
            shot: 'android-storage-card', before: '- **A storage card**', phone: true,
            alt: "ApduStudio for Android's CARD view with an NFC-V storage card in place: its UID, its DSFID, its longest frame and the ATR built for it",
            caption: 'A storage card on the phone.',
          },
        ],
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
      {
        // For a script's author too: what each class FF command does on a phone (its section 8), as the README says
        slug: 'phone-link',
        label: 'Phone link protocol',
        description: 'The protocol between ApduStudio and ApduStudio for Android: pairing, messages, what each PC/SC class FF command does on a phone, card by card, errors and security.',
        parts: [{ file: 'docs/phone-link.md' }],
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

// Pages the sidebar leaves out: the site's footer and another page link to them
export const UNLISTED = [
  {
    // Google Play and the app's users hold this address, https://ialto.github.io/apdustudio/privacy/: never change it
    slug: 'privacy',
    description: 'What ApduStudio for Android reads, where it goes, what the app keeps on the phone and the permissions it asks for.',
    parts: [{ file: 'docs/privacy.md' }],
  },
];

// The README's sections the home shows (src/content/docs/index.mdx imports them from src/generated/)
export const HOME_SECTIONS = ['Try it'];

// The README's sections no page needs: the site has a page for what they point to
export const LEFT_OUT = ['Contributing'];
