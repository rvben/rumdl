// Exercise the generated web package that ships on npm, including the names
// imported by its README. Host Rust tests do not load the JavaScript bindings.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import init, * as rumdl from '../pkg/rumdl_lib.js';

const wasm = await readFile(new URL('../pkg/rumdl_lib_bg.wasm', import.meta.url));
await init({ module_or_path: wasm });

test('the package exports every named import in its examples', async () => {
  const readme = await readFile(new URL('../wasm-pkg/README.md', import.meta.url), 'utf8');
  const imports = [...readme.matchAll(/import\s+(?:init,\s*)?\{([^}]+)\}\s+from ['"]rumdl-wasm['"]/g)];
  assert.ok(imports.length > 0);
  for (const [, bindings] of imports) {
    for (const name of bindings.split(',').map(binding => binding.trim())) {
      assert.equal(typeof rumdl[name], 'function', `Missing export: ${name}`);
    }
  }
});

test('fix ranges address code points, even after an emoji and a byte order mark', () => {
  const linter = new rumdl.Linter({ enable: ['MD009'] });
  try {
    const content = '\uFEFF# 🌳   \n\nCafé   \n';
    const warnings = JSON.parse(linter.check(content));
    assert.deepEqual(warnings.map(w => w.rule_name), ['MD009', 'MD009']);
    const chars = Array.from(content);
    for (const { fix } of warnings.reverse()) {
      const { start, end } = fix.range;
      assert.equal(chars.slice(start, end).join(''), '   ');
      chars.splice(start, end - start, fix.replacement);
    }
    const fixed = linter.fix(content);
    assert.equal(fixed, '\uFEFF# 🌳\n\nCafé\n');
    assert.equal(chars.join(''), fixed);
    assert.deepEqual(JSON.parse(linter.check(fixed)), []);
  } finally {
    linter.free();
  }
});

// Match the Rust performance suite's opt-in timing checks. Quadrupling a
// document should cost near 4x. Rescanning each prefix pushes it toward 16x.
test('many Unicode fix ranges scale with document size', { skip: !process.env.RUMDL_WASM_PERF }, t => {
  const linter = new rumdl.Linter({ enable: ['MD009'] });
  function fixture(count) {
    const input = 'hello 🌳 text   \n'.repeat(count);
    const warnings = JSON.parse(linter.check(input));
    assert.equal(warnings.length, count);
    assert.equal(warnings.at(-1).fix.range.end, Array.from(input).length - 1);
    return input;
  }
  try {
    const inputs = [fixture(1500), fixture(6000)];
    const samples = [[], []];
    // Warm up both sizes before sampling, then alternate their order.
    for (let round = 0; round < 9; round++) {
      for (const k of round % 2 ? [0, 1] : [1, 0]) {
        const start = process.cpuUsage();
        linter.check(inputs[k]);
        const elapsed = process.cpuUsage(start);
        if (round >= 2) samples[k].push(elapsed.user + elapsed.system);
      }
    }
    const [small, large] = samples.map(times => times.sort((a, b) => a - b)[3]);
    t.diagnostic(`Median CPU time for 1,500 and 6,000 findings: ${small} and ${large} µs`);
    assert.ok(large < 9 * small, `Quadrupling the document cost ${(large / small).toFixed(2)}x`);
  } finally {
    linter.free();
  }
});
