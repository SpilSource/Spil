import { readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { gzipSync } from 'node:zlib';

export const BUDGET_BYTES = 250_000;

/** @param {{ file: string, bytes: number }[]} entries */
export function summarize(entries) {
  const total = entries.reduce((sum, e) => sum + e.bytes, 0);
  return { total, ok: total < BUDGET_BYTES };
}

/** @param {string} dir @returns {string[]} */
function walk(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((d) => {
    const p = join(dir, d.name);
    return d.isDirectory() ? walk(p) : [p];
  });
}

function main() {
  const dist = fileURLToPath(new URL('../dist', import.meta.url));
  const entries = walk(dist)
    .filter((f) => /\.(js|css)$/.test(f))
    .map((f) => ({ file: relative(dist, f), bytes: gzipSync(readFileSync(f)).length }));
  const { total, ok } = summarize(entries);
  const kb = (n) => (n / 1000).toFixed(2).padStart(8) + ' KB';
  for (const e of entries) console.log(`${e.file.padEnd(40)}${kb(e.bytes)}`);
  console.log(`${'TOTAL (gzip)'.padEnd(40)}${kb(total)}  / ${kb(BUDGET_BYTES).trim()}`);
  if (!ok) {
    console.error('Bundle exceeds the size budget.');
    process.exit(1);
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) main();
