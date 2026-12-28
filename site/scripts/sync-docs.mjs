// Writes the site's pages from the repository's Markdown, before `astro build` or `astro dev`: README.md (split into
// pages by its `##` sections), docs/system-setup.md, docs/js-api.md, docs/phone-link.md, docs/js-scripts.md,
// docs/privacy.md, CHANGELOG.md and CONTRIBUTING.md stay the one source of the text. The pages go to src/content/docs/
// beside the home (index.mdx, written by hand), and what the home takes from the repository to src/generated/; both are
// git-ignored.
//
// It gives each page the `title` Starlight needs, lays the screenshots site.config.mjs names, and rewrites the
// relative links: to a page of the site (with its anchor) when they point to a Markdown file it publishes, to GitHub
// otherwise. A link to a heading or a file that doesn't exist, or a README section no page holds, stops it.

import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join, posix, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import GithubSlugger from 'github-slugger';
import sharp from 'sharp';
import { BASE, GROUPS, HOME_SECTIONS, LEFT_OUT, REPO, UNLISTED } from '../site.config.mjs';

const SITE_DIR = resolve(dirname(fileURLToPath(import.meta.url)), '..');
// The checkout whose Markdown it reads: this one, or another (APDUSTUDIO_ROOT) to try a branch's text
const ROOT = process.env.APDUSTUDIO_ROOT ? resolve(process.env.APDUSTUDIO_ROOT) : resolve(SITE_DIR, '..');
const DOCS = join(SITE_DIR, 'src/content/docs');
const GENERATED = join(SITE_DIR, 'src/generated');
const SCREENS = join(SITE_DIR, 'public/screens');

// The version the GitHub links point to: the tag being published, else main
const REF = process.env.DOCS_REF || (process.env.GITHUB_REF_TYPE === 'tag' ? process.env.GITHUB_REF_NAME : 'main');

const pages = [...GROUPS.flatMap((g) => g.pages), ...UNLISTED];
const problems = [];

// ---- Markdown, read just enough: fenced code, headings, sections

