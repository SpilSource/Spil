import { describe, expect, it } from 'vitest';
import { BUDGET_BYTES, summarize } from './size-budget.mjs';

describe('summarize', () => {
  it('sums sizes and passes under budget', () => {
    const r = summarize([
      { file: 'a.js', bytes: 100 },
      { file: 'b.css', bytes: 50 },
    ]);
    expect(r).toEqual({ total: 150, ok: true });
  });
  it('requires the combined gzip size to be strictly below 250 KB', () => {
    const js = { file: 'a.js', bytes: 249_000 };
    expect(summarize([js, { file: 'b.css', bytes: 999 }]).ok).toBe(true);
    expect(summarize([js, { file: 'b.css', bytes: 1_000 }]).ok).toBe(false);
  });
  it('fails over the budget', () => {
    expect(summarize([{ file: 'a.js', bytes: BUDGET_BYTES + 1 }]).ok).toBe(false);
  });
  it('handles empty input', () => {
    expect(summarize([])).toEqual({ total: 0, ok: true });
  });
});
