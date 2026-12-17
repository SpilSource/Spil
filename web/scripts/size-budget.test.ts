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
  it('passes exactly at the budget', () => {
    expect(summarize([{ file: 'a.js', bytes: BUDGET_BYTES }]).ok).toBe(true);
  });
  it('fails over the budget', () => {
    expect(summarize([{ file: 'a.js', bytes: BUDGET_BYTES + 1 }]).ok).toBe(false);
  });
  it('handles empty input', () => {
    expect(summarize([])).toEqual({ total: 0, ok: true });
  });
  it('uses 256000 bytes', () => {
    expect(BUDGET_BYTES).toBe(256000);
  });
});