/** Splits a document into lines, each marked as inside a fenced code block or not, and as one's opening fence. */
function lines(text) {
  const out = [];
  let fence = null;
  for (const line of text.replace(/\r\n/g, '\n').split('\n')) {
    const m = line.match(/^\s*(`{3,}|~{3,})/);
    if (fence) {
      out.push({ line, code: true });
      if (m && m[1][0] === fence[0] && m[1].length >= fence.length && !line.trim().slice(m[1].length).trim()) fence = null;
    } else if (m) {
      fence = m[1];
      out.push({ line, code: true, opens: true });
    } else {
      out.push({ line, code: false });
    }
  }
  return out;
}

/** A heading's text as it reads: no code marks, links reduced to their text, no emphasis (outside code). */
function plain(md) {
  return md
    .replace(/!?\[([^\]]*)\](\([^)]*\)|\[[^\]]*\])?/g, '$1')
    .split(/(`+[^`]*`+)/)
    .map((p) => (p.startsWith('`') ? p.replace(/^`+|`+$/g, '') : p.replace(/(\*\*|__)(.*?)\1/g, '$2').replace(/(\*|\b_)(.*?)\1/g, '$2')))
    .join('')
    .trim();
}

/** A file's headings, with the anchor GitHub gives each. */
function headings(doc) {
  const slugger = new GithubSlugger();
  const found = [];
  doc.forEach(({ line, code }, index) => {
    const m = !code && line.match(/^(#{1,6})\s+(.*?)\s*#*\s*$/);
    if (m) found.push({ index, level: m[1].length, raw: m[2], text: plain(m[2]), slug: slugger.slug(plain(m[2])) });
  });
  return found;
}

const sources = new Map();
function source(file) {
  if (!sources.has(file)) {
    const path = join(ROOT, file);
    if (!existsSync(path)) return null;
    const doc = lines(readFileSync(path, 'utf8'));
    sources.set(file, { file, doc, headings: headings(doc) });
  }
  return sources.get(file);
}

/** A `##` section of a file: its heading and the lines up to the next `##` (or `#`). */
function section(src, name) {
  const at = src.headings.findIndex((h) => h.level === 2 && h.raw === name);
  if (at < 0) return null;
  const head = src.headings[at];
  const next = src.headings.slice(at + 1).find((h) => h.level <= 2);
  return { head, from: head.index, to: next ? next.index : src.doc.length };
}

// ---- The pages: which lines of which file each holds

/** Each piece of a page: a range of a file's lines, and whether its first heading is dropped (it is the title). */
function assemble(page) {
  const pieces = [];
  let title = page.title;
  for (const part of page.parts) {
    const src = source(part.file);
    if (!src) {
      if (!part.optional) problems.push(`${part.file}: missing, and the page ${page.slug} needs it`);
      continue;
    }
    if (!part.sections) {
      // A whole file: its `#` heading is the page's title (Starlight shows the title)
      const h1 = src.headings.find((h) => h.level === 1);
      title ??= h1?.text;
      pieces.push({ src, from: 0, to: src.doc.length, drop: h1 });
      continue;
    }
    for (const name of part.sections) {
      const s = section(src, name);
      if (!s) {
        if (!part.optional) console.warn(`  ${part.file}: no section "${name}" for the page ${page.slug}`);
        continue;
      }
      const isTitle = title === undefined;
      if (isTitle) title = s.head.text;
      pieces.push({ src, from: s.from, to: s.to, drop: isTitle ? s.head : null });
    }
  }
  if (pieces.length === 0) problems.push(`the page ${page.slug} has no text`);
  return { ...page, title, pieces };
}

const assembled = pages.map(assemble);

// A heading's "[1.6.0]" with no "[1.6.0]: URL" under it shows its brackets, here as on GitHub: say so
for (const src of sources.values()) {
  const defined = new Set(src.doc.filter((l) => !l.code).map((l) => l.line.match(/^\s{0,3}\[([^\]]+)\]:\s/)?.[1]?.toLowerCase()).filter(Boolean));
  for (const h of src.headings) {
    for (const [, label] of h.raw.matchAll(/\[([^\]]+)\](?![(\[:])/g)) {
      if (!defined.has(label.toLowerCase())) console.warn(`  ${src.file}: the heading "${h.raw}" has no link definition for [${label}]`);
    }
  }
}

// The home's sections, kept with their heading. The home needs them ("Try it" is how a visitor starts, with a reader
// or without one): a README without one stops the sync rather than give a home without it.
const readme = source('README.md');
const homePieces = HOME_SECTIONS.map((name) => {
  const s = section(readme, name);
  if (!s) problems.push(`README.md: no section "${name}", which the home shows (HOME_SECTIONS in site.config.mjs)`);
  return s && { name, piece: { src: readme, from: s.from, to: s.to, drop: null } };
}).filter(Boolean);

// Every README section lands somewhere
const placed = new Set([...HOME_SECTIONS, ...LEFT_OUT]);
for (const p of assembled) for (const piece of p.pieces) if (piece.src.file === 'README.md') placed.add(piece.src.headings.find((h) => h.index === piece.from)?.raw);
for (const h of readme.headings) {
  if (h.level === 2 && !placed.has(h.raw)) {
    problems.push(`README.md: the section "${h.raw}" is on no page: add it to site.config.mjs (GROUPS, HOME_SECTIONS or LEFT_OUT)`);
  }
}

// ---- Where each heading of each file ends up: its page, and its anchor there

const anchors = new Map(); // file -> (GitHub anchor -> { page, hash, text })
const fileHome = new Map(); // file -> the page a link to the whole file goes to
function place(file, slug, target) {
  if (!anchors.has(file)) anchors.set(file, new Map());
  if (!anchors.get(file).has(slug)) anchors.get(file).set(slug, target);
}
function placePieces(slug, title, pieces) {
  const slugger = new GithubSlugger();
  for (const piece of pieces) {
    if (!fileHome.has(piece.src.file) && !(piece.src.file === 'README.md')) fileHome.set(piece.src.file, { page: slug, title });
    for (const h of piece.src.headings) {
      if (h.index < piece.from || h.index >= piece.to) continue;
      if (piece.drop && h === piece.drop) place(piece.src.file, h.slug, { page: slug, hash: '', text: title });
      else place(piece.src.file, h.slug, { page: slug, hash: slugger.slug(h.text), text: h.text });
    }
  }
}
for (const p of assembled) placePieces(p.slug, p.title, p.pieces);
// The home's sections, in index.mdx: their anchors are the home's
placePieces('', 'ApduStudio', homePieces.map((h) => h.piece));
fileHome.set('README.md', { page: '', title: 'ApduStudio' });

const pageUrl = (slug) => `${BASE}/${slug ? `${slug}/` : ''}`;
const titleOf = (slug) => assembled.find((p) => p.slug === slug)?.title ?? 'ApduStudio';

// ---- Links

const IMAGE = /\.(png|jpe?g|gif|svg|webp|avif)$/i;
const copiedImages = new Map();

/** Where a link of `file`, on the page `slug`, goes on the site. */
function resolveLink(target, file, slug, text) {
  if (/^[a-z][a-z0-9+.-]*:/i.test(target) || target.startsWith('//')) return { url: target, text };
  const [path, hash = ''] = target.split('#');
  const repoPath = path ? posix.normalize(posix.join(posix.dirname(file), path)) : file;
  const named = text.replace(/`/g, '').trim();
  const isName = path && (named === path || named === repoPath || named === posix.basename(repoPath));

  if (sources.has(repoPath) || fileHome.has(repoPath)) {
    const to = hash ? anchors.get(repoPath)?.get(hash) : { page: fileHome.get(repoPath)?.page, hash: '' };
    if (!to || to.page === undefined) {
      problems.push(`${file}: the link "${target}" points to a heading the site doesn't have`);
      return { url: target, text };
    }
    const url = to.page === slug && to.hash ? `#${to.hash}` : `${pageUrl(to.page)}${to.hash ? `#${to.hash}` : ''}`;
    // "[docs/js-api.md](docs/js-api.md)" reads as the page it now is
    const label = isName ? (hash ? to.text : fileHome.get(repoPath)?.title ?? titleOf(to.page)) : text;
    return { url, text: label };
  }

  const abs = join(ROOT, repoPath);
  if (!existsSync(abs)) {
    problems.push(`${file}: the link "${target}" points to ${repoPath}, which doesn't exist`);
    return { url: target, text };
  }
  if (IMAGE.test(repoPath)) {
    const name = repoPath.replace(/[/\\]/g, '-');
    copiedImages.set(name, abs);
    return { url: `../../generated/images/${name}`, text, image: true };
  }
  const kind = statSync(abs).isDirectory() ? 'tree' : 'blob';
  return { url: `${REPO}/${kind}/${REF}/${repoPath.replace(/\/$/, '')}${path.endsWith('/') ? '/' : ''}${hash ? `#${hash}` : ''}`, text };
}

/** The spans of inline code in a stretch of text, which hold no links. */
function codeSpans(text) {
  const spans = [];
  const re = /(`+)([\s\S]*?[^`])\1(?!`)/g;
  let m;
  while ((m = re.exec(text))) spans.push([m.index, m.index + m[0].length]);
  return spans;
}

const LINK = /(!?)\[((?:[^\]\\]|\\.)*)\]\(([^()\s]+)(\s+"[^"]*")?\)/g;

/** Rewrites the links of a stretch of prose (no fenced code). */
function rewriteProse(text, file, slug) {
  const spans = codeSpans(text);
  return text.replace(LINK, (whole, bang, label, target, titleAttr = '', offset) => {
    if (spans.some(([a, b]) => offset >= a && offset < b)) return whole;
    const r = resolveLink(target, file, slug, label);
    return `${bang}[${r.text}](${r.url}${titleAttr})`;
  });
}

/** A piece's Markdown for the page `slug`: its title heading dropped, its links rewritten, and the HTML `inserts`
 * gives for a line ({ line: index in the file, html }) put before it. `wrap` breaks its code blocks' long lines,
 * and `anchors` ({ line: index in the file, id }) give an address to list items. */
function render(piece, slug, inserts = [], { wrap = false, anchors = [] } = {}) {
  const out = [];
  let prose = [];
  const flush = () => {
    if (prose.length) out.push(rewriteProse(prose.join('\n'), piece.src.file, slug));
    prose = [];
  };
  for (let i = piece.from; i < piece.to; i++) {
    if (piece.drop && i === piece.drop.index) continue;
    const { line, code, opens } = piece.src.doc[i];
    for (const { html } of inserts.filter((f) => f.line === i)) {
      flush();
      out.push('', html, '');
    }
    if (code) {
      flush();
      // The mark is Expressive Code's, after the block's language: "text" stands for none
      out.push(opens && wrap ? line.replace(/^(\s*(?:`{3,}|~{3,}))\s*(\S*)/, (_, marks, lang) => `${marks}${lang || 'text'} wrap`) : line);
    } else {
      const anchor = anchors.find((a) => a.line === i);
      prose.push(anchor ? line.replace(/^(\s*(?:[-*]\s+)?)/, `$1<span id="${anchor.id}"></span>`) : line);
    }
  }
  flush();
  return out.join('\n').replace(/^\s*\n/, '').trimEnd();
}

