#!/usr/bin/env node
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const [nativeReportPath, wasmPath] = process.argv.slice(2);
if (!nativeReportPath || !wasmPath) {
  console.error('usage: node scripts/phase-1-wasm-smoke.mjs <native-report> <wasm-module>');
  process.exit(2);
}

const nativeReport = readFileSync(nativeReportPath, 'utf8');
const { instance } = await WebAssembly.instantiate(readFileSync(wasmPath), {});
const { phase1_wasm_smoke_report_len: reportLength, phase1_wasm_smoke_report_byte: reportByte } =
  instance.exports;
assert.equal(typeof reportLength, 'function', 'WASM report length export is present');
assert.equal(typeof reportByte, 'function', 'WASM report byte export is present');

const length = reportLength();
assert.ok(length > 0 && length < 16_384, `WASM report has a plausible length (got ${length})`);
const bytes = new Uint8Array(length);
for (let offset = 0; offset < length; offset += 1) {
  const value = reportByte(offset);
  assert.ok(value <= 0xff, `WASM report byte ${offset} is valid (got ${value})`);
  bytes[offset] = value;
}
const wasmReport = new TextDecoder('utf-8', { fatal: true }).decode(bytes);

// Compare actual scenario output, not merely successful module instantiation.
assert.equal(wasmReport, nativeReport, 'bare WASM report exactly matches native report');
assert.ok(wasmReport.startsWith('phase-1-wasm-smoke-v1\n'), 'report has the expected scenario header');
assert.ok(wasmReport.endsWith('result=PASS\n'), 'Rust scenario completed its runtime assertions');

const lines = new Map(wasmReport.trimEnd().split('\n').map((line) => {
  const separator = line.indexOf('=');
  return [line.slice(0, separator), line.slice(separator + 1)];
}));
assert.equal(lines.get('seed_u64'), '81985529216486895');
assert.equal(lines.get('stream'), '17');
assert.match(lines.get('seed256'), /^[0-9a-f]{64}$/);
assert.match(lines.get('first_raw'), /^[0-9a-f]{16}$/);

const d6 = lines.get('dice_4d6').match(/^\[([0-9, ]+)\];total=(\d+)$/);
assert.ok(d6, 'report contains representative 4d6 values and total');
const d6Values = d6[1].split(',').map((value) => Number(value.trim()));
assert.equal(d6Values.length, 4);
assert.ok(d6Values.every((value) => Number.isInteger(value) && value >= 1 && value <= 6));
assert.equal(Number(d6[2]), d6Values.reduce((sum, value) => sum + value, 0));

const d20 = lines.get('die_d20').match(/^\[([0-9, ]+)\];total=(\d+)$/);
assert.ok(d20, 'report contains a representative d20 result and total');
const d20Values = d20[1].split(',').map((value) => Number(value.trim()));
assert.equal(d20Values.length, 1);
assert.ok(d20Values[0] >= 1 && d20Values[0] <= 20);
assert.equal(Number(d20[2]), d20Values[0]);

const continuation = lines.get('continuation');
assert.match(continuation, /^[0-9a-f]{16},[0-9a-f]{16}$/);
assert.equal(lines.get('restored_continuation'), continuation, 'snapshot restore continues the same raw stream');
assert.equal(
  lines.get('scripted_sample_below_3'),
  '2;draws=1;work=2;raw=2',
  'scripted rejection is reflected in the sampled result and all budget counts',
);

console.log(`PASS Node ${process.version}: bare wasm32-unknown-unknown runtime report matches native`);
console.log(`  4d6=${d6Values.join(',')} total=${d6[2]}; d20=${d20Values[0]}; scripted rejection=${lines.get('scripted_sample_below_3')}`);
console.log(`  snapshot continuation=${continuation}; compared ${length} report bytes`);
