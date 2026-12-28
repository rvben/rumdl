// Run from web/playground with npm ci, npx playwright-core install chromium, then npm test.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { after, before, test } from 'node:test';
import { build } from 'esbuild';
import { chromium } from 'playwright-core';

const docs = new URL('../../../docs/', import.meta.url);
const source = await readFile(new URL('playground.md', docs), 'utf8');
const markup = source.slice(source.indexOf('<div id="rumdl-playground"'), source.indexOf('<!-- rumdl-disable'));
const script = source.match(/<script type="module">([\s\S]*?)<\/script>/)[1];
const styles = await readFile(new URL('stylesheets/rumdl.css', docs), 'utf8');

// Exercise the page's actual handlers and CodeMirror, including the debounce.
// Only the WASM boundary is replaced so failures are deterministic.
const bundle = await build({
  stdin: {
    contents: script.replace('../javascripts/playground-editor.js', './src/editor.js')
      + '\nwindow.createTestEditor = createRumdlEditor;',
    resolveDir: new URL('../', import.meta.url).pathname,
  },
  bundle: true,
  write: false,
  plugins: [{
    name: 'test-engine',
    setup(bundler) {
      bundler.onResolve({ filter: /\/pkg\/rumdl_lib\.js$/ }, () => ({ path: 'engine', namespace: 'stub' }));
      bundler.onLoad({ filter: /.*/, namespace: 'stub' }, () => ({
        contents: `
          export default async function init() {}
          export const get_version = () => 'test';
          export class Linter {
            get_config_warnings() { return '[]'; }
            check(text) {
              if (window.testWarnings) return JSON.stringify(window.testWarnings);
              if (window.failure === 'throw') throw new Error('check unavailable');
              if (window.failure === 'json') return JSON.stringify([{error:'check unavailable'}]);
              if (window.cleanAfterFix && text.startsWith('#  ')) return '[]';
              return JSON.stringify(text ? [{
                rule_name: 'MD018', message: 'No space after hash in heading', line: 1, column: 1,
                fix: window.testFix ?? { range: { start: 1, end: 1 }, replacement: ' ' }
              }] : []);
            }
            fix(text) { return text.replace('#', '# '); }
          }
        `,
      }));
    },
  }],
});

let browser;
before(async () => { browser = await chromium.launch({ timeout: 10000 }); });
after(async () => { await browser?.close(); });

async function playground(t) {
  const page = await browser.newPage({ reducedMotion: 'reduce' });
  page.setDefaultTimeout(3000);
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  t.after(() => assert.deepEqual(errors, []));
  t.after(() => page.close());
  await page.setContent(`<style>
    * { box-sizing: border-box }
    :root { font-size: 20px; --md-text-font-family: sans-serif; --md-code-font-family: monospace; }
    ${styles}
  </style><button id="outside">Outside</button>${markup}<button id="after">After</button>`);
  await page.addScriptTag({ content: bundle.outputFiles[0].text });
  await page.locator('.cm-content').waitFor();
  assert.equal(await page.locator('#pg-tab-count').textContent(), '1');
  return page;
}

for (const failure of ['throw', 'json']) {
  test(`a failed check (${failure}) stays unavailable until a successful recheck`, async t => {
    const page = await playground(t);
    await page.evaluate(value => { window.failure = value; }, failure);
    await page.locator('.cm-content').press('a');
    await page.waitForFunction(() => document.querySelector('#pg-summary').textContent !== 'Checking…');
    await page.locator('[data-issue-filter="manual"]').click();
    assert.equal(await page.locator('#pg-summary').textContent(), 'Check failed');
    assert.match(await page.locator('#pg-action-status').textContent(), /check unavailable/);
    assert.equal(await page.locator('#pg-fix-btn').isDisabled(), true);
    await page.evaluate(() => { window.failure = null; });
    await page.locator('#pg-clear-btn').click();
    assert.equal(await page.locator('#pg-summary').textContent(), 'Empty');
    assert.equal(await page.locator('#pg-tab-count').textContent(), '0');
  });
}

test('filtering during an edit cannot turn pending diagnostics into a clean result', async t => {
  const page = await playground(t);
  await page.locator('.cm-content').press('a');
  const pending = await page.evaluate(() => {
    document.querySelector('[data-issue-filter="manual"]').click();
    return [document.querySelector('#pg-summary').textContent, document.querySelector('#pg-warnings').inert];
  });
  assert.deepEqual(pending, ['Checking…', true]);
  await page.waitForFunction(() => document.querySelector('#pg-tab-count').textContent === '1');
  assert.match(await page.locator('#pg-warnings').textContent(), /No manual issues/);
  assert.equal(await page.locator('#pg-warnings').evaluate(el => el.inert), false);
});

