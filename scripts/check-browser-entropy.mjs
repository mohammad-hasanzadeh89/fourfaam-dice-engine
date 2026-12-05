#!/usr/bin/env node
// Serve and execute the real browser smoke over loopback so global Web Crypto
// is available in Firefox's secure-context model. No browser data is uploaded.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { spawn, execFile } from 'node:child_process';
import { createServer } from 'node:http';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';

const execFileAsync = promisify(execFile);
const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(HERE, '..');
const JS = join(ROOT, 'crates/fourfaam-dice-engine-wasm/js');
const MAX_WASM_BYTES = 128 * 1024 * 1024;
const MAX_REPORT_BYTES = 1024 * 1024;
const WAIT_MS = 60_000;

function usage() {
  return 'usage: node scripts/check-browser-entropy.mjs --wasm PATH [--firefox PATH]';
}

function parseArgs(argv) {
  const parsed = new Map();
  for (let index = 0; index < argv.length; index += 1) {
    const key = argv[index];
    if (!['--wasm', '--firefox'].includes(key) || parsed.has(key)) {
      throw new Error(`${usage()}\nunknown or repeated option: ${key}`);
    }
    const value = argv[index + 1];
    if (!value || value.startsWith('--')) throw new Error(`${usage()}\nmissing value for ${key}`);
    parsed.set(key, value);
    index += 1;
  }
  if (!parsed.has('--wasm')) throw new Error(usage());
  return {
    wasmPath: resolve(parsed.get('--wasm')),
    firefox: parsed.get('--firefox') || process.env.FIREFOX_BIN || 'firefox',
  };
}

function send(response, status, contentType, body) {
  response.writeHead(status, {
    'content-type': contentType,
    'content-length': body.byteLength,
    'cache-control': 'no-store',
    'x-content-type-options': 'nosniff',
    'content-security-policy': "default-src 'none'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; connect-src 'self'; style-src 'self' 'unsafe-inline'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'",
    'referrer-policy': 'no-referrer',
  });
  response.end(body);
}

async function collectBody(request) {
  const chunks = [];
  let length = 0;
  for await (const chunk of request) {
    length += chunk.byteLength;
    if (length > MAX_REPORT_BYTES) throw new Error('browser entropy report exceeds the local byte limit');
    chunks.push(chunk);
  }
  return Buffer.concat(chunks, length);
}

function tail(stream) {
  let output = '';
  stream.setEncoding('utf8');
  stream.on('data', (chunk) => { output = (output + chunk).slice(-8192); });
  return () => output;
}

function waitUntil(promise, timeoutMs, label) {
  let timer;
  return Promise.race([
    promise,
    new Promise((_, reject) => {
      timer = setTimeout(() => reject(new Error(`${label} exceeded ${timeoutMs} ms`)), timeoutMs);
    }),
  ]).finally(() => clearTimeout(timer));
}

async function stopFirefox(child, closed) {
  if (!child || child.exitCode !== null || child.signalCode !== null) return;
  child.kill('SIGTERM');
  try {
    await waitUntil(closed, 2_000, 'Firefox shutdown');
  } catch {
    child.kill('SIGKILL');
    await waitUntil(closed, 2_000, 'Firefox forced shutdown');
  }
}

