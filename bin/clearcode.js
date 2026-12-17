#!/usr/bin/env node
/**
 * ClearCode CLI (`clearcode run <file>`, `clearcode ast <file>`, `clearcode check <file>`)
 */

import fs from 'node:fs/promises';
import path from 'node:path';
import { parse, evaluate } from '../src/index.js';

const args = process.argv.slice(2);
const cmd = args[0];
const target = args[1];

if (!cmd || !target) {
  console.error('Usage: clearcode <run|ast|check> <file.clear>');
  process.exit(1);
}

const fullPath = path.resolve(target);
const src = await fs.readFile(fullPath, 'utf8');

if (cmd === 'ast') {
  console.log(JSON.stringify(parse(src), null, 2));
} else if (cmd === 'check') {
  parse(src);
  console.log(`✔ ${target} is valid ClearCode`);
} else if (cmd === 'run') {
  evaluate(src, { onPrint: (line) => console.log(line) });
} else {
  console.error(`Unknown command '${cmd}'. Use run, ast, or check.`);
  process.exit(1);
}
