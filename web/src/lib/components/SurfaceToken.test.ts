import { fireEvent, render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it, vi } from 'vitest';
import type { PairOptions, SurfaceTokenInfo } from '$lib/gen';
import SurfaceToken from './SurfaceToken.svelte';

const info: SurfaceTokenInfo = {
  id: 'surface-1',
  token: 'secret-for-external-surface',
  fingerprint: 'ab'.repeat(32),
};
const button = (name: string) => screen.getByRole('button', { name });
const field = (name: string) => screen.getByRole('textbox', { name });

async function open() {
  const user = userEvent.setup();
  const request = vi.fn<typeof fetch>();
  const refresh = vi.fn<() => Promise<void>>().mockResolvedValue(undefined);
  vi.stubGlobal('fetch', request);
  render(SurfaceToken, { refresh });
  await user.click(button('New surface token'));
  expect(button('Generate token')).toBeDisabled();
  await user.type(field('Surface name'), '  Desk keys  ');
  return { user, request, refresh };
}

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it('issues press-only access for the listed IDs and lets the admin copy the token once shown', async () => {
  const { user, request, refresh } = await open();
  expect(screen.getByText('surface:press')).toBeInTheDocument();
  expect(screen.queryByRole('checkbox')).toBeNull();
  await user.type(field('Profile IDs'), 'studio, pc studio');
  await user.type(field('Button IDs'), 'mic, pc.play, mic');
  request.mockResolvedValueOnce(Response.json(info));
  await user.click(button('Generate token'));

  expect(request).toHaveBeenCalledTimes(1);
  const [url, options] = request.mock.calls[0] ?? [];
  expect(url).toBe('/api/surfaces/token');
  expect(options).toMatchObject({ method: 'POST', mode: 'same-origin', redirect: 'error' });
  expect(new Headers(options?.headers).get('X-Spil-CSRF')).toBe('1');
  expect(typeof options?.body === 'string' && JSON.parse(options.body)).toEqual({
    name: 'Desk keys',
    scopes: ['surface:press'],
    profiles: ['studio', 'pc'],
    buttons: ['mic', 'pc.play'],
  } satisfies PairOptions);
  expect(refresh).toHaveBeenCalledTimes(1);
  expect(screen.getByText(`wss://${location.host}/surface`)).toBeInTheDocument();
  expect(screen.getByText(info.fingerprint)).toBeInTheDocument();
  expect(screen.getByText(info.token)).toBeInTheDocument();
  expect(screen.getByText(/shown only once/i)).toBeInTheDocument();
  await user.click(button('Copy token'));
  expect(await navigator.clipboard.readText()).toBe(info.token);
  expect(screen.getByRole('status')).toHaveTextContent(/copied/i);
  await user.click(button('Done'));
  expect(screen.queryByRole('dialog')).toBeNull();
  await user.click(button('New surface token'));
  expect(screen.queryByText(info.token)).toBeNull();
  expect(field('Surface name')).toHaveValue('');
  expect(field('Profile IDs')).toHaveValue('');
  expect(field('Button IDs')).toHaveValue('');
});

it('rejects separator-only restrictions and allows explicitly blank filters', async () => {
  const { user, request } = await open();
  expect(screen.getByText(/leave.*blank.*all/i)).toBeInTheDocument();
  for (const label of ['Profile IDs', 'Button IDs']) {
    await user.type(field(label), ', ,');
    await user.click(button('Generate token'));
    expect(screen.getByRole('alert')).toHaveTextContent(/enter.*IDs/i);
    await user.clear(field(label));
  }
  expect(request).not.toHaveBeenCalled();
  request.mockResolvedValueOnce(Response.json(info));
  await user.click(button('Generate token'));
  const body = request.mock.calls[0]?.[1]?.body;
  expect(typeof body === 'string' && JSON.parse(body)).toEqual({
    name: 'Desk keys',
    scopes: ['surface:press'],
    profiles: [],
    buttons: [],
  } satisfies PairOptions);
  await fireEvent(screen.getByRole('dialog'), new Event('cancel', { cancelable: true }));
  expect(screen.queryByText(info.token)).toBeNull();
});

it('blocks duplicate submissions, handles rate limits and allows retry without losing the filters', async () => {
  const { user, request, refresh } = await open();
  await user.type(field('Profile IDs'), 'studio');
  let reply: ((response: Response) => void) | undefined;
  request.mockReturnValueOnce(
    new Promise((resolve) => {
      reply = resolve;
    }),
  );
  const generate = button('Generate token');
  await user.click(generate);
  expect(generate).toBeDisabled();
  await user.click(generate);
  expect(request).toHaveBeenCalledTimes(1);
  reply?.(new Response(null, { status: 429 }));
  expect(await screen.findByRole('alert')).toHaveTextContent(/too many attempts/i);
  expect(refresh).not.toHaveBeenCalled();
  expect(field('Profile IDs')).toHaveValue('studio');
  request.mockResolvedValueOnce(Response.json(info));
  await user.click(button('Generate token'));
  expect(screen.getByText(info.token)).toBeInTheDocument();
  expect(screen.queryByRole('alert')).toBeNull();
});

it('keeps the token available for manual copy if device refresh and clipboard access fail', async () => {
  const { user, request, refresh } = await open();
  request.mockResolvedValueOnce(Response.json(info));
  refresh.mockRejectedValueOnce(new Error('offline'));
  vi.spyOn(navigator.clipboard, 'writeText').mockRejectedValueOnce(new Error('denied'));
  await user.click(button('Generate token'));
  expect(await screen.findByRole('alert')).toHaveTextContent(/refresh/i);
  await user.click(button('Copy token'));
  expect(screen.getByText(/manually/i)).toBeInTheDocument();
  expect(screen.getByText(info.token)).toBeInTheDocument();
  expect(request).toHaveBeenCalledTimes(1);
});
