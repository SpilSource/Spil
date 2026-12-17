import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { HealthResponse } from '$lib/gen/HealthResponse';
import HubStatus from './HubStatus.svelte';

function stubFetch(...impls: (() => Promise<Response>)[]): ReturnType<typeof vi.fn> {
  const spy = vi.fn<typeof fetch>();
  for (const impl of impls) spy.mockImplementationOnce(impl);
  vi.stubGlobal('fetch', spy);
  return spy;
}

const health: HealthResponse = { status: 'ok', version: '0.1.0', protocol_version: 1 };
const okHealth = () => Promise.resolve(Response.json(health));

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('HubStatus', () => {
  it('shows a polite status region while loading', () => {
    stubFetch(() => new Promise<Response>(() => undefined));
    render(HubStatus);
    const region = screen.getByRole('status');
    expect(region).toHaveAttribute('aria-live', 'polite');
    expect(region).toHaveTextContent(/connecting/i);
  });

  it('shows the hub version when connected', async () => {
    stubFetch(okHealth);
    render(HubStatus);
    expect(await screen.findByText(/connected/i)).toBeInTheDocument();
    expect(screen.getByRole('status')).toHaveTextContent(/hub version 0\.1\.0/i);
    expect(screen.queryByRole('button', { name: /retry/i })).not.toBeInTheDocument();
  });

  it('shows an offline state with retry on HTTP error', async () => {
    stubFetch(() => Promise.resolve(new Response('', { status: 502 })));
    render(HubStatus);
    expect(await screen.findByText(/hub unreachable/i)).toBeInTheDocument();
    expect(screen.getByRole('status')).toHaveTextContent(/502/);
    expect(screen.getByRole('button', { name: /retry/i })).toBeInTheDocument();
  });

  it('offers retry if a successful response is missing the protocol version', async () => {
    stubFetch(() => Promise.resolve(Response.json({ status: 'ok', version: '0.1.0' })));
    render(HubStatus);
    expect(await screen.findByText(/response we could not read/i)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /retry/i })).toBeInTheDocument();
  });

  it('shows an offline state with retry on network error', async () => {
    stubFetch(() => Promise.reject(new TypeError('Failed to fetch')));
    render(HubStatus);
    expect(await screen.findByText(/hub unreachable/i)).toBeInTheDocument();
    expect(screen.getByRole('status')).toHaveTextContent(/network/i);
    expect(screen.getByRole('button', { name: /retry/i })).toBeInTheDocument();
  });

  it('retries and recovers when the button is clicked', async () => {
    const spy = stubFetch(() => Promise.reject(new TypeError('down')), okHealth);
    render(HubStatus);
    await userEvent.click(await screen.findByRole('button', { name: /retry/i }));
    expect(await screen.findByText(/connected/i)).toBeInTheDocument();
    expect(spy).toHaveBeenCalledTimes(2);
  });
});
