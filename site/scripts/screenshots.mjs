// Makes the site's screenshots (public/screens/), in both themes, with the demo reader, the picture a shared link
// shows (public/og.jpg), and the agent's calls the home shows (src/data/agent-session.json), recorded on the demo card
// through `apdustudio-cli mcp --demo`, which never goes through a window. Never a window without --demo, which would
// take the agents' calls. The window and its
// exchanges show a run that passes: scripts/first-steps.apdu, which the home shows too, checked first with
// apdustudio-cli. The Script panel shows examples/demo.apdu, whose failures show how a run names a difference. The
// approval is the window's own sample (--show approval): the agent's VERIFY of the recorded session, sent nowhere.
// The window's settings are a scratch folder's, so the person's stay untouched and the pictures show no path of
// theirs. On Windows the mouse pointer is first put in the screen's corner, so that no tooltip shows in a picture:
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
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import sharp from 'sharp';

const SITE_DIR = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const OUT = join(SITE_DIR, 'public/screens');
const FIRST_STEPS = join(SITE_DIR, 'scripts/first-steps.apdu');
const exeName = process.platform === 'win32' ? 'ApduStudio.exe' : 'ApduStudio';

const args = process.argv.slice(2);
const option = (name, fallback) => {
  const i = args.indexOf(name);
  return i >= 0 && args[i + 1] ? resolve(args[i + 1]) : fallback;
};
const exe = option('--exe', resolve(SITE_DIR, '..', 'target/debug', exeName));
const cli = join(dirname(exe), process.platform === 'win32' ? 'apdustudio-cli.exe' : 'apdustudio-cli');
const repo = option('--repo', resolve(SITE_DIR, '..'));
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

// The home's run must pass: the pictures would show a failure
const check = spawnSync(cli, ['run', FIRST_STEPS, '--demo'], { cwd: repo, env, timeout: 60_000, encoding: 'utf8' });
if (check.status !== 0) {
  console.error(`${FIRST_STEPS} doesn't pass on the demo card (exit ${check.status}):\n${check.stdout ?? ''}${check.stderr ?? ''}`);
  rmSync(scratch, { recursive: true, force: true });
  process.exit(1);
}

// A pointer over the window would show a tooltip in the picture
if (process.platform === 'win32') {
  const park = `Add-Type -Name P -Namespace W -MemberDefinition '[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);'; [W.P]::SetCursorPos(0, 0) | Out-Null`;
  spawnSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', park], { timeout: 30_000 });
}

/** One capture: the window opens, does what the options say, saves itself and closes. */
function capture(name, options) {
  const file = join(scratch, `${name}.png`);
  const run = spawnSync(exe, ['--demo', ...options, '--screenshot', file], { cwd: repo, env, timeout: 60_000 });
  if (!existsSync(file)) throw new Error(`${name}: no screenshot (${run.error?.message ?? `exit ${run.status}`})`);
  return file;
}

