import { afterEach, describe, expect, it, vi } from 'vitest';
import { getJson } from './client';

function stubFetch(impl: typeof fetch): void {
  vi.stubGlobal('fetch', vi.fn(impl));
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('getJson', () => {
  it('returns parsed data on 2xx', async () => {
    stubFetch(() => Promise.resolve(Response.json({ a: 1 })));
    expect(await getJson<{ a: number }>('/api/x')).toEqual({ ok: true, data: { a: 1 } });
  });

  it('returns an http error for non-2xx', async () => {
    stubFetch(() => Promise.resolve(new Response('nope', { status: 503 })));
    expect(await getJson('/api/x')).toEqual({ ok: false, error: { kind: 'http', status: 503 } });
  });

  it('returns a network error when fetch rejects', async () => {
    stubFetch(() => Promise.reject(new TypeError('Failed to fetch')));
    expect(await getJson('/api/x')).toEqual({
      ok: false,
      error: { kind: 'network', message: 'Failed to fetch' },
    });
  });

  it('returns a parse error for invalid JSON', async () => {
    stubFetch(() => Promise.resolve(new Response('<html>', { status: 200 })));
    const result = await getJson('/api/x');
    expect(result.ok).toBe(false);
    if (!result.ok) expect(result.error.kind).toBe('parse');
  });

  it('passes the abort signal and Accept header to fetch', async () => {
    const spy = vi.fn<typeof fetch>(() => Promise.resolve(Response.json({})));
    vi.stubGlobal('fetch', spy);
    const ctrl = new AbortController();
    await getJson('/api/x', { signal: ctrl.signal });
    expect(spy).toHaveBeenCalledWith(
      '/api/x',
      expect.objectContaining({ signal: ctrl.signal, headers: { Accept: 'application/json' } }),
    );
  });

  it('returns a network error for non-Error rejections', async () => {
    vi.stubGlobal('fetch', vi.fn<typeof fetch>().mockRejectedValue('boom'));
    expect(await getJson('/api/x')).toEqual({
      ok: false,
      error: { kind: 'network', message: 'boom' },
    });
  });
});
