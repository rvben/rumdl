# rumdl-wasm

Fast markdown linter with 60+ rules, compiled to WebAssembly.

## Installation

```bash
npm install rumdl-wasm
```

## Quick start

In a browser bundle, initialize the module once and reuse a linter across documents.
For Node.js, [load the WebAssembly bytes from disk](#nodejs-usage).

```javascript
import init, { Linter } from 'rumdl-wasm';

await init();
const linter = new Linter({});
const content = '# Hello World\n\nSome text here...';

const warnings = JSON.parse(linter.check(content));
console.log(warnings.map(w => w.rule_name)); // Includes MD047
const fixed = linter.fix(content);           // Adds the final newline
linter.free();
```

## API reference

### `new Linter(options)`

Pass `{}` for the defaults or supply [configuration](#configuration).
Call `linter.free()` when you finish using the instance.

### `linter.check(content, path?)`

Returns a JSON string containing an array of [warnings](#warning-format).
An excluded path returns `"[]"`. A check failure can return an array with a
single `{ error: string }` object. Check for that before displaying results.

### `linter.fix(content, path?)`

Returns the fixed Markdown string. An excluded path leaves the input unchanged.
To apply just one finding, use the edits in that warning's `fix` object.

### `get_version(): string`

Once the module is initialized, read the rumdl version.

```javascript
import { get_version } from 'rumdl-wasm';

const version = get_version();
```

### `get_available_rules(): string`

Get list of available rules as JSON.

```javascript
import { get_available_rules } from 'rumdl-wasm';

const rules = JSON.parse(get_available_rules());
// [{ name: "MD001", description: "Heading levels should only increment by one level at a time" }, ...]
```

## Configuration

The options object accepts global settings and per-rule tables together.

```javascript
import init, { Linter } from 'rumdl-wasm';

await init();

const linter = new Linter({
  disable: ['MD041'],
  'line-length': 120,
  flavor: 'mkdocs',            // "standard" (default), "mkdocs", "obsidian", ...
  MD013: { 'line-length': 100 },
});

const content = '# Guide';
const warnings = JSON.parse(linter.check(content, 'docs/guide.md'));  // path is optional
const fixed = linter.fix(content, 'docs/guide.md');

JSON.parse(linter.get_config());           // the effective configuration
JSON.parse(linter.get_config_warnings());  // e.g. unknown rule options
linter.free();
```

Passing a path lets `exclude` patterns apply. Configuration files can also specify `per-file-ignores`.

The constructor throws when it cannot honour the options: a value of the
wrong type, or a `flavor` rumdl does not know. Unknown rule options are not
fatal; they are reported by `get_config_warnings()`.

### Loading `.rumdl.toml` files, including `extends`

A flat options object cannot follow `extends`, so `new Linter(...)` reports an
`extends` key as a config warning and ignores it. To load config files the way
the CLI does (same parsing, `extends` resolution, and merge order), hand rumdl
the file contents and let it tell you which file it needs next. This works
from any host that can read files, including ones that can only do so
asynchronously:

```javascript
import init, { Linter, resolve_config_chain } from 'rumdl-wasm';
import { readFile } from 'node:fs/promises';

const wasm = new URL('./rumdl_lib_bg.wasm', import.meta.resolve('rumdl-wasm'));
await init({ module_or_path: await readFile(wasm) });

const root = '.rumdl.toml';
const files = { [root]: await readFile(root, 'utf-8') };
const request = () => ({ root, files, env: process.env, home: process.env.HOME });

for (;;) {
  const r = JSON.parse(resolve_config_chain(request()));
  if (r.status === 'need-file') {
    // r.path is resolved already: relative to the declaring file's directory,
    // with `$VAR` expanded from `env` and `~/` from `home`. Store null for a
    // file that does not exist.
    try {
      files[r.path] = await readFile(r.path, 'utf-8');
    } catch (error) {
      if (error.code !== 'ENOENT') throw error;
      files[r.path] = null;
    }
  } else if (r.status === 'error') {
    throw new Error(r.message);   // parse error, missing target, cycle, ...
  } else {
    console.log('config chain:', r.files);   // root first
    break;
  }
}

const linter = Linter.from_config_files({ ...request(), 'default-flavor': 'mkdocs' });
```

`root` may also be a `pyproject.toml` (its `[tool.rumdl]` table is used).
`default-flavor` applies only when no file in the chain sets a flavor.

## Warning format

```typescript
interface Warning {
  rule_name?: string;
  message: string;
  line: number;
  column: number;
  end_line: number;
  end_column: number;
  severity: 'error' | 'warning' | 'info';
  fix?: Fix;
}

interface Fix {
  range: { start: number; end: number };
  replacement: string;
  additional_edits?: Fix[];
}
```

Lines and columns start at one. Fix ranges start at zero and exclude the end.
They count Unicode code points in the original document, including a leading
byte order mark. Use `Array.from(content)` to index by code point. JavaScript
string indices count an emoji like 🌳 as two UTF-16 units.

Apply a primary edit and all its additional edits together, from the end of the
document toward the start. Recheck after each fix to refresh the other ranges.

## Browser usage

Serve the generated JavaScript and `rumdl_lib_bg.wasm` side by side.
For a CDN import, replace the local module path with
`https://unpkg.com/rumdl-wasm@VERSION/rumdl_lib.js` using your installed version.

```html
<script type="module">
  import init, { Linter } from './rumdl_lib.js';

  await init();
  const linter = new Linter({});
  console.log(JSON.parse(linter.check('# Test')));
  linter.free();
</script>
```

## Node.js usage

In an ES module, pass the binary directly to the web build's initializer.

```javascript
import init, { Linter } from 'rumdl-wasm';
import { readFile } from 'node:fs/promises';

const wasm = new URL('./rumdl_lib_bg.wasm', import.meta.resolve('rumdl-wasm'));
await init({ module_or_path: await readFile(wasm) });

const content = await readFile('README.md', 'utf8');
const linter = new Linter({});
const warnings = JSON.parse(linter.check(content, 'README.md'));
linter.free();
if (warnings[0]?.error) throw new Error(warnings[0].error);
for (const w of warnings) {
  console.log(`${w.line}:${w.column} ${w.rule_name} ${w.message}`);
}
```

## Bundler Usage

### Vite

```javascript
// vite.config.js
export default {
  optimizeDeps: {
    exclude: ['rumdl-wasm']
  }
};
```

### Webpack 5

```javascript
// webpack.config.js
module.exports = {
  experiments: {
    asyncWebAssembly: true
  }
};
```

## TypeScript

The package includes declarations for the JavaScript bindings. The return
type of `linter.check` is `string`. Use the [warning format](#warning-format)
above for the parsed results.

## License

MIT
