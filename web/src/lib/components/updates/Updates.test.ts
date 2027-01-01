import { fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, expect, it, vi } from 'vitest';
import type { DeviceInfo, UpdateDashboard } from '$lib/gen';
import Updates from './Updates.svelte';

const pc: DeviceInfo = {
  id: 'a',
  name: 'Desk',
  scopes: ['agent'],
  last_seen: 0,
  version: '1.0.0',
  revoked: false,
  cache_bytes: null,
  latency_ms: null,
  profiles: [],
  buttons: [],
};
const dashboard: UpdateDashboard = {
  enabled: true,
  version: '1.0.0',
  images: {},
  policies: {},
  releases: [
    {
      kind: 'agent',
      version: '1.1.0',
      target: 'linux-x86_64',
      sha256: 'f'.repeat(64),
      size: 5,
      signature: 'signed',
    },
  ],
};
const fetcher = vi.fn<typeof fetch>();
afterEach(() => {
  vi.unstubAllGlobals();
  fetcher.mockReset();
});
async function open(enabled = true) {
  vi.stubGlobal(
    'fetch',
    fetcher.mockImplementation((_url, opts) =>
      Promise.resolve(
        opts?.method === 'POST'
          ? new Response(null, { status: 204 })
          : Response.json({ ...dashboard, enabled }),
      ),
    ),
  );
  render(Updates, { devices: [pc, { ...pc, id: 'b', name: 'Retired', revoked: true }] });
  await fireEvent.click(screen.getByText('Updates'));
}
it('restricts approval to a single agent and signed digest', async () => {
  await open();
  const action = await screen.findByRole('button', { name: 'Approve 1.1.0 linux-x86_64 for Desk' });
  expect(screen.queryByText('Retired')).toBeNull();
  await fireEvent.click(action);
  expect(fetcher).toHaveBeenCalledWith(
    '/api/updates/install',
    expect.objectContaining({ body: JSON.stringify({ id: 'a', sha256: 'f'.repeat(64) }) }),
  );
});
it('shows why unsigned development builds cannot offer upgrades', async () => {
  await open(false);
  expect(await screen.findByText(/no release key/i)).toBeVisible();
  expect(screen.queryByLabelText('Signed manifest')).toBeNull();
});
