import { render, screen } from '@testing-library/svelte';
import { afterEach, expect, it, vi } from 'vitest';
import type { HealthResponse } from '$lib/gen/HealthResponse';
import App from './App.svelte';

afterEach(() => {
  vi.unstubAllGlobals();
});

it('renders the app name and the hub status', async () => {
  const health: HealthResponse = { status: 'ok', version: '1.2.3', protocol_version: 1 };
  const spy = vi.fn<typeof fetch>().mockResolvedValue(Response.json(health));
  vi.stubGlobal('fetch', spy);
  render(App);
  expect(screen.getByRole('heading', { level: 1, name: 'Spil' })).toBeInTheDocument();
  expect(await screen.findByText(/hub version 1\.2\.3/i)).toBeInTheDocument();
  expect(spy.mock.calls[0]?.[0]).toBe('/api/health');
});