// ---- Screenshots, in both themes: the reader's one is shown (src/styles/apdustudio.css)

async function figure({ shot, alt, caption, phone }) {
  const text = (t) => t.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/"/g, '&quot;');
  const images = [];
  for (const theme of ['light', 'dark']) {
    const file = join(SCREENS, `${shot}-${theme}.webp`);
    if (!existsSync(file)) {
      problems.push(`public/screens/${shot}-${theme}.webp is missing: run npm run screenshots`);
      continue;
    }
    // Its size, so that the page doesn't move as it comes
    const { width, height } = await sharp(file).metadata();
    images.push(
      `<img class="ax-${theme}" src="${BASE}/screens/${shot}-${theme}.webp" alt="${text(alt)}" width="${width}" height="${height}" loading="lazy" decoding="async">`,
    );
  }
  const under = caption ? `<figcaption>${text(caption)}</figcaption>` : '';
  return `<figure class="ax-shot${phone ? ' ax-shot--phone' : ''}">${images.join('')}${under}</figure>`;
}

// ---- The description of a page: its first paragraph, as text

function description(md) {
  for (const block of md.split(/\n\s*\n/)) {
    const b = block.trim();
    if (!b || /^(#|```|~~~|\||<|-|\*|\d+\.|>)/.test(b)) continue;
    const text = plain(b.replace(/\s+/g, ' '));
    if (text.length < 40) continue;
    if (text.length <= 200) return text;
    const cut = text.slice(0, 200);
    const end = Math.max(cut.lastIndexOf('. '), cut.lastIndexOf(': '));
    return end > 80 ? `${cut.slice(0, end + 1)}` : `${cut.slice(0, cut.lastIndexOf(' '))}…`;
  }
  return undefined;
}

const yaml = (s) => JSON.stringify(s);

// ---- The files, made in memory first: nothing is written while a problem is found

const outputs = new Map(); // path -> text
for (const page of assembled) {
  const blocks = [];
  const figures = [];
  for (const f of page.figures ?? []) figures.push({ ...f, html: await figure(f), laid: f.at === 'top' });
  const unplaced = new Map(Object.entries(page.anchors ?? {}));
  for (const piece of page.pieces) {
    const lineOf = (start) => piece.src.doc.findIndex((l, i) => i >= piece.from && i < piece.to && !l.code && l.line.startsWith(start));
    // A screenshot `before` a paragraph goes before the line that begins so
    const inserts = [];
    for (const f of figures.filter((f) => f.before && !f.laid)) {
      const line = lineOf(f.before);
      if (line < 0) continue;
      inserts.push({ line, html: f.html });
      f.laid = true;
    }
    const anchors = [];
    for (const [id, start] of unplaced) {
      const line = lineOf(start);
      if (line < 0) continue;
      anchors.push({ line, id });
      unplaced.delete(id);
    }
    let md = render(piece, page.slug, inserts, { wrap: page.wrap, anchors });
    // A screenshot `after` a section goes at its end
    for (const f of figures.filter((f) => f.after)) {
      if (!piece.src.headings.some((h) => h.raw === f.after && h.index === piece.from)) continue;
      md = `${md}\n\n${f.html}`;
      f.laid = true;
    }
    blocks.push(md);
  }
  if (page.closing) blocks.push(rewriteProse(page.closing, 'README.md', page.slug));
  for (const f of figures) {
    if (!f.laid) problems.push(`the page ${page.slug} has no "${f.before ?? f.after}" for its screenshot ${f.shot}: change its place in site.config.mjs`);
  }
  for (const [id, start] of unplaced) {
    problems.push(`the page ${page.slug} has no line beginning "${start}" for its anchor #${id}: change it in site.config.mjs`);
  }
  // A screenshot `at: 'top'` goes under the title, before the text that names its parts
  const tops = figures.filter((f) => f.at === 'top').map((f) => f.html);
  const body = [...tops, ...blocks].join('\n\n');
  const front = ['---', `title: ${yaml(page.title)}`];
  const desc = page.description ?? description(blocks.join('\n\n'));
  if (desc) front.push(`description: ${yaml(desc)}`);
  front.push('---', '');
  outputs.set(join(DOCS, `${page.slug}.md`), `${front.join('\n')}\n${body}\n`);
}
// The home's sections, imported by index.mdx
for (const { name, piece } of homePieces) {
  outputs.set(join(GENERATED, `${new GithubSlugger().slug(name)}.md`), `${render(piece, '')}\n`);
}
outputs.set(join(GENERATED, 'site.json'), `${JSON.stringify(homeData(), null, 2)}\n`);
if (process.env.LATEST_RELEASE) checkReleased(JSON.parse(process.env.LATEST_RELEASE).tag);

// The home's example: the repository's run that passes on the demo card, which its screenshots show
const FIRST_STEPS = 'examples/first-steps.apdu';
if (!existsSync(join(ROOT, FIRST_STEPS))) problems.push(`${FIRST_STEPS}: missing, and the home shows it`);

if (problems.length) {
  console.error(`The pages can't be written:\n${problems.map((p) => `  - ${p}`).join('\n')}`);
  process.exit(1);
}

// ---- Write: everything generated goes first; the home, written by hand, stays

mkdirSync(DOCS, { recursive: true });
for (const entry of readdirSync(DOCS)) if (entry !== 'index.mdx') rmSync(join(DOCS, entry), { recursive: true, force: true });
rmSync(GENERATED, { recursive: true, force: true });
mkdirSync(GENERATED, { recursive: true });
for (const [path, text] of outputs) writeFileSync(path, text);
if (copiedImages.size) {
  mkdirSync(join(GENERATED, 'images'), { recursive: true });
  for (const [name, abs] of copiedImages) copyFileSync(abs, join(GENERATED, 'images', name));
}
copyFileSync(join(ROOT, 'assets/icon.svg'), join(GENERATED, 'icon.svg'));
copyFileSync(join(ROOT, FIRST_STEPS), join(GENERATED, 'first-steps.apdu'));
mkdirSync(join(SITE_DIR, 'public'), { recursive: true });
copyFileSync(join(ROOT, 'assets/icon-small.svg'), join(SITE_DIR, 'public/favicon.svg'));

console.log(`  ${assembled.length} pages from the repository's Markdown, links to GitHub at ${REF}`);

// ---- What the home offers: the version and its date, the downloads

function homeData() {
  // The latest release, as pages.yml asks it of GitHub ({"tag":"v1.2.0","date":"2026-12-12","files":[...]}): the site
  // is published apart from the releases, and its text may be a branch's, but "Download version X" gives version X.
  if (process.env.LATEST_RELEASE) return releaseData(JSON.parse(process.env.LATEST_RELEASE));
  // A build on one's machine: the checkout's version and the README's file names
  const cargo = readFileSync(join(ROOT, 'Cargo.toml'), 'utf8');
  const version = cargo.match(/^\[package\][\s\S]*?^version\s*=\s*"([^"]+)"/m)?.[1];
  if (!version) throw new Error('Cargo.toml: no version');

  // The version's date, from its CHANGELOG heading ("## [1.2.0] - 2026-12-12"): none while it is unreleased
  const changelog = existsSync(join(ROOT, 'CHANGELOG.md')) ? readFileSync(join(ROOT, 'CHANGELOG.md'), 'utf8') : '';
  const escaped = version.replace(/[.]/g, '\\.');
  const released = changelog.match(new RegExp(`^## \\[${escaped}\\] - (\\d{4}-\\d{2}-\\d{2})\\s*$`, 'm'))?.[1] ?? null;

  // The window's file for each system, as the README's Download section names them (macOS's disk image before its
  // archive)
  const download = section(readme, 'Download');
  const text = download ? readme.doc.slice(download.from, download.to).map((l) => l.line).join('\n') : '';
  const names = [...text.matchAll(/`?(ApduStudio-(?:windows|linux|macos)-[a-z0-9]+\.(?:zip|tar\.gz|exe|dmg))`?/g)].map((m) => m[1]);
  const files = Object.fromEntries(['windows', 'macos', 'linux'].map((system) => [system, windowFile(names, system)]));
  const downloads = ['windows', 'macos', 'linux'].map((system) => ({
    system,
    file: files[system] ?? null,
    url: files[system] ? `${REPO}/releases/latest/download/${files[system]}` : `${REPO}/releases/latest`,
  }));

  return { version, released, ref: REF, repo: REPO, downloads, googlePlay: googlePlay() };
}

/** ApduStudio for Android's page on Google Play, once the README's section on phones links to it: null until then, and
 * the home says no release ships the app yet. The README is the switch, so the home and the phone's page agree. */
function googlePlay() {
  const phone = section(readme, 'A phone as a contactless reader');
  const text = phone ? readme.doc.slice(phone.from, phone.to).map((l) => l.line).join('\n') : '';
  const [url, id] = text.match(/https:\/\/play\.google\.com\/store\/apps\/details\?id=([\w.]+)/) ?? [];
  if (!url) return null;
  const gradle = join(ROOT, 'android/app/build.gradle.kts');
  const app = existsSync(gradle) ? readFileSync(gradle, 'utf8').match(/^\s*applicationId\s*=\s*"([^"]+)"/m)?.[1] : null;
  if (id !== app) problems.push(`README.md: the link to Google Play is for "${id}", and android/app/build.gradle.kts says "${app}"`);
  return url;
}

