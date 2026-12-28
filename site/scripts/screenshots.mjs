// Makes the site's screenshots (public/screens/), in both themes, with the demo reader, the picture a shared link
// shows (public/og.jpg), and the run of examples/first-steps.apdu the home shows (src/data/first-steps-run.txt), as
// apdustudio-cli prints it. Never a window without --demo, which would take the agents' calls. The window and its
// exchanges show that run, which passes: apdustudio-cli runs it first. The Script panel shows examples/demo.apdu,
// whose failures show how a run names a difference. The approval and the pairing's code are the window's own samples
// (--show approval, --show pairing), sent nowhere and scanned by no phone; Card info is the demo phone's (--show
// card-info). The window's settings are a scratch folder's, new for each picture (the window keeps the reader it was
// on), so the person's stay untouched and the pictures show no path of theirs. On Windows the mouse pointer is first put in the screen's corner, so that no tooltip shows in a picture:
// leave the mouse alone while it runs. Run it again when the window changes, before a release, and look at each
// picture:
//
//   npm run screenshots -- [--exe PATH] [--repo DIR] [--android DIR]
//   npm run screenshots -- --og
//
// --exe   the window's program (default: ../target/debug/ApduStudio, as `cargo build` makes it); apdustudio-cli is
//         looked for beside it
// --repo  the checkout whose examples and icon it uses (default: this one)
// --android  the folder of the Android app's screens, as its tests draw them with made-up values
//         (android/app/build/screenshots, from its ScreensTest): the site's pictures of the app are made from them. Without
//         it, those pictures stay as they are.
// --og    only the shared link's picture, for a change of its words: from the window's picture already here, opening none

import { execFile, spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import sharp from 'sharp';

const SITE_DIR = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const OUT = join(SITE_DIR, 'public/screens');
const exeName = process.platform === 'win32' ? 'ApduStudio.exe' : 'ApduStudio';

const args = process.argv.slice(2);
const option = (name, fallback) => {
  const i = args.indexOf(name);
  return i >= 0 && args[i + 1] ? resolve(args[i + 1]) : fallback;
};
const exe = option('--exe', resolve(SITE_DIR, '..', 'target/debug', exeName));
const cli = join(dirname(exe), process.platform === 'win32' ? 'apdustudio-cli.exe' : 'apdustudio-cli');
const repo = option('--repo', resolve(SITE_DIR, '..'));
const android = option('--android', null);
const ogOnly = args.includes('--og');
// The home's run, the repository's example that passes on the demo card
const FIRST_STEPS = join(repo, 'examples/first-steps.apdu');
if (!existsSync(FIRST_STEPS)) {
  console.error(`No ${FIRST_STEPS}: give --repo a checkout that has it`);
  process.exit(1);
}
for (const program of ogOnly ? [] : [exe, cli]) {
  if (!existsSync(program)) {
    console.error(`No program at ${program}: build it (cargo build) or give --exe`);
    process.exit(1);
  }
}

// The scratch settings: where the log would go reads as an ordinary install (ApduStudio keeps it in the settings)
const scratch = mkdtempSync(join(tmpdir(), 'apdustudio-shots-'));
const logFile = process.platform === 'win32' ? "'C:\\Tools\\ApduStudio\\ApduStudio.log'" : "'/opt/apdustudio/ApduStudio.log'";

/** The environment of one program, with settings of its own in `scratch`: its settings' folder, and the one where
 * ApduStudio keeps its key for the phones (a demo makes none). */
function settingsFor(name) {
  const home = join(scratch, name);
  const settingsDir = {
    win32: join(home, 'ApduStudio'),
    darwin: join(home, 'Library/Application Support/ApduStudio'),
  }[process.platform] ?? join(home, 'apdu-studio');
  mkdirSync(settingsDir, { recursive: true });
  writeFileSync(join(settingsDir, 'ApduStudio.toml'), `version = 1\nlog_file = ${logFile}\n`);
  return { ...process.env, APPDATA: home, LOCALAPPDATA: home, XDG_CONFIG_HOME: home, XDG_DATA_HOME: home, HOME: home };
}

/** The home's run, as a terminal shows it: it must pass, since the pictures show it too. Run from the script's folder,
 * so the report names the file and no path. */
function recordFirstRun() {
  const run = spawnSync(cli, ['run', basename(FIRST_STEPS), '--demo'], {
    cwd: dirname(FIRST_STEPS),
    env: settingsFor('run'),
    timeout: 60_000,
    encoding: 'utf8',
  });
  if (run.status !== 0) {
    throw new Error(`${FIRST_STEPS} doesn't pass on the demo card (exit ${run.status}):\n${run.stdout ?? ''}${run.stderr ?? ''}`);
  }
  const file = join(SITE_DIR, 'src/data/first-steps-run.txt');
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, `${run.stdout.replace(/\r\n/g, '\n').trimEnd()}\n`);
  console.log('  src/data/first-steps-run.txt');
}

