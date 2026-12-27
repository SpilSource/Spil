import { render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { connectDeck } from '$lib/api/deck';
import type { DeviceInfo, SessionInfo } from '$lib/gen';
import Root from './Root.svelte';

vi.mock('$lib/api/deck', () => ({ connectDeck: vi.fn() }));

const tablet: DeviceInfo = {
  id: 'tab',
  name: 'Wall tablet',
  scopes: ['surface:press'],
  profiles: [],
  buttons: [],
  last_seen: 1780000000,
  version: '1.2.3',
  latency_ms: 12,
  cache_bytes: 4096,
  revoked: false,
};
const admin: DeviceInfo = {
  ...tablet,
  id: 'admin',
  name: 'Owner',
  scopes: ['admin', 'surface:press'],
};
const session: SessionInfo = {
  secured: true,
  insecure: true,
  fingerprint: 'ab'.repeat(32),
  device: null,
  passkeys: false,
};
const close = vi.fn();
const request = vi.fn<typeof fetch>();
const empty = () => new Response(null, { status: 204 });
const denied = () => new Response(null, { status: 401 });
const paths = () => request.mock.calls.map(([path]) => path);
const button = (name: string) => screen.getByRole('button', { name });
function expectPost(path: string, value: unknown) {
  const options = request.mock.calls.find(([url]) => url === `/api/${path}`)?.[1];
  expect(options?.method).toBe('POST');
  const headers = new Headers(options?.headers);
  expect(headers.get('X-Spil-CSRF')).toBe('1');
  expect(headers.get('Content-Type')).toBe('application/json');
  expect(JSON.parse(options?.body as string)).toEqual(value);
}
beforeEach(() => {
  vi.stubGlobal('fetch', request);
  vi.mocked(connectDeck).mockReturnValue({ close, retry: vi.fn(), press: vi.fn() });
});
afterEach(() => {
  history.replaceState(null, '', '/');
  vi.useRealTimers();
  vi.resetAllMocks();
  vi.unstubAllGlobals();
});

it('waits for the hub session before connecting to the demo deck', async () => {
  request.mockResolvedValueOnce(Response.json({ ...session, secured: false, insecure: false }));
  render(Root);
  expect(connectDeck).not.toHaveBeenCalled();
  await screen.findByText('Demo');
  expect(paths()).toEqual(['/api/session']);
  expect(connectDeck).toHaveBeenCalledOnce();
  expect(screen.queryByRole('link')).toBeNull();
});

it('offers the full deck editor only to unrestricted edit devices', async () => {
  for (const buttons of [['lamp'], []]) {
    const device = { ...tablet, scopes: ['surface:press', 'surface:edit'], buttons };
    request.mockResolvedValueOnce(Response.json({ ...session, device }));
    const page = render(Root);
    await screen.findByText('Studio');
    const link = screen.queryByRole('link', { name: 'Deck editor' });
    if (buttons.length) expect(link).toBeNull();
    else expect(link).toHaveAttribute('href', '/?admin&editor');
    expect(screen.queryByRole('link', { name: 'Admin' })).toBeNull();
    page.unmount();
  }
});

it('fails closed until a session check succeeds', async () => {
  request
    .mockRejectedValueOnce(new TypeError())
    .mockResolvedValueOnce(Response.json({ ...session, device: tablet }));
  render(Root);
  await userEvent.click(await screen.findByRole('button', { name: 'Retry' }));
  await screen.findByText('Studio');
  expect(paths()).toEqual(['/api/session', '/api/session']);
  expect(connectDeck).toHaveBeenCalledOnce();
});

it('refreshes first, signs in with a password and keeps the LAN warning on the secured deck', async () => {
  request
    .mockResolvedValueOnce(Response.json(session))
    .mockResolvedValueOnce(denied())
    .mockResolvedValueOnce(denied())
    .mockResolvedValueOnce(empty())
    .mockResolvedValueOnce(Response.json({ ...session, device: admin }))
    .mockResolvedValueOnce(empty());
  render(Root);
  const password = await screen.findByLabelText('Password');
  expectPost('refresh', {});
  expect(screen.getByText(/HTTP/)).toBeVisible();
  expect(connectDeck).not.toHaveBeenCalled();
  await userEvent.type(password, 'wrong{Enter}');
  expectPost('login', { password: 'wrong' });
  expect(await screen.findByRole('alert')).toHaveTextContent(/sign in/i);
  expect(connectDeck).not.toHaveBeenCalled();
  await userEvent.clear(password);
  await userEvent.type(password, 'correct');
  await userEvent.click(button('Sign in'));
  expect(await screen.findByRole('link', { name: 'Admin' })).toHaveAttribute('href', '/?admin');
  expect(screen.queryByText('Demo')).toBeNull();
  expect(screen.getByText(/HTTP/)).toBeVisible();
  expect(connectDeck).toHaveBeenCalledOnce();
  await userEvent.click(button('Sign out'));
  await screen.findByLabelText('Password');
  expectPost('logout', {});
  expect(close).toHaveBeenCalledOnce();
});

it('removes QR secrets before the session request and pairs a restricted surface', async () => {
  history.replaceState(null, '', `/#pair=single-use&fingerprint=${session.fingerprint}`);
  let firstHash: string | undefined;
  request
    .mockImplementationOnce(() => {
      firstHash = location.hash;
      return Promise.resolve(Response.json(session));
    })
    .mockResolvedValueOnce(empty())
    .mockResolvedValueOnce(Response.json({ ...session, device: { ...tablet, profiles: ['pc'] } }));
  render(Root);
  await waitFor(() => {
    expect(connectDeck).toHaveBeenCalledOnce();
  });
  expect(firstHash).toBe('');
  expectPost('pair/browser', { token: 'single-use', fingerprint: session.fingerprint });
  expect(paths()).toEqual(['/api/session', '/api/pair/browser', '/api/session']);
  expect(location.search).toBe('?deck=pc');
  expect(screen.queryByRole('link', { name: 'Admin' })).toBeNull();
});

it('opens configured pages for a tablet restricted to a custom profile', async () => {
  const device = { ...tablet, profiles: ['desk'] };
  request.mockResolvedValueOnce(Response.json({ ...session, device }));
  render(Root);
  await waitFor(() => {
    expect(connectDeck).toHaveBeenCalledOnce();
  });
  expect(location.search).toBe('?deck=layout');
  expect(screen.queryByRole('link', { name: 'Soundboard' })).toBeNull();
  expect(screen.queryByRole('link', { name: 'Studio' })).toBeNull();
});

it('clears and redeems a pairing link pasted into a tab already showing login', async () => {
  request
    .mockResolvedValueOnce(Response.json(session))
    .mockResolvedValueOnce(denied())
    .mockResolvedValueOnce(Response.json(session))
    .mockResolvedValueOnce(empty())
    .mockResolvedValueOnce(Response.json({ ...session, device: tablet }));
  render(Root);
  await screen.findByLabelText('Password');
  history.replaceState(null, '', `/#pair=secret&fingerprint=${session.fingerprint}`);
  window.dispatchEvent(new Event('hashchange'));
  expect(location.hash).toBe('');
  await screen.findByText('Studio');
  expectPost('pair/browser', { token: 'secret', fingerprint: session.fingerprint });
});

it('never sends a QR token to a hub with a different fingerprint', async () => {
  history.replaceState(null, '', `/#pair=secret&fingerprint=${'cd'.repeat(32)}`);
  request.mockResolvedValueOnce(Response.json(session));
  render(Root);
  expect(await screen.findByRole('alert')).toHaveTextContent(/fingerprint/i);
  expect(location.hash).toBe('');
  expect(paths()).toEqual(['/api/session']);
  expect(connectDeck).not.toHaveBeenCalled();
});

it('checks a disconnected deck for revocation before opening another socket', async () => {
  request
    .mockResolvedValueOnce(Response.json({ ...session, device: tablet }))
    .mockResolvedValueOnce(Response.json(session))
    .mockResolvedValueOnce(denied());
  render(Root);
  await screen.findByText('Studio');
  const check = vi.mocked(connectDeck).mock.calls[0]?.[1];
  expect(check).toBeDefined();
  expect(await check?.(new AbortController().signal)).toBe(false);
  await screen.findByLabelText('Password');
  expect(paths()).toEqual(['/api/session', '/api/session', '/api/refresh']);
  expect(close).toHaveBeenCalledOnce();
});

it('refreshes every four minutes and on resume, dropping the connection on revocation', async () => {
  vi.useFakeTimers();
  const active = { ...session, device: tablet };
  request
    .mockResolvedValueOnce(Response.json(session))
    .mockResolvedValueOnce(empty())
    .mockResolvedValueOnce(Response.json(active))
    .mockResolvedValueOnce(empty())
    .mockResolvedValueOnce(Response.json(active))
    .mockResolvedValueOnce(denied());
  render(Root);
  await vi.advanceTimersByTimeAsync(239_999);
  expect(paths()).toEqual(['/api/session', '/api/refresh', '/api/session']);
  expect(connectDeck).toHaveBeenCalledOnce();
  await vi.advanceTimersByTimeAsync(1);
  expect(paths().at(-2)).toBe('/api/refresh');
  document.dispatchEvent(new Event('visibilitychange'));
  await vi.advanceTimersByTimeAsync(0);
  expect(paths().at(-1)).toBe('/api/refresh');
  expect(close).toHaveBeenCalledOnce();
  expect(screen.getByLabelText('Password')).toBeVisible();
});

it('rejects non-admin access without fetching devices', async () => {
  history.replaceState(null, '', '/?admin');
  request.mockResolvedValueOnce(Response.json({ ...session, device: tablet }));
  render(Root);
  expect(await screen.findByText(/admin access required/i)).toBeVisible();
  expect(paths()).toEqual(['/api/session']);
  expect(connectDeck).not.toHaveBeenCalled();
});

function openAdmin(insecure = false) {
  history.replaceState(null, '', '/?admin');
  request
    .mockResolvedValueOnce(Response.json({ ...session, insecure, device: admin }))
    .mockResolvedValueOnce(Response.json([admin, tablet]));
  render(Root);
  return screen.findByRole('button', { name: 'Pair device' });
}

it('waits for QR redemption even in an already authenticated browser', async () => {
  history.replaceState(null, '', `/#pair=single-use&fingerprint=${session.fingerprint}`);
  const pending = Promise.race<Response>([]);
  request
    .mockResolvedValueOnce(Response.json({ ...session, device: admin }))
    .mockReturnValueOnce(pending);
  render(Root);
  await waitFor(() => {
    expect(paths()).toContain('/api/pair/browser');
  });
  expect(connectDeck).not.toHaveBeenCalled();
});

it('keeps TLS setup collapsed until requested and distinguishes the hub and CA fingerprints', async () => {
  await openAdmin();
  expect(screen.queryByRole('link', { name: 'Audio setup' })).toHaveAttribute(
    'href',
    '/?admin&audio',
  );
  const summary = screen.getByText('TLS setup');
  expect(summary.closest('details')).not.toHaveAttribute('open');
  await userEvent.click(summary);
  expect(await screen.findByText(session.fingerprint)).toBeVisible();
  expect(screen.getByText(/hub fingerprint for agent pairing/i)).toBeVisible();
  expect(screen.getByText(/before trusting.*CA SHA-256.*hub terminal/i)).toBeVisible();
  expect(screen.getByRole('link', { name: 'CA certificate' })).toHaveAttribute(
    'href',
    '/api/ca.der',
  );
  expect(screen.getByRole('link', { name: 'iPad profile' })).toHaveAttribute(
    'href',
    '/api/ca.mobileconfig',
  );
  expect(screen.getByRole('img', { name: /iPad profile/i })).toHaveAttribute(
    'src',
    '/api/ca-qr.svg',
  );
});

it('omits TLS setup and disables agent pairing on an insecure hub', async () => {
  const pair = await openAdmin(true);
  expect(screen.queryByText('TLS setup')).toBeNull();
  expect(screen.queryByText(session.fingerprint)).toBeNull();
  await userEvent.click(pair);
  expect(screen.getByLabelText('Agent')).toBeDisabled();
  expect(screen.getByText(/agents require HTTPS/i)).toBeVisible();
});

it('requires confirmation before disconnecting a paired browser permanently', async () => {
  request.mockResolvedValueOnce(Response.json({ ...session, device: tablet }));
  render(Root);
  await userEvent.click(await screen.findByRole('button', { name: 'Sign out' }));
  expect(paths()).not.toContain('/api/logout');
  await userEvent.click(button('Cancel'));
  expect(close).not.toHaveBeenCalled();
  await userEvent.click(button('Sign out'));
  request.mockResolvedValueOnce(empty());
  await userEvent.click(button('Sign out and unpair'));
  expectPost('logout', {});
  expect(close).toHaveBeenCalledOnce();
});

it('uses native WebAuthn JSON for passkey sign-in and registration', async () => {
  history.replaceState(null, '', '/?admin');
  class Key {
    static parseCreationOptionsFromJSON = vi.fn(() => 'creation-options');
    static parseRequestOptionsFromJSON = vi.fn(() => 'request-options');
    toJSON() {
      return { id: 'signed' };
    }
  }
  const credentials = {
    get: vi.fn().mockResolvedValue(new Key()),
    create: vi.fn().mockResolvedValue(new Key()),
  };
  vi.stubGlobal('PublicKeyCredential', Key);
  vi.stubGlobal('navigator', { credentials, clipboard: navigator.clipboard });
  const info = { ...session, insecure: false, passkeys: true };
  request
    .mockResolvedValueOnce(Response.json(info))
    .mockResolvedValueOnce(denied())
    .mockResolvedValueOnce(Response.json({ challenge_id: 'login', options: { challenge: 'a' } }))
    .mockResolvedValueOnce(empty())
    .mockResolvedValueOnce(Response.json({ ...info, device: admin }))
    .mockResolvedValueOnce(Response.json([admin]))
    .mockResolvedValueOnce(Response.json({ challenge_id: 'register', options: { challenge: 'b' } }))
    .mockResolvedValueOnce(empty());
  render(Root);
  await userEvent.click(await screen.findByRole('button', { name: 'Use a passkey' }));
  expectPost('passkeys/login/start', {});
  expect(Key.parseRequestOptionsFromJSON).toHaveBeenCalledWith({ challenge: 'a' });
  expect(credentials.get).toHaveBeenCalledWith({ publicKey: 'request-options' });
  expectPost('passkeys/login/finish', { challenge_id: 'login', credential: { id: 'signed' } });
  await userEvent.click(await screen.findByRole('button', { name: 'Add passkey' }));
  expectPost('passkeys/register/start', {});
  expect(Key.parseCreationOptionsFromJSON).toHaveBeenCalledWith({ challenge: 'b' });
  expect(credentials.create).toHaveBeenCalledWith({ publicKey: 'creation-options' });
  expectPost('passkeys/register/finish', {
    challenge_id: 'register',
    credential: { id: 'signed' },
  });
  expect(await screen.findByText(/Passkey added/)).toBeVisible();
});

it('creates a scoped single-use browser QR and hides expired credentials', async () => {
  const pair = await openAdmin();
  await userEvent.click(pair);
  await userEvent.type(screen.getByLabelText('Device name'), 'Kitchen');
  await userEvent.click(screen.getByLabelText('Allow editing'));
  await userEvent.click(screen.getByLabelText('Studio'));
  await userEvent.type(screen.getByLabelText('Button IDs'), 'mic, camera');
  const qr = 'data:image/svg+xml;base64,PHN2Zy8+';
  request.mockResolvedValueOnce(
    Response.json({
      qr,
      url: 'https://hub/#pair=abc',
      pin: null,
      expires_at: Math.floor(Date.now() / 1000) + 60,
    }),
  );
  await userEvent.click(button('Create QR code'));
  expectPost('pair/open', {
    name: 'Kitchen',
    scopes: ['surface:press', 'surface:edit'],
    profiles: ['studio'],
    buttons: ['mic', 'camera'],
  });
  expect(await screen.findByRole('img')).toHaveAttribute('src', qr);
  vi.setSystemTime(Date.now() + 61000);
  document.dispatchEvent(new Event('visibilitychange'));
  await screen.findByText(/pairing expired/i);
  expect(screen.queryByRole('img')).toBeNull();
});

it('opens an agent PIN window with only the machine ID and agent scope', async () => {
  await userEvent.click(await openAdmin());
  await userEvent.click(screen.getByLabelText('Agent'));
  await userEvent.type(screen.getByLabelText('Machine ID'), 'desk');
  request.mockResolvedValueOnce(
    Response.json({
      qr: null,
      url: null,
      pin: '012345',
      expires_at: Math.floor(Date.now() / 1000) + 180,
    }),
  );
  await userEvent.click(button('Create PIN'));
  expectPost('pair/open', { name: 'desk', scopes: ['agent'], profiles: [], buttons: [] });
  expect(await screen.findByText('012345')).toBeVisible();
});

it('selects individual PC controls without typing IDs', async () => {
  await userEvent.click(await openAdmin());
  await userEvent.type(screen.getByLabelText('Device name'), 'Remote');
  await userEvent.click(screen.getByLabelText('PC'));
  await userEvent.click(screen.getByText('Choose buttons'));
  expect(screen.queryByRole('button', { name: 'mic' })).toBeNull();
  await userEvent.click(button('pc.play'));
  await userEvent.click(button('pc.mute'));
  await userEvent.click(button('pc.play'));
  expect(screen.getByLabelText('Button IDs')).toHaveValue('pc.mute');
});

it('allows restricting browser access to soundboard pads', async () => {
  await userEvent.click(await openAdmin());
  await userEvent.click(screen.getByLabelText('Soundboard'));
  expect(screen.queryByText('Choose buttons')).toBeNull();
  await userEvent.type(screen.getByLabelText('Device name'), 'Stage');
  await userEvent.type(screen.getByLabelText('Button IDs'), 'bell');
  request.mockResolvedValueOnce(
    Response.json({
      qr: 'data:image/svg+xml;base64,PHN2Zy8+',
      url: 'https://hub/#pair=stage',
      pin: null,
      expires_at: Math.floor(Date.now() / 1000) + 60,
    }),
  );
  await userEvent.click(button('Create QR code'));
  expectPost('pair/open', {
    name: 'Stage',
    scopes: ['surface:press'],
    profiles: ['audio'],
    buttons: ['bell'],
  });
  expect(await screen.findByLabelText('Single-use link')).toHaveValue('https://hub/#pair=stage');
});

it('shows telemetry, edits scope restrictions and requires confirmation to revoke', async () => {
  await openAdmin();
  expect(await screen.findByText('Wall tablet')).toBeVisible();
  expect(screen.getAllByText('12 ms').length).toBeGreaterThan(0);
  expect(screen.getAllByText('4 KiB').length).toBeGreaterThan(0);
  await userEvent.click(button('Edit Wall tablet'));
  await userEvent.click(screen.getByLabelText('PC'));
  request
    .mockResolvedValueOnce(empty())
    .mockResolvedValueOnce(Response.json([{ ...tablet, profiles: ['pc'] }]));
  await userEvent.click(button('Save changes'));
  expectPost('devices/update', {
    id: 'tab',
    scopes: ['surface:press'],
    profiles: ['pc'],
    buttons: [],
  });
  await userEvent.click(button('Revoke Wall tablet'));
  expect(paths()).not.toContain('/api/devices/revoke');
  request
    .mockResolvedValueOnce(empty())
    .mockResolvedValueOnce(Response.json([{ ...tablet, revoked: true }]));
  await userEvent.click(button('Revoke access'));
  expectPost('devices/revoke', { id: 'tab' });
  expect(await screen.findByText('Revoked')).toBeVisible();
  expect(screen.queryByRole('button', { name: 'Edit Wall tablet' })).toBeNull();
});
