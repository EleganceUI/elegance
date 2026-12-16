// Loads a page that `cargo xtask web` made, cold and then warm, in headless Chromium with the network and the CPU
// slowed down, and prints when things happened: the marks of the page, the zones of work of the first frame
// (layout, paint, pipelines, glyph fields, present), and what came over the wire.
//
//   node tools/web-perf/perf.mjs <folder> [--webgl] [--cpu 4] [--kbps 1600] [--rtt 150] [--scheme light|dark]
//
// `--webgl` runs a browser that has no WebGPU adapter (the page then loads the WebGL build). The folder is served
// with gzip and long cache headers, as a host would. Needs Node 22 or later and a `chromium` on the PATH; the
// adapter is SwiftShader, so the numbers are relative ones: they compare a change with the one before it, they
// are not a phone.
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { readFileSync, mkdtempSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, extname } from 'node:path';
import { gzipSync } from 'node:zlib';

const [dir, ...rest] = process.argv.slice(2);
if (!dir) { console.error('usage: node perf.mjs <folder> [--webgl] [--cpu N] [--kbps N] [--rtt MS] [--scheme light|dark]'); process.exit(2); }
const option = (name, fallback) => { const i = rest.indexOf(name); return i < 0 ? fallback : rest[i + 1]; };
const webgl = rest.includes('--webgl');
const cpu = Number(option('--cpu', 4));
const kbps = Number(option('--kbps', 1600));
const rtt = Number(option('--rtt', 150));
const scheme = option('--scheme', null);
const types = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm', '.ttf': 'font/ttf', '.json': 'application/json' };

let requests = [];
const server = createServer((req, res) => {
  const path = join(dir, req.url.split('?')[0].replace(/^\/$/, '/index.html'));
  if (!existsSync(path)) { res.writeHead(404); res.end(); return; }
  const body = gzipSync(readFileSync(path), { level: 6 });
  const page = path.endsWith('index.html');
  res.writeHead(200, {
    'content-type': types[extname(path)] ?? 'application/octet-stream',
    'content-encoding': 'gzip',
    'cache-control': page ? 'no-cache' : 'public, max-age=31536000, immutable',
    etag: `"${body.length}"`,
  });
  requests.push(`${req.url} ${Math.round(body.length / 1024)} KB`);
  res.end(body);
});
await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
const url = `http://127.0.0.1:${server.address().port}/`;

const port = 9300 + Math.floor(Math.random() * 600);
const home = mkdtempSync(tmpdir() + '/elg-home-');
const flags = ['--headless=new', '--disable-crash-reporter', '--no-sandbox', '--disable-gpu-sandbox', '--enable-unsafe-swiftshader', '--use-angle=swiftshader', '--window-size=390,800'];
if (!webgl) flags.push('--enable-unsafe-webgpu', '--use-webgpu-adapter=swiftshader', '--enable-features=Vulkan');
const chrome = spawn('chromium', [`--crash-dumps-dir=${home}/dumps`, ...flags, `--remote-debugging-port=${port}`, `--user-data-dir=${mkdtempSync(tmpdir() + '/elg-chrome-')}`, 'about:blank'], {
  stdio: 'ignore',
  env: { ...process.env, HOME: home, XDG_CONFIG_HOME: home + '/c', XDG_CACHE_HOME: home + '/k', VK_ICD_FILENAMES: '/usr/lib/chromium/vk_swiftshader_icd.json' },
});
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
let target;
for (let i = 0; i < 50 && !target; i++) {
  try { target = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((t) => t.type === 'page'); } catch {}
  await sleep(200);
}
const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((resolve) => (ws.onopen = resolve));
let id = 0;
const waiting = new Map();
ws.onmessage = (event) => { const m = JSON.parse(event.data); if (m.id && waiting.has(m.id)) { waiting.get(m.id)(m); waiting.delete(m.id); } };
const send = (method, params = {}) => new Promise((resolve) => { const i = ++id; waiting.set(i, resolve); ws.send(JSON.stringify({ id: i, method, params })); });
const evaluate = async (expression) => (await send('Runtime.evaluate', { expression, awaitPromise: true })).result?.result?.value;

await send('Runtime.enable'); await send('Page.enable'); await send('Network.enable');
await send('Emulation.setCPUThrottlingRate', { rate: cpu });
await send('Network.emulateNetworkConditions', { offline: false, latency: rtt, downloadThroughput: (kbps * 1024) / 8, uploadThroughput: (kbps * 1024) / 8 });
if (scheme) await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: scheme }] });
await send('Page.addScriptToEvaluateOnNewDocument', { source: 'window.__t = {}; setInterval(() => { const v = document.documentElement && document.documentElement.dataset.elegance; if (v && !window.__t[v]) window.__t[v] = performance.now(); }, 5);' });

for (const round of ['cold', 'warm']) {
  requests = [];
  await send('Page.navigate', { url });
  let state;
  for (let i = 0; i < 900 && !(state = await evaluate('document.documentElement.dataset.elegance')); i++) await sleep(100);
  await sleep(800);
  const report = JSON.parse(await evaluate(`JSON.stringify({
    state: document.documentElement.dataset.elegance,
    ready: Math.round(window.__t.ready ?? window.__t.failed ?? -1),
    marks: performance.getEntriesByType('mark').map((m) => [m.name.replace('elegance:', ''), Math.round(m.startTime)]),
    zones: (window.elegance_zones || []).map(([name, start, end]) => [name, Math.round(start), Math.round(end - start)]),
    title: document.title,
  })`));
  console.log(`\n== ${round}: ${report.state}, first frame at ${report.ready} ms, title "${report.title}"`);
  console.log('marks:', report.marks.map(([name, at]) => `${name} ${at}`).join(' | '));
  console.log('zones (start, duration ms):');
  for (const [name, start, duration] of report.zones) console.log(`  ${String(start).padStart(6)}  ${String(duration).padStart(5)}  ${name}`);
  console.log(`requests: ${requests.length ? requests.join(', ') : 'none but the page (cached)'}`);
}

ws.close(); chrome.kill(); server.close(); process.exit(0);
