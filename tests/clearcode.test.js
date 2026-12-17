import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { evaluate, ClearCodeLimitError } from '../src/index.js';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const conformance = JSON.parse(
  await fs.readFile(path.join(__dirname, '..', 'conformance', 'tests.json'), 'utf8')
);

for (const tc of conformance) {
  test(`Conformance: ${tc.name}`, () => {
    const res = evaluate(tc.code);
    assert.deepEqual(res.value, tc.expect);
  });
}

test('Sandbox: blocks prototype traversal and ambient host globals', () => {
  assert.throws(() => evaluate('let o = {}\no.__proto__'), /blocked in ClearCode sandbox/);
  assert.throws(() => evaluate('process'), /Unknown variable 'process'/);
});

test('Sandbox: enforces bounded step budget against runaway recursion', () => {
  assert.throws(
    () => evaluate('fn loop(n) { return loop(n + 1) }\nloop(0)', { maxSteps: 200 }),
    ClearCodeLimitError
  );
});

test('Example: examples/hello.clear runs cleanly and prints expected message', async () => {
  const src = await fs.readFile(path.join(__dirname, '..', 'examples', 'hello.clear'), 'utf8');
  const res = evaluate(src);
  assert.deepEqual(res.output, ['You have 2 tasks left to do!']);
});