test('focus mode keeps Tab inside the playground and Escape returns to the toggle', async t => {
  const page = await playground(t);
  await page.locator('#pg-focus-btn').click();
  await page.locator('.pg-warning-fix').focus();
  await page.keyboard.press('Tab');
  assert.equal(await page.evaluate(() => document.activeElement.id), 'pg-fix-btn');
  await page.keyboard.press('Shift+Tab');
  assert.equal(await page.evaluate(() => document.activeElement.className), 'pg-warning-fix');
  await page.keyboard.press('Escape');
  assert.equal(await page.evaluate(() => document.activeElement.id), 'pg-focus-btn');
  await page.locator('#pg-active-config').click();
  await page.keyboard.press('Escape');
  assert.equal(await page.locator('#pg-config-panel').isHidden(), true);
  assert.equal(await page.evaluate(() => document.activeElement.id), 'pg-active-config');
});

test('short screens keep both the editor and the bottom of Problems reachable', async t => {
  const page = await playground(t);
  await page.setViewportSize({ width: 390, height: 568 });
  await page.locator('#pg-focus-btn').click();
  const bounds = await page.evaluate(() => ({
    editor: document.querySelector('.pg-editor-shell').getBoundingClientRect().height,
    bottom: document.querySelector('#pg-warnings').getBoundingClientRect().bottom,
  }));
  assert.ok(bounds.editor >= 60, JSON.stringify(bounds));
  assert.ok(bounds.bottom <= 568, JSON.stringify(bounds));
});

test('large multi-edits preserve Unicode offsets and undo as one transaction', async t => {
  const page = await playground(t);
  await page.evaluate(() => {
    window.testFix = {
      range: { start: 2, end: 3 }, replacement: 'a\n'.repeat(70000),
      additional_edits: [{ range: { start: 3, end: 3 }, replacement: 'suffix' }],
    };
  });
  const input = page.locator('.cm-content');
  await input.focus();
  await page.keyboard.press('ControlOrMeta+a');
  await page.keyboard.insertText('😀B!C');
  await page.waitForFunction(() => document.querySelector('#pg-tab-count').textContent === '1');
  await page.locator('.pg-warning-fix').click();
  assert.equal(await page.locator('#pg-char-count').textContent(), '140009 characters');
  assert.match(await input.textContent(), /^😀Ba/);
  await page.locator('#pg-undo-btn').click();
  assert.equal(await input.textContent(), '😀B!C');
});

test('copy sends editor text alone, reports clipboard failure, and disables on clear', async t => {
  const page = await playground(t);
  await page.evaluate(() => {
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText: async text => { window.copied = text; } },
    });
  });
  const input = page.locator('.cm-content');
  await input.focus();
  await page.keyboard.press('ControlOrMeta+a');
  await page.keyboard.insertText('# Draft\n\n😀  \n');
  await page.locator('#pg-copy-btn').click();
  assert.equal(await page.evaluate(() => window.copied), '# Draft\n\n😀  \n');
  assert.equal(await page.locator('#pg-share-status').textContent(), 'Markdown copied.');
  await page.evaluate(() => {
    navigator.clipboard.writeText = async () => { throw new Error('denied'); };
    document.execCommand = () => { throw new Error('denied'); };
  });
  await page.locator('#pg-copy-btn').click();
  assert.match(await page.locator('#pg-share-status').textContent(), /Could not copy Markdown/);
  assert.equal(await page.locator('body > textarea').count(), 0);
  assert.equal(await page.evaluate(() => document.activeElement.id), 'pg-copy-btn');
  await page.locator('#pg-clear-btn').click();
  assert.equal(await page.locator('#pg-copy-btn').isDisabled(), true);
});

test('phone layouts show the full diagnostic text beside the fix action', async t => {
  const page = await playground(t);
  await page.setViewportSize({ width: 360, height: 768 });
  const result = await page.locator('.pg-warning-message').evaluate(message => ({
    width: message.clientWidth,
    required: message.scrollWidth,
  }));
  assert.ok(result.width > 0 && result.required <= result.width, JSON.stringify(result));
});

test('a failed recheck after Fix all never reports a clean document', async t => {
  const page = await playground(t);
  await page.evaluate(() => { window.failure = 'throw'; });
  await page.locator('#pg-fix-btn').click();
  assert.equal(await page.locator('#pg-summary').textContent(), 'Check failed');
  assert.match(await page.locator('#pg-action-status').textContent(), /Linting failed/);
  assert.equal(await page.locator('#pg-undo-btn').isEnabled(), true);
});