async function main() {
  const { wasmPath, firefox } = parseArgs(process.argv.slice(2));
  const [wasm, html, binding] = await Promise.all([
    readFile(wasmPath),
    readFile(join(JS, 'browser-smoke.html')),
    readFile(join(JS, 'index.mjs')),
  ]);
  assert.ok(wasm.byteLength > 0 && wasm.byteLength <= MAX_WASM_BYTES, 'WASM artifact is empty or oversized');
  const wasmSha256 = createHash('sha256').update(wasm).digest('hex');
  const firefoxResult = await execFileAsync(firefox, ['--version'], {
    timeout: 8_000,
    maxBuffer: 16 * 1024,
    encoding: 'utf8',
  });
  const firefoxVersion = (firefoxResult.stdout || firefoxResult.stderr).trim();
  assert.ok(firefoxVersion.length > 0, 'Firefox did not report a version');

  const profile = await mkdtemp(join(tmpdir(), 'fourfaam-browser-entropy-firefox-'));
  let server;
  let child;
  let childClosed = Promise.resolve();
  let reportReceived = false;
  let browserPayload;
  let browserUserAgent;
  let resolveReport;
  let rejectReport;
  const reportPromise = new Promise((resolvePromise, rejectPromise) => {
    resolveReport = resolvePromise;
    rejectReport = rejectPromise;
  });

  try {
    await writeFile(join(profile, 'user.js'), [
      'user_pref("toolkit.telemetry.enabled", false);',
      'user_pref("datareporting.healthreport.uploadEnabled", false);',
      'user_pref("app.update.enabled", false);',
      'user_pref("browser.shell.checkDefaultBrowser", false);',
      'user_pref("browser.startup.homepage_override.mstone", "ignore");',
      'user_pref("network.dns.disablePrefetch", true);',
      'user_pref("network.http.speculative-parallel-limit", 0);',
    ].join('\n'));

    server = createServer(async (request, response) => {
      try {
        const address = server.address();
        if (
          request.headers.host !== `127.0.0.1:${address.port}` ||
          request.url === undefined || request.url.includes('?') || request.url.includes('#')
        ) {
          send(response, 404, 'text/plain; charset=utf-8', Buffer.from('not found'));
          return;
        }
        if (request.method === 'GET') {
          const route = request.url === '/' || request.url === '/browser-smoke.html' ? 'html' : request.url;
          if (route === 'html') send(response, 200, 'text/html; charset=utf-8', html);
          else if (route === '/index.mjs') send(response, 200, 'text/javascript; charset=utf-8', binding);
          else if (route === '/artifact.wasm') send(response, 200, 'application/wasm', wasm);
          else send(response, 404, 'text/plain; charset=utf-8', Buffer.from('not found'));
          return;
        }
        if (request.method === 'POST' && request.url === '/report') {
          if (reportReceived || request.headers['content-type'] !== 'application/json') {
            send(response, 400, 'text/plain; charset=utf-8', Buffer.from('invalid report request'));
            return;
          }
          const bytes = await collectBody(request);
          browserPayload = JSON.parse(bytes.toString('utf8'));
          browserUserAgent = request.headers['user-agent'] || '';
          reportReceived = true;
          send(response, 200, 'application/json; charset=utf-8', Buffer.from('{"accepted":true}'));
          resolveReport(browserPayload);
          return;
        }
        send(response, 404, 'text/plain; charset=utf-8', Buffer.from('not found'));
      } catch (error) {
        if (!response.headersSent) send(response, 400, 'text/plain; charset=utf-8', Buffer.from('invalid local request'));
        if (!reportReceived) rejectReport(error);
      }
    });
    await new Promise((resolveListen, rejectListen) => {
      server.once('error', rejectListen);
      server.listen(0, '127.0.0.1', resolveListen);
    });
    const port = server.address().port;
    const url = `http://127.0.0.1:${port}/browser-smoke.html`;

    child = spawn(firefox, ['--headless', '--no-remote', '--new-instance', '--profile', profile, url], {
      stdio: ['ignore', 'pipe', 'pipe'],
      env: { ...process.env, MOZ_HEADLESS: '1' },
    });
    const stdout = tail(child.stdout);
    const stderr = tail(child.stderr);
    childClosed = new Promise((resolveClose) => child.once('close', (code, signal) => resolveClose({ code, signal })));
    child.once('error', rejectReport);
    childClosed.then(({ code, signal }) => {
      if (!reportReceived) rejectReport(new Error(`Firefox exited before posting a report (code=${code}, signal=${signal})`));
    });

    browserPayload = await waitUntil(reportPromise, WAIT_MS, 'loopback Firefox browser smoke');
    assert.equal(browserPayload.ok, true, `browser smoke failed: ${browserPayload.error || 'unspecified browser error'}`);
    assert.equal(browserPayload.abiVersion, 1, 'browser smoke instantiated the expected WASM ABI');
    assert.equal(browserPayload.entropyReplay, true, 'actual browser Web Crypto entropy did not replay');
    assert.match(browserUserAgent, /Firefox\//, 'report was not posted by Firefox');
    await stopFirefox(child, childClosed);
    const firefoxExit = await childClosed;

    process.stdout.write(`${JSON.stringify({
      status: 'passed',
      environment: {
        firefox: firefoxVersion,
        firefox_user_agent: browserUserAgent,
        platform: `${process.platform}-${process.arch}`,
      },
      artifact: { wasm_path: wasmPath, bytes: wasm.byteLength, sha256: wasmSha256 },
      browser_smoke: {
        source_html: join(JS, 'browser-smoke.html'),
        source_module: join(JS, 'index.mjs'),
        bound_address: '127.0.0.1',
        ephemeral_port: port,
        secure_loopback_origin: url,
        served_routes: ['/', '/browser-smoke.html', '/index.mjs', '/artifact.wasm', 'POST /report'],
        actual_web_crypto_entropy: true,
        entropy_replay: browserPayload.entropyReplay,
        timeout_ms: WAIT_MS,
        firefox_exit: { code: firefoxExit.code, signal: firefoxExit.signal },
        stdout_tail: stdout(),
        stderr_tail: stderr(),
      },
      report: browserPayload,
    }, null, 2)}\n`);
  } finally {
    if (child) await stopFirefox(child, childClosed).catch(() => {});
    if (server) await new Promise((resolveClose) => server.close(() => resolveClose()));
    await rm(profile, { recursive: true, force: true });
  }
}

main().catch((error) => {
  process.stderr.write(`${error instanceof Error ? error.stack : String(error)}\n`);
  process.exitCode = 1;
});