// A pointer over the window would show a tooltip in the picture
if (process.platform === 'win32') {
  const park = `Add-Type -Name P -Namespace W -MemberDefinition '[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);'; [W.P]::SetCursorPos(0, 0) | Out-Null`;
  spawnSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', park], { timeout: 30_000 });
}

/** One capture: the window opens, does what the options say, saves itself and closes. A script is given by a path
 * from `cwd`, which its exchanges show: no folder of the person's. */
async function capture(name, options, cwd = repo) {
  const file = join(scratch, `${name}.png`);
  const failed = await promisify(execFile)(exe, ['--demo', ...options, '--screenshot', file], {
    cwd,
    env: settingsFor(name),
    timeout: 60_000,
  }).then(() => null, (error) => error);
  if (!existsSync(file)) throw new Error(`${name}: no screenshot (${failed?.message ?? 'exit 0'})`);
  return file;
}

// The parts of the window the pages show, in fractions of its size (1180 x 720 points): change them with the layout
const CROPS = {
  script: { left: 0, top: 0.094, width: 0.406, height: 0.77 },
  help: { left: 0.0136, top: 0.0222, width: 0.6605, height: 0.8325 },
  // The dialog and a margin of the window around it; the window's foot, with the log's folder, stays out
  approval: { left: 0.228, top: 0.352, width: 0.544, height: 0.298 },
  pairing: { left: 0.228, top: 0.178, width: 0.544, height: 0.645 },
  // The exchanges and the detail
  cardInfo: { left: 0.4065, top: 0.094, width: 0.5935, height: 0.77 },
};

// The Android app's screens the site shows: the name its tests give each, and the site's
const ANDROID = { live: 'android-live', 'nfc-v-card': 'android-storage-card' };

async function save(png, name, crop) {
  let image = sharp(png);
  if (crop) {
    const { width, height } = await image.metadata();
    image = image.extract({
      left: Math.round(crop.left * width),
      top: Math.round(crop.top * height),
      width: Math.round(crop.width * width),
      height: Math.round(crop.height * height),
    });
  }
  const file = join(OUT, `${name}.webp`);
  const info = await image.webp({ quality: 90, effort: 6, smartSubsample: true }).toFile(file);
  console.log(`  ${name}.webp  ${info.width} x ${info.height}, ${Math.round(info.size / 1024)} KB`);
}

/** The Android app's screens, at twice the width a page gives them. */
async function saveAndroid(folder) {
  for (const [screen, name] of Object.entries(ANDROID)) {
    for (const theme of ['light', 'dark']) {
      const png = join(folder, `${screen}-${theme}.png`);
      if (!existsSync(png)) throw new Error(`No ${png}: run the app's ScreensTest (android/README.md)`);
      await save(await sharp(png).resize({ width: 720 }).png().toBuffer(), `${name}-${theme}`);
    }
  }
}

/** The picture of a shared link, 1200 x 630: on the site's petrol, what ApduStudio is, and its window as it is. The
    text is drawn with the repository's Ubuntu fonts, the site's, whatever this machine has. */
