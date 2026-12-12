// Makes the site's screenshots (public/screens/), in both themes, with the demo reader, the picture a shared link
// shows (public/og.jpg), and the run of examples/first-steps.apdu the home shows (src/data/first-steps-run.txt), as
// apdustudio-cli prints it. Never a window without --demo, which would take the agents' calls. The window and its
// exchanges show that run, which passes: apdustudio-cli runs it first. The Script panel shows examples/demo.apdu,
// whose failures show how a run names a difference. The approval is the window's own sample (--show approval), sent
// nowhere. The window's settings are a scratch folder's, so the person's stay untouched and the pictures show no path
// of theirs. On Windows the mouse pointer is first put in the screen's corner, so that no tooltip shows in a picture:
// leave the mouse alone while it runs. Run it again when the window changes, before a release, and look at each
// picture:
//
//   npm run screenshots -- [--exe PATH] [--repo DIR]
//
// --exe   the window's program (default: ../target/debug/ApduStudio, as `cargo build` makes it); apdustudio-cli is
//         looked for beside it
// --repo  the checkout whose examples and icon it uses (default: this one)

import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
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
// The home's run, the repository's example that passes on the demo card
const FIRST_STEPS = join(repo, 'examples/first-steps.apdu');
if (!existsSync(FIRST_STEPS)) {
  console.error(`No ${FIRST_STEPS}: give --repo a checkout that has it`);
  process.exit(1);
}
for (const program of [exe, cli]) {
  if (!existsSync(program)) {
    console.error(`No program at ${program}: build it (cargo build) or give --exe`);
    process.exit(1);
  }
}

// The scratch settings: where the log would go reads as an ordinary install (ApduStudio keeps it in the settings)
const scratch = mkdtempSync(join(tmpdir(), 'apdustudio-shots-'));
const env = { ...process.env, APPDATA: scratch, XDG_CONFIG_HOME: scratch, HOME: scratch };
const settingsDir = {
  win32: join(scratch, 'ApduStudio'),
  darwin: join(scratch, 'Library/Application Support/ApduStudio'),
}[process.platform] ?? join(scratch, 'apdu-studio');
const logFile = process.platform === 'win32' ? "'C:\\Tools\\ApduStudio\\ApduStudio.log'" : "'/opt/apdustudio/ApduStudio.log'";
mkdirSync(settingsDir, { recursive: true });
writeFileSync(join(settingsDir, 'ApduStudio.toml'), `version = 1\nlog_file = ${logFile}\n`);

/** The home's run, as a terminal shows it: it must pass, since the pictures show it too. Run from the script's folder,
 * so the report names the file and no path. */
function recordFirstRun() {
  const run = spawnSync(cli, ['run', basename(FIRST_STEPS), '--demo'], {
    cwd: dirname(FIRST_STEPS),
    env,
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
function capture(name, options, cwd = repo) {
  const file = join(scratch, `${name}.png`);
  const run = spawnSync(exe, ['--demo', ...options, '--screenshot', file], { cwd, env, timeout: 60_000 });
  if (!existsSync(file)) throw new Error(`${name}: no screenshot (${run.error?.message ?? `exit ${run.status}`})`);
  return file;
}

// The parts of the window the pages show, in fractions of its size (1180 x 720 points): change them with the layout
const CROPS = {
  script: { left: 0, top: 0.094, width: 0.406, height: 0.77 },
  help: { left: 0.0136, top: 0.0222, width: 0.6605, height: 0.7492 },
  // The dialog and a margin of the window around it; the window's foot, with the log's folder, stays out
  approval: { left: 0.228, top: 0.352, width: 0.544, height: 0.298 },
};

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

/** The picture of a shared link, 1200 x 630: on the icon's slate, what ApduStudio is, and its window as it is. */
async function socialPreview(windowPng) {
  const [W, H] = [1200, 630];
  const font = "'Segoe UI', 'Inter', 'Helvetica Neue', Arial, sans-serif";
  const text = Buffer.from(`<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}">
    <rect width="${W}" height="${H}" fill="#0f172a"/>
    <text x="126" y="117" font-family="${font}" font-size="36" font-weight="700" fill="#f8fafc">ApduStudio</text>
    <text x="64" y="250" font-family="${font}" font-size="48" font-weight="700" fill="#f8fafc">Smart card testing</text>
    <text x="64" y="312" font-family="${font}" font-size="48" font-weight="700" fill="#f8fafc">over PC/SC</text>
    <text x="64" y="392" font-family="${font}" font-size="24" fill="#cbd5e1">Send APDUs and read the answers decoded;</text>
    <text x="64" y="428" font-family="${font}" font-size="24" fill="#cbd5e1">run scripts that check them.</text>
    <text x="64" y="560" font-family="${font}" font-size="21" fill="#94a3b8">Windows · Linux · macOS · Apache 2.0</text>
  </svg>`);
  const icon = await sharp(readFileSync(join(repo, 'assets/icon.svg'))).resize(48, 48).png().toBuffer();

  // The window, whole, in a thin border, on the right
  const shotWidth = 560;
  const shot = await sharp(windowPng).resize({ width: shotWidth - 2 }).png().toBuffer();
  const { height: shotHeight } = await sharp(shot).metadata();
  const framed = await sharp({ create: { width: shotWidth, height: shotHeight + 2, channels: 3, background: '#334155' } })
    .composite([{ input: shot, top: 1, left: 1 }])
    .png()
    .toBuffer();
  const left = W - shotWidth - 48;
  const top = Math.round((H - shotHeight - 2) / 2);

  const file = join(SITE_DIR, 'public/og.jpg');
  const info = await sharp(text)
    .composite([{ input: icon, top: 82, left: 64 }, { input: framed, top, left }])
    .jpeg({ quality: 90, mozjpeg: true })
    .toFile(file);
  console.log(`  og.jpg  ${info.width} x ${info.height}, ${Math.round(info.size / 1024)} KB`);
}

mkdirSync(OUT, { recursive: true });
try {
  recordFirstRun();
  for (const theme of ['light', 'dark']) {
    const window = capture(`window-${theme}`, [basename(FIRST_STEPS), '--theme', theme], dirname(FIRST_STEPS));
    await save(window, `window-${theme}`);
    if (theme === 'dark') await socialPreview(window);
    const demo = capture(`demo-${theme}`, [join('examples', 'demo.apdu'), '--theme', theme]);
    await save(demo, `script-${theme}`, CROPS.script);
    const help = capture(`help-${theme}`, ['--show', 'help', '--theme', theme]);
    await save(help, `help-${theme}`, CROPS.help);
    const approval = capture(`approval-${theme}`, ['--show', 'approval', '--theme', theme]);
    await save(approval, `approval-${theme}`, CROPS.approval);
  }
} finally {
  rmSync(scratch, { recursive: true, force: true });
}