// The parts of the window the pages show, in fractions of its size (1180 x 720 points): change them with the layout
const CROPS = {
  script: { left: 0, top: 0.094, width: 0.406, height: 0.77 },
  exchanges: { left: 0.408, top: 0.094, width: 0.592, height: 0.77 },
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

/** The picture of a shared link, 1200 x 630: the home's words on the icon's slate, the window beside them. */
async function socialPreview(windowPng) {
  const [W, H] = [1200, 630];
  const font = "'Segoe UI', 'Inter', 'Helvetica Neue', Arial, sans-serif";
  const background = Buffer.from(`<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}">
    <defs>
      <linearGradient id="bg" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#0f172a"/><stop offset="1" stop-color="#0b1120"/></linearGradient>
      <radialGradient id="glow" cx="0.78" cy="0.2" r="0.6"><stop offset="0" stop-color="#f59e0b" stop-opacity="0.28"/><stop offset="1" stop-color="#f59e0b" stop-opacity="0"/></radialGradient>
      <pattern id="dots" width="22" height="22" patternUnits="userSpaceOnUse"><circle cx="2" cy="2" r="1.2" fill="#94a3b8" fill-opacity="0.12"/></pattern>
    </defs>
    <rect width="${W}" height="${H}" fill="url(#bg)"/>
    <rect width="${W}" height="${H}" fill="url(#dots)"/>
    <rect width="${W}" height="${H}" fill="url(#glow)"/>
    <text x="134" y="122" font-family="${font}" font-size="40" font-weight="700" fill="#e2e8f0">ApduStudio</text>
    <text x="64" y="250" font-family="${font}" font-size="62" font-weight="800" fill="#f8fafc">Every APDU,</text>
    <text x="64" y="326" font-family="${font}" font-size="62" font-weight="800" fill="#f59e0b">checked and</text>
    <text x="64" y="402" font-family="${font}" font-size="62" font-weight="800" fill="#f59e0b">decoded.</text>
    <text x="64" y="486" font-family="${font}" font-size="25" fill="#cbd5e1">Smart cards through PC/SC: a window,</text>
    <text x="64" y="522" font-family="${font}" font-size="25" fill="#cbd5e1">a command line and agents.</text>
    <text x="64" y="580" font-family="${font}" font-size="21" fill="#94a3b8">Windows · Linux · macOS · Apache 2.0</text>
  </svg>`);
  const icon = await sharp(readFileSync(join(repo, 'assets/icon.svg'))).resize(54, 54).png().toBuffer();

  // The window, framed with a title bar, running off the picture's right and bottom edges
  const shotWidth = 700;
  const shot = await sharp(windowPng).resize({ width: shotWidth }).png().toBuffer();
  const { height: shotHeight } = await sharp(shot).metadata();
  const bar = 30;
  const frameHeight = shotHeight + bar;
  const frameSvg = Buffer.from(`<svg xmlns="http://www.w3.org/2000/svg" width="${shotWidth}" height="${frameHeight}">
    <rect width="${shotWidth}" height="${bar}" fill="#1e293b"/>
    <circle cx="${shotWidth - 60}" cy="15" r="5" fill="#64748b"/><circle cx="${shotWidth - 40}" cy="15" r="5" fill="#64748b"/><circle cx="${shotWidth - 20}" cy="15" r="5" fill="#64748b"/>
    <text x="16" y="20" font-family="${font}" font-size="13" fill="#cbd5e1">ApduStudio (demo: simulated reader)</text>
  </svg>`);
  const rounded = Buffer.from(`<svg xmlns="http://www.w3.org/2000/svg" width="${shotWidth}" height="${frameHeight}"><rect width="${shotWidth}" height="${frameHeight}" rx="12" fill="#fff"/></svg>`);
  const outline = Buffer.from(`<svg xmlns="http://www.w3.org/2000/svg" width="${shotWidth}" height="${frameHeight}"><rect x="0.5" y="0.5" width="${shotWidth - 1}" height="${frameHeight - 1}" rx="12" fill="none" stroke="#f59e0b" stroke-opacity="0.45"/></svg>`);
  const frame = await sharp(frameSvg)
    .composite([{ input: shot, top: bar, left: 0 }, { input: rounded, blend: 'dest-in' }, { input: outline }])
    .png()
    .toBuffer();
  const [left, top] = [570, 150];
  const visible = await sharp(frame)
    .extract({ left: 0, top: 0, width: Math.min(shotWidth, W - left), height: Math.min(frameHeight, H - top) })
    .toBuffer();

  const file = join(SITE_DIR, 'public/og.jpg');
  const info = await sharp(background)
    .composite([{ input: icon, top: 80, left: 64 }, { input: visible, top, left }])
    .jpeg({ quality: 90, mozjpeg: true })
    .toFile(file);
  console.log(`  og.jpg  ${info.width} x ${info.height}, ${Math.round(info.size / 1024)} KB`);
}

// What an agent sees, call by call: the readers, a connection, a SELECT that goes at once, and a VERIFY that waits for
// the person (refused here, with no window to ask in)
const AGENT_CALLS = [
  ['readers', {}],
  ['connect', {}],
  ['send', { command: '00 A4 04 00 07 A0 00 00 00 04 10 10 00' }],
  ['send', { command: '00 20 00 80 04 31 32 33 34' }],
];

function recordAgentSession() {
  const messages = [
    { jsonrpc: '2.0', id: 0, method: 'initialize', params: { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'apdustudio-site', version: '1' } } },
    { jsonrpc: '2.0', method: 'notifications/initialized' },
    ...AGENT_CALLS.map(([name, args], i) => ({ jsonrpc: '2.0', id: i + 1, method: 'tools/call', params: { name, arguments: args } })),
  ];
  const input = `${messages.map((m) => JSON.stringify(m)).join('\n')}\n`;
  const run = spawnSync(cli, ['mcp', '--demo'], { cwd: repo, env, input, timeout: 60_000, encoding: 'utf8' });
  const replies = new Map(
    (run.stdout ?? '').split('\n').filter((line) => line.trim()).map((line) => JSON.parse(line)).map((m) => [m.id, m]),
  );
  const calls = AGENT_CALLS.map(([tool, args], i) => {
    const result = replies.get(i + 1)?.result;
    if (!result) throw new Error(`mcp: no answer to ${tool} (exit ${run.status}): ${run.stderr}`);
    return { tool, args, error: result.isError === true, text: result.content.map((c) => c.text).join('\n') };
  });
  // The home says the SELECT goes and the VERIFY doesn't: stop if the server says otherwise
  if (calls[2].error || !calls[3].error) throw new Error('mcp: the SELECT should go and the VERIFY wait: look at the server');
  const file = join(SITE_DIR, 'src/data/agent-session.json');
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, `${JSON.stringify({ server: replies.get(0)?.result?.serverInfo, calls }, null, 2)}\n`);
  console.log(`  src/data/agent-session.json  ${calls.length} calls`);
}

mkdirSync(OUT, { recursive: true });
try {
  recordAgentSession();
  for (const theme of ['light', 'dark']) {
    const window = capture(`window-${theme}`, [FIRST_STEPS, '--theme', theme]);
    await save(window, `window-${theme}`);
    await save(window, `exchanges-${theme}`, CROPS.exchanges);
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