async function socialPreview(windowPng) {
  const [W, H] = [1200, 630];
  const write = async (text, { medium = false, size, color, spacing = 0, top, left }) => {
    const fontfile = join(repo, medium ? 'android/app/src/main/res/font/ubuntu_medium.ttf' : 'assets/fonts/Ubuntu-Regular.ttf');
    const font = `${medium ? 'Ubuntu Medium' : 'Ubuntu'} ${size}`;
    const drawn = { text: `<span foreground="${color}">${text}</span>`, font, fontfile, spacing, rgba: true, dpi: 72 };
    return { input: await sharp({ text: drawn }).png().toBuffer(), top, left };
  };
  const text = await Promise.all([
    write('ApduStudio', { medium: true, size: 38, color: '#ffffff', top: 91, left: 126 }),
    write('A smart tool\nfor smart cards', { medium: true, size: 56, color: '#ffffff', spacing: 6, top: 206, left: 64 }),
    write('Read every answer decoded;\nrun scripts that check each one.', { size: 26, color: '#dbe7e6', spacing: 9, top: 366, left: 64 }),
    write('Windows · Linux · macOS · Apache 2.0', { size: 22, color: '#f7c566', top: 532, left: 64 }),
  ]);
  const icon = await sharp(readFileSync(join(repo, 'assets/icon.svg'))).resize(48, 48).png().toBuffer();

  // The window, whole, in a thin border, on the right
  const shotWidth = 560;
  const shot = await sharp(windowPng).resize({ width: shotWidth - 2 }).png().toBuffer();
  const { height: shotHeight } = await sharp(shot).metadata();
  const framed = await sharp({ create: { width: shotWidth, height: shotHeight + 2, channels: 3, background: '#345b68' } })
    .composite([{ input: shot, top: 1, left: 1 }])
    .png()
    .toBuffer();
  const left = W - shotWidth - 48;
  const top = Math.round((H - shotHeight - 2) / 2);

  const file = join(SITE_DIR, 'public/og.jpg');
  const info = await sharp({ create: { width: W, height: H, channels: 3, background: '#12343f' } })
    .composite([...text, { input: icon, top: 82, left: 64 }, { input: framed, top, left }])
    .jpeg({ quality: 90, mozjpeg: true })
    .toFile(file);
  console.log(`  og.jpg  ${info.width} x ${info.height}, ${Math.round(info.size / 1024)} KB`);
}

/** The pictures of one theme, one after the other. */
async function captureTheme(theme) {
  const window = await capture(`window-${theme}`, [basename(FIRST_STEPS), '--theme', theme], dirname(FIRST_STEPS));
  await save(window, `window-${theme}`);
  if (theme === 'dark') await socialPreview(window);
  const demo = await capture(`demo-${theme}`, [join('examples', 'demo.apdu'), '--theme', theme]);
  await save(demo, `script-${theme}`, CROPS.script);
  const help = await capture(`help-${theme}`, ['--show', 'help', '--theme', theme]);
  await save(help, `help-${theme}`, CROPS.help);
  const approval = await capture(`approval-${theme}`, ['--show', 'approval', '--theme', theme]);
  await save(approval, `approval-${theme}`, CROPS.approval);
  const pairing = await capture(`pairing-${theme}`, ['--show', 'pairing', '--theme', theme]);
  await save(pairing, `pairing-${theme}`, CROPS.pairing);
  const cardInfo = await capture(`card-info-${theme}`, ['--show', 'card-info', '--theme', theme]);
  await save(cardInfo, `card-info-${theme}`, CROPS.cardInfo);
}

mkdirSync(OUT, { recursive: true });
try {
  if (ogOnly) {
    await socialPreview(readFileSync(join(OUT, 'window-dark.webp')));
  } else {
    recordFirstRun();
    // Both themes at once, two windows at a time; each ends before the scratch folder goes
    const themes = await Promise.allSettled(['light', 'dark'].map(captureTheme));
    const failed = themes.find((t) => t.status === 'rejected');
    if (failed) throw failed.reason;
    if (android) await saveAndroid(android);
  }
} finally {
  rmSync(scratch, { recursive: true, force: true });
}