/** The text about to be published must not be ahead of the latest release, whose version and files the home offers: a
 * text of 1.4.0 published minutes before its release offered 1.3.0. Two signs of it: the checkout's version, and what
 * CHANGELOG.md holds under [Unreleased], which the README describes too (PUBLISH_UNRELEASED=true lets that go). */
function checkReleased(tag) {
  const numbers = (v) => v.replace(/^v/, '').split('.').map((n) => parseInt(n, 10));
  const version = readFileSync(join(ROOT, 'Cargo.toml'), 'utf8').match(/^\[package\][\s\S]*?^version\s*=\s*"([^"]+)"/m)?.[1];
  const [mine, latest] = [numbers(version ?? '0.0.0'), numbers(tag)];
  const differs = mine.findIndex((n, i) => n !== latest[i]);
  if (differs >= 0 && mine[differs] > latest[differs]) {
    problems.push(`the text is version ${version}'s, and the latest release is ${tag}: publish once v${version} is released`);
    return;
  }
  const changelog = source('CHANGELOG.md');
  const unreleased = changelog && section(changelog, '[Unreleased]');
  const holds = unreleased && changelog.doc.slice(unreleased.from + 1, unreleased.to).some((l) => l.line.trim());
  if (holds && process.env.PUBLISH_UNRELEASED !== 'true') {
    problems.push(
      `CHANGELOG.md has changes under [Unreleased], which ${tag} doesn't have: publish the ref ${tag}, or tick "unreleased" (PUBLISH_UNRELEASED=true) if the text can go before them`,
    );
  }
}

/**
 * The window's file for a system among file names: on macOS the disk image (ApduStudio.app) when there is one, else
 * the archive, as the releases before it had; null when there is neither.
 */
function windowFile(names, system) {
  const of = (extensions) => names.find((f) => new RegExp(`^ApduStudio-${system}-[a-z0-9]+\\.(?:${extensions})$`).test(f));
  return (system === 'macos' ? of('dmg') : undefined) ?? of('zip|tar\\.gz|exe') ?? null;
}

/** The home's data from a release: its version, its date, and the window's file for each system among its files. */
function releaseData({ tag, date, files }) {
  const version = tag.replace(/^v/, '');
  const downloads = ['windows', 'macos', 'linux'].map((system) => {
    const file = windowFile(files, system);
    if (!file) problems.push(`release ${tag}: no window's file for ${system}`);
    return {
      system,
      file,
      url: file ? `${REPO}/releases/download/${tag}/${file}` : `${REPO}/releases/tag/${tag}`,
    };
  });
  return { version, released: date, ref: REF, repo: REPO, downloads, googlePlay: googlePlay() };
}
