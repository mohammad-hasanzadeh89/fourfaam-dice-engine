import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { spawn, execFile } from 'node:child_process';
import { createServer } from 'node:http';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { createFourFaamDiceEngine } from './index.mjs';
import { runProbabilityParity } from './probability-parity.mjs';

const execFileAsync = promisify(execFile);
const HERE = dirname(fileURLToPath(import.meta.url));
const MAX_MANIFEST_BYTES = 4 * 1024 * 1024;
const MAX_WASM_BYTES = 128 * 1024 * 1024;
const MAX_BROWSER_REPORT_BYTES = 2 * 1024 * 1024;
const BROWSER_WAIT_MS = 60_000;

function usage() {
  return 'usage: node probability-parity-node.mjs --wasm PATH --manifest PATH [--firefox PATH]';
}

function parseArgs(argv) {
  const parsed = {};
  for (let index = 0; index < argv.length; index += 1) {
    const key = argv[index];
    if (!['--wasm', '--manifest', '--firefox'].includes(key) || parsed[key]) {
      throw new Error(`${usage()}\nunknown or repeated option: ${key}`);
    }
    const value = argv[index + 1];
    if (!value || value.startsWith('--')) throw new Error(`${usage()}\nmissing value for ${key}`);
    parsed[key] = value;
    index += 1;
  }
  if (!parsed['--wasm'] || !parsed['--manifest']) throw new Error(usage());
  return {
    wasmPath: resolve(parsed['--wasm']),
    manifestPath: resolve(parsed['--manifest']),
    firefox: parsed['--firefox'] || process.env.FIREFOX_BIN || 'firefox',
  };
}

function stable(value) {
  if (Array.isArray(value)) return `[${value.map(stable).join(',')}]`;
  if (value !== null && typeof value === 'object') {
    return `{${Object.keys(value).sort().map((key) => `${JSON.stringify(key)}:${stable(value[key])}`).join(',')}}`;
  }
  return JSON.stringify(value);
}

function comparisonView(report) {
  return {
    runner_version: report.runner_version,
    fixture_version: report.fixture_version,
    fixture_case_count: report.fixture_case_count,
    cases: report.cases.map((entry) => {
      const comparable = { id: entry.id, op: entry.op, status: entry.status };
      if (Object.hasOwn(entry, 'expected_error_code')) comparable.expected_error_code = entry.expected_error_code;
      if (Object.hasOwn(entry, 'expected')) comparable.expected = entry.expected;
      if (Object.hasOwn(entry, 'actual')) comparable.actual = entry.actual;
      return comparable;
    }),
    oversized_response: report.oversized_response,
    oversized_response_recovery: report.oversized_response_recovery,
    legacy_deterministic_sentinel: report.legacy_deterministic_sentinel,
  };
}

function send(response, status, contentType, body, extraHeaders = {}) {
  response.writeHead(status, {
    'content-type': contentType,
    'content-length': body.byteLength,
    'cache-control': 'no-store',
    'x-content-type-options': 'nosniff',
    ...extraHeaders,
  });
  response.end(body);
}

async function collectBody(request, maximumBytes) {
  const chunks = [];
  let length = 0;
  for await (const chunk of request) {
    length += chunk.byteLength;
    if (length > maximumBytes) throw new Error('browser report exceeds the local byte limit');
    chunks.push(chunk);
  }
  return Buffer.concat(chunks, length);
}

