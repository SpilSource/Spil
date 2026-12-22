import { fireEvent, render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type {
  AssetSources,
  SourceApproval,
  SourceEntry,
  SourcePlan,
  SourceRequest,
} from '$lib/gen';
import Sources from './AssetSources.svelte';

const host = 'cdn.example.org';
const sound: SourceEntry = {
  source: `https://${host}/bell.wav`,
  kind: 'sound',
  hash: `sha256:${'a'.repeat(64)}`,
  size: 504,
};
const icon: SourceEntry = {
  source: 'assets/icons/bell.svg',
  kind: 'icon',
  hash: `sha256:${'b'.repeat(64)}`,
  size: 182,
};
const empty: AssetSources = { approved_hosts: [], entries: [], audit: [] };
const list: AssetSources = {
  approved_hosts: [host],
  entries: [sound, icon],
  audit: ['Resolved bell.wav', 'Denied remote.png'],
};
const change: SourcePlan = {
  before: sound.hash,
  after: `sha256:${'c'.repeat(64)}`,
  size: 610,
  host,
  message: 'Remote file changed',
  blocked: false,
};
const request = vi.fn<typeof fetch>();
const paths = () => request.mock.calls.map(([url]) => url);
const button = (name: string) => screen.getByRole('button', { name });
const source = () => screen.getByLabelText('Path or HTTPS URL');
const kind = () => screen.getByLabelText('Asset kind');
const enter = (value: string) => fireEvent.input(source(), { target: { value } });

async function open(data: AssetSources = empty) {
  request.mockResolvedValueOnce(Response.json(data));
  render(Sources);
  expect(request).not.toHaveBeenCalled();
  expect(screen.queryByText('Asset sources')?.closest('details')?.open).toBe(false);
  await userEvent.click(screen.getByText('Asset sources'));
  await screen.findByLabelText('Path or HTTPS URL');
}

function expectPost(endpoint: string, data: SourceRequest | SourceApproval) {
  const options = request.mock.calls.find(([url]) => url === `/api/sources/${endpoint}`)?.[1];
  expect(options).toMatchObject({ method: 'POST', mode: 'same-origin', redirect: 'error' });
  expect(new Headers(options?.headers).get('X-Spil-CSRF')).toBe('1');
  expect(typeof options?.body === 'string' && JSON.parse(options.body)).toEqual(data);
}

beforeEach(() => {
  vi.stubGlobal('fetch', request);
});
afterEach(() => {
  vi.unstubAllGlobals();
  request.mockReset();
});

it('loads hosts, vendored sources and audit only on expansion, with hub-only previews', async () => {
  await open(list);
  expect(screen.getByText(host)).toBeInTheDocument();
  expect(screen.getByText(sound.source)).toBeInTheDocument();
  expect(screen.getByText(icon.source)).toBeInTheDocument();
  for (const line of list.audit) expect(screen.getByText(line)).toBeInTheDocument();
  expect(screen.queryByRole('link')).toBeNull();
  expect(screen.getByRole('img')).toHaveAttribute(
    'src',
    `/assets/sha256/${'b'.repeat(64)}/128.png`,
  );
  expect(document.querySelector('audio')).toHaveAttribute(
    'src',
    `/assets/sha256/${'a'.repeat(64)}`,
  );
  expect(document.querySelector('audio')).toHaveAttribute('preload', 'none');
  expect(paths()).toEqual(['/api/sources']);
});

it('plans offline, requires consent for the named host, then resolves only on request', async () => {
  await open();
  await enter(sound.source);
  await userEvent.selectOptions(kind(), 'sound');
  const plan: SourcePlan = {
    before: null,
    after: null,
    size: null,
    host,
    blocked: true,
    message: 'Approval required',
  };
  const data: SourceRequest = {
    source: sound.source,
    kind: 'sound',
    refresh: false,
    expected: null,
  };
  request.mockResolvedValueOnce(Response.json(plan));
  await userEvent.click(button('Plan offline'));
  expectPost('plan', data);
  expect(await screen.findByText(plan.message)).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Resolve' })).toBeNull();
  await userEvent.click(button('Approve host'));
  const dialog = within(screen.getByRole('dialog'));
  expect(dialog.getByText(host)).toBeInTheDocument();
  expect(dialog.getByText(/hub.*IP address/i)).toBeInTheDocument();
  await userEvent.click(dialog.getByRole('button', { name: 'Cancel' }));
  expect(paths()).toEqual(['/api/sources', '/api/sources/plan']);

  const approved: AssetSources = { ...empty, approved_hosts: [host] };
  request
    .mockResolvedValueOnce(new Response(null, { status: 204 }))
    .mockResolvedValueOnce(Response.json(approved));
  await userEvent.click(button('Approve host'));
  await userEvent.click(button('Confirm approval'));
  expectPost('approve', { host });
  expect(paths()).toEqual([
    '/api/sources',
    '/api/sources/plan',
    '/api/sources/approve',
    '/api/sources',
  ]);
  request.mockResolvedValueOnce(
    Response.json({ ...plan, blocked: false, message: 'Needs resolve' }),
  );
  await userEvent.click(button('Plan offline'));
  expect(paths()).not.toContain('/api/sources/apply');
  request
    .mockResolvedValueOnce(Response.json(sound))
    .mockResolvedValueOnce(
      Response.json({ ...approved, entries: [sound], audit: ['Resolved bell'] }),
    );
  await userEvent.click(button('Resolve'));
  expectPost('apply', data);
  expect(await screen.findByText('Resolved bell')).toBeInTheDocument();
  expect(screen.getByText(sound.hash)).toBeInTheDocument();
});

it('resolves a path on the hub and copies the full resulting hash', async () => {
  const user = userEvent.setup();
  await open();
  await enter(icon.source);
  await user.selectOptions(kind(), 'icon');
  const plan: SourcePlan = {
    before: null,
    after: icon.hash,
    size: icon.size,
    host: null,
    blocked: false,
    message: 'New icon',
  };
  const data: SourceRequest = {
    source: icon.source,
    kind: icon.kind,
    refresh: false,
    expected: null,
  };
  request.mockResolvedValueOnce(Response.json(plan));
  await user.click(button('Plan offline'));
  expectPost('plan', data);
  expect(screen.queryByRole('button', { name: 'Check refresh' })).toBeNull();
  request
    .mockResolvedValueOnce(Response.json(icon))
    .mockResolvedValueOnce(Response.json({ ...empty, entries: [icon] }));
  await user.click(button('Resolve'));
  expectPost('apply', { ...data, expected: icon.hash });
  await user.click(button('Copy hash'));
  expect(await navigator.clipboard.readText()).toBe(icon.hash);
});

it('shows a refresh diff before applying the exact reviewed hash, invalidating it on edits', async () => {
  await open(list);
  await userEvent.click(button(`Review ${sound.source}`));
  expect(source()).toHaveValue(sound.source);
  expect(kind()).toHaveValue('sound');
  expect(paths()).toEqual(['/api/sources']);
  const data: SourceRequest = {
    source: sound.source,
    kind: sound.kind,
    refresh: true,
    expected: null,
  };
  request.mockResolvedValueOnce(Response.json(change));
  await userEvent.click(button('Check refresh'));
  expectPost('plan', data);
  const diff = within(screen.getByRole('region', { name: 'Refresh plan' }));
  expect(diff.getByText(sound.hash)).toBeInTheDocument();
  expect(diff.getByText(String(change.after))).toBeInTheDocument();
  expect(diff.getByText(/610 bytes/)).toBeInTheDocument();
  expect(paths()).toEqual(['/api/sources', '/api/sources/plan']);
  await userEvent.selectOptions(kind(), 'image');
  expect(screen.queryByRole('button', { name: 'Apply refresh' })).toBeNull();
  await userEvent.selectOptions(kind(), 'sound');
  expect(screen.queryByRole('button', { name: 'Apply refresh' })).toBeNull();
  request.mockResolvedValueOnce(Response.json(change));
  await userEvent.click(button('Check refresh'));
  await enter('assets/bell.wav');
  expect(screen.queryByRole('button', { name: 'Apply refresh' })).toBeNull();
  await enter(sound.source);
  request.mockResolvedValueOnce(Response.json(change));
  await userEvent.click(button('Check refresh'));
  request.mockResolvedValueOnce(new Response(null, { status: 409 }));
  await userEvent.click(button('Apply refresh'));
  expectPost('apply', { ...data, expected: change.after });
  expect(await screen.findByRole('alert')).toHaveTextContent(/plan again/i);
  expect(screen.queryByRole('button', { name: 'Apply refresh' })).toBeNull();
  expect(screen.getByText(sound.hash)).toBeInTheDocument();
});

it('offers no approval or fetch for insecure, private or credentialed URLs', async () => {
  await open();
  for (const url of [
    'http://cdn.example.org/file',
    'https://localhost/a',
    'https://printer.local/a',
    'https://printer.lan/a',
    'https://printer.internal/a',
    'https://printer.home.arpa/a',
    'https://bad..example.org/a',
    'https://cdn.example.org/a#fragment',
    'https://127.1/a',
    'https://10.0.0.1/a',
    'https://[::1]/a',
    'https://user@cdn.example.org/a',
  ]) {
    await enter(url);
    expect(screen.queryByRole('button', { name: 'Approve host' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Check refresh' })).toBeNull();
  }
  expect(paths()).toEqual(['/api/sources']);
});

it('does not apply a blocked or incomplete refresh or load a malformed preview', async () => {
  await open({ ...list, entries: [sound, { ...icon, hash: 'sha256:../../api/session' }] });
  expect(screen.queryByRole('img')).toBeNull();
  await userEvent.click(button(`Review ${sound.source}`));
  for (const plan of [
    { ...change, blocked: true },
    { ...change, after: null },
    { ...change, after: 'sha256:invalid' },
  ]) {
    request.mockResolvedValueOnce(Response.json(plan));
    await userEvent.click(button('Check refresh'));
    expect(screen.queryByRole('button', { name: 'Apply refresh' })).toBeNull();
  }
  expect(paths()).not.toContain('/api/sources/apply');
});

it('retains the applied hash and hub preview when the subsequent audit reload fails', async () => {
  await open(list);
  await userEvent.click(button(`Review ${sound.source}`));
  const updated: SourceEntry = { ...sound, hash: `sha256:${'c'.repeat(64)}`, size: 610 };
  request
    .mockResolvedValueOnce(Response.json(change))
    .mockResolvedValueOnce(Response.json(updated))
    .mockResolvedValueOnce(new Response(null, { status: 503 }));
  await userEvent.click(button('Check refresh'));
  await userEvent.click(button('Apply refresh'));
  expect(await screen.findByRole('alert')).toHaveTextContent(/reload/i);
  await enter(icon.source);
  expect(screen.queryByText(sound.hash)).toBeNull();
  expect(screen.getByText(updated.hash)).toBeInTheDocument();
  expect(document.querySelector('audio')).toHaveAttribute(
    'src',
    `/assets/sha256/${'c'.repeat(64)}`,
  );
  request.mockResolvedValueOnce(
    Response.json({ ...list, entries: [updated], audit: ['Refreshed bell'] }),
  );
  await userEvent.click(button('Reload list'));
  expect(await screen.findByText('Refreshed bell')).toBeInTheDocument();
  expect(screen.queryByRole('alert')).toBeNull();
});