for (const target of ['.pg-warning-fix', '#pg-fix-btn']) {
  test(`focus mode keeps keyboard focus when ${target} resolves the final issue`, async t => {
    const page = await playground(t);
    await page.evaluate(() => { window.cleanAfterFix = true; });
    await page.locator('#pg-focus-btn').click();
    await page.locator(target).press('Enter');
    assert.equal(await page.locator('#pg-summary').textContent(), 'Clean');
    assert.equal(await page.evaluate(() => document.activeElement.matches('.cm-content')), true);
    await page.evaluate(() => document.activeElement.blur());
    await page.keyboard.press('Tab');
    assert.equal(await page.evaluate(() => document.activeElement.id), 'pg-undo-btn');
    await page.evaluate(() => document.activeElement.blur());
    await page.keyboard.press('Shift+Tab');
    assert.equal(await page.evaluate(() => document.activeElement.dataset.issueFilter), 'manual');
  });
}

test('resize limits track available height and ArrowDown moves immediately after End', async t => {
  const page = await playground(t);
  const handle = page.locator('#pg-problems-resize');
  const panel = page.locator('#pg-issues-panel');
  for (const [width, height] of [[1280, 900], [390, 568], [390, 800]]) {
    await page.setViewportSize({ width, height });
    if (height === 568) await page.locator('#pg-focus-btn').click();
    await handle.press('End');
    const max = Number(await handle.getAttribute('aria-valuemax'));
    assert.equal(Number(await handle.getAttribute('aria-valuenow')), max);
    assert.equal(Math.round((await panel.boundingBox()).height), max);
    await handle.press('ArrowDown');
    assert.equal(Math.round((await panel.boundingBox()).height), max - 16);
    assert.equal(Number(await handle.getAttribute('aria-valuenow')), max - 16);
  }
});

test('emoji ranges use whole code points for underlines, navigation and empty spans', async t => {
  const page = await playground(t);
  await page.evaluate(() => {
    window.testWarnings = [[1, 3, 4], [1, 1, 1], [2, 3, 4], [2, 4, 99]].map(([line, column, end_column]) => ({
      rule_name: 'MD018', message: 'Example', line, column, end_column,
    }));
  });
  const input = page.locator('.cm-content');
  await input.focus();
  await page.keyboard.press('ControlOrMeta+a');
  await page.keyboard.insertText('🌳🙂é\nxyz');
  await page.waitForFunction(() => document.querySelector('#pg-tab-count').textContent === '4');
  const underlines = await page.locator('.cm-rumdl-manual').allTextContents();
  assert.ok(underlines.includes('🌳') && underlines.includes('é'), JSON.stringify(underlines));
  for (const [index, expected] of ['é', '🌳', 'z', ''].entries()) {
    await page.locator(`[data-warning-open="${index}"]`).click();
    assert.equal(await page.evaluate(() => getSelection().toString()), expected);
  }
});

// Run explicitly with RUMDL_EDITOR_PERF=1 npm test to avoid timing assertions
// on a busy CI runner. Include rendering diagnostics in the production editor.
test('many findings on one Unicode line share position work', { skip: !process.env.RUMDL_EDITOR_PERF }, async t => {
  const page = await playground(t);
  const [small, large] = await page.evaluate(() => [500, 2000].map(count => {
    const doc = '🌳 [a](x) '.repeat(count);
    const warnings = Array.from({ length: count }, (_, i) => ({
      line: 1, column: 9 * i + 3, end_line: 1, end_column: 9 * i + 6, message: 'Example',
    }));
    const editor = window.createTestEditor({ parent: document.body, doc });
    try {
      editor.setWarnings(warnings, doc);
      const samples = Array.from({ length: 7 }, () => {
        const start = performance.now();
        editor.setWarnings(warnings, doc);
        return performance.now() - start;
      });
      return samples.sort((a, b) => a - b)[3];
    } finally {
      editor.destroy();
    }
  }));
  t.diagnostic(`Median time to mark 500 and 2,000 ranges: ${small} and ${large} ms`);
  assert.ok(large < 10 * small, 'marking four times as many diagnostics should take less than ten times as long');
});

test('first-line diagnostic columns exclude a leading byte order mark', async t => {
  const page = await playground(t);
  await page.evaluate(() => {
    window.testWarnings = [
      { rule_name: 'MD009', message: 'Trailing spaces', line: 1, column: 4, end_column: 7 },
      { rule_name: 'MD009', message: 'Trailing spaces', line: 2, column: 4, end_column: 7 },
    ];
  });
  const input = page.locator('.cm-content');
  await input.focus();
  await page.keyboard.press('ControlOrMeta+a');
  await page.keyboard.insertText('\uFEFF🌳 a   \nabc   ');
  await page.waitForFunction(() => document.querySelector('#pg-tab-count').textContent === '2');
  assert.deepEqual(await page.locator('.cm-rumdl-manual').allTextContents(), ['   ', '   ']);
  await page.locator('[data-warning-open="0"]').click();
  assert.equal(await page.evaluate(() => getSelection().toString()), '   ');
});