function limitedCapture(stream) {
  let output = '';
  stream.setEncoding('utf8');
  stream.on('data', (chunk) => {
    output = (output + chunk).slice(-8_192);
  });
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
  const { wasmPath, manifestPath, firefox } = parseArgs(process.argv.slice(2));
  const [wasmBytes, manifestBytes, htmlBytes, bindingBytes, runnerBytes] = await Promise.all([
    readFile(wasmPath),
    readFile(manifestPath),
    readFile(join(HERE, 'probability-parity-browser.html')),
    readFile(join(HERE, 'index.mjs')),
    readFile(join(HERE, 'probability-parity.mjs')),
  ]);
  assert.ok(wasmBytes.byteLength > 0 && wasmBytes.byteLength <= MAX_WASM_BYTES, 'WASM artifact exceeds local size limit');
  assert.ok(manifestBytes.byteLength > 0 && manifestBytes.byteLength <= MAX_MANIFEST_BYTES, 'fixture manifest exceeds local size limit');
  const manifest = JSON.parse(manifestBytes.toString('utf8'));
  const wasmSha256 = createHash('sha256').update(wasmBytes).digest('hex');
  const module = await WebAssembly.compile(wasmBytes);
  assert.deepEqual(WebAssembly.Module.imports(module), [], 'release bare WASM must be import-free');
  assert.ok(WebAssembly.Module.exports(module).some(({ name }) => name === 'memory'), 'release WASM must export memory');

  const nodeEngine = await createFourFaamDiceEngine(module);
  const nodeReport = runProbabilityParity(nodeEngine, manifest);
  const firefoxVersionResult = await execFileAsync(firefox, ['--version'], {
    timeout: 8_000,
    maxBuffer: 16 * 1024,
    encoding: 'utf8',
  });
  const firefoxVersion = (firefoxVersionResult.stdout || firefoxVersionResult.stderr).trim();
  assert.ok(firefoxVersion.length > 0, 'Firefox did not report a version');

  const profile = await mkdtemp(join(tmpdir(), 'fourfaam-probability-parity-firefox-'));
  let server;
  let child;
  let childClosed = Promise.resolve();
  let browserPayload;
  let reportReceived = false;
  let resolveReport;
  let rejectReport;
  const reportPromise = new Promise((resolvePromise, rejectPromise) => {
    resolveReport = resolvePromise;
    rejectReport = rejectPromise;
  });
  const staticRoutes = new Map([
    ['/index.mjs', { contentType: 'text/javascript; charset=utf-8', body: bindingBytes }],
    ['/probability-parity.mjs', { contentType: 'text/javascript; charset=utf-8', body: runnerBytes }],
    ['/probability-parity-browser.html', { contentType: 'text/html; charset=utf-8', body: htmlBytes }],
    ['/manifest.json', { contentType: 'application/json; charset=utf-8', body: manifestBytes }],
    ['/engine.wasm', { contentType: 'application/wasm', body: wasmBytes }],
  ]);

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
          const route = request.url === '/' ? staticRoutes.get('/probability-parity-browser.html') : staticRoutes.get(request.url);
          if (!route) {
            send(response, 404, 'text/plain; charset=utf-8', Buffer.from('not found'));
            return;
          }
          send(response, 200, route.contentType, route.body, {
            'content-security-policy': "default-src 'none'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; connect-src 'self'; style-src 'self' 'unsafe-inline'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'",
            'referrer-policy': 'no-referrer',
          });
          return;
        }
        if (request.method === 'POST' && request.url === '/report') {
          if (reportReceived || request.headers['content-type'] !== 'application/json') {
            send(response, 400, 'text/plain; charset=utf-8', Buffer.from('invalid report request'));
            return;
          }
          const bytes = await collectBody(request, MAX_BROWSER_REPORT_BYTES);
          browserPayload = JSON.parse(bytes.toString('utf8'));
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
    const url = `http://127.0.0.1:${port}/probability-parity-browser.html`;

    child = spawn(firefox, ['--headless', '--no-remote', '--new-instance', '--profile', profile, url], {
      stdio: ['ignore', 'pipe', 'pipe'],
      env: { ...process.env, MOZ_HEADLESS: '1' },
    });
    const stdout = limitedCapture(child.stdout);
    const stderr = limitedCapture(child.stderr);
    childClosed = new Promise((resolveClose) => child.once('close', (code, signal) => resolveClose({ code, signal })));
    child.once('error', rejectReport);
    childClosed.then(({ code, signal }) => {
      if (!reportReceived) rejectReport(new Error(`Firefox exited before posting a report (code=${code}, signal=${signal})`));
    });

    browserPayload = await waitUntil(reportPromise, BROWSER_WAIT_MS, 'headless Firefox parity run');
    assert.equal(browserPayload.status, 'passed', `Firefox parity failed: ${browserPayload.error || 'unspecified browser error'}`);
    assert.equal(browserPayload.artifact_sha256, wasmSha256, 'Firefox fetched a different WASM artifact');
    assert.match(browserPayload.user_agent, /Firefox\//, 'report was not posted by Firefox');
    assert.equal(
      stable(comparisonView(browserPayload.report)),
      stable(comparisonView(nodeReport)),
      'Node and Firefox semantic reports differ (usage counters are independently range-checked, not compared)',
    );
    await stopFirefox(child, childClosed);
    const firefoxExit = await childClosed;

    const output = {
      status: 'passed',
      environment: {
        node: process.version,
        firefox: firefoxVersion,
        firefox_user_agent: browserPayload.user_agent,
        platform: `${process.platform}-${process.arch}`,
      },
      artifact: {
        wasm_path: wasmPath,
        bytes: wasmBytes.byteLength,
        sha256: wasmSha256,
        bare_wasm_imports: 0,
      },
      fixture: {
        manifest_path: manifestPath,
        fixture_version: manifest.fixture_version,
        case_count: manifest.cases.length,
      },
      browser_harness: {
        bound_address: '127.0.0.1',
        ephemeral_port: port,
        served_routes: ['/', '/index.mjs', '/probability-parity.mjs', '/manifest.json', '/engine.wasm', 'POST /report'],
        fresh_temporary_profile: true,
        timeout_ms: BROWSER_WAIT_MS,
        firefox_exit: { code: firefoxExit.code, signal: firefoxExit.signal },
        stdout_tail: stdout(),
        stderr_tail: stderr(),
      },
      node_report: nodeReport,
      firefox_report: browserPayload.report,
      cross_runtime_semantics: {
        status: 'matched',
        fixture_cases: manifest.cases.length,
        object_key_order_ignored: true,
        array_order_preserved: true,
        usage_exact_values_compared: false,
      },
    };
    process.stdout.write(`${JSON.stringify(output, null, 2)}\n`);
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
