import { render, screen } from '@testing-library/svelte';
import { afterEach, expect, it, vi } from 'vitest';
import App from './App.svelte';

afterEach(() => {
  vi.unstubAllGlobals();
});

it('renders the app name and the hub status', async () => {
  vi.stubGlobal(
    'fetch',
    vi.fn<typeof fetch>(() => Promise.resolve(Response.json({ status: 'ok', version: '1.2.3' }))),
  );
  render(App);
  expect(screen.getByRole('heading', { level: 1, name: 'Spil' })).toBeInTheDocument();
  expect(await screen.findByText(/hub version 1\.2\.3/i)).toBeInTheDocument();
});
