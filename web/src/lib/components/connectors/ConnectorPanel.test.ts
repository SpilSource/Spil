import { fireEvent, render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it, vi } from 'vitest';
import type { Config, ConfigPlan, ConfigView, ConnectorPage, ConnectorStatus } from '$lib/gen';
import ConnectorPanel from './ConnectorPanel.svelte';

const request = vi.fn<typeof fetch>();
const button = (name: string) => screen.getByRole('button', { name });
const click = (name: string) => userEvent.click(button(name));
const enter = (name: string, value: string) =>
  fireEvent.input(screen.getByLabelText(name), { target: { value } });
const saved: ConfigView = {
  revision: 'original',
  config: { buttons: { mic: { id: 'mic', label: 'Microphone' } } },
  error: null,
  undo: false,
  actions: {},
  keys: [],
};
const plan: ConfigPlan = {
  base: saved.revision,
  changes: [{ path: 'connectors/ha', after: { id: 'ha' } }],
  errors: [],
  assets: [],
  token: 'reviewed',
};
const statuses: ConnectorStatus[] = [
  { id: 'ha', online: true, actions: 3, keys: 104 },
  { id: 'room', online: false, actions: 0, keys: 0 },
];

async function open(config: Config = saved.config) {
  vi.stubGlobal('fetch', request);
  request.mockImplementation((url) => {
    if (url === '/api/config') return Promise.resolve(Response.json({ ...saved, config }));
    if (url === '/api/connectors') return Promise.resolve(Response.json(statuses));
    throw new Error('Unexpected request');
  });
  render(ConnectorPanel);
  expect(request).not.toHaveBeenCalled();
  await userEvent.click(screen.getByText('Connectors and machine groups'));
  expect(await screen.findByRole('button', { name: 'Add connector' })).toBeEnabled();
}

function expectPost(endpoint: string, data: object) {
  const options = request.mock.calls.findLast(([url]) => url === `/api/${endpoint}`)?.[1];
  expect(options).toMatchObject({ method: 'POST', mode: 'same-origin', redirect: 'error' });
  expect(new Headers(options?.headers).get('X-Spil-CSRF')).toBe('1');
  expect(typeof options?.body === 'string' && JSON.parse(options.body)).toEqual(data);
}

afterEach(() => {
  vi.unstubAllGlobals();
  request.mockReset();
});

it('keeps vault values out of the config and applies the exact reviewed draft and revision', async () => {
  await open();
  await click('Set secret');
  await enter('Secret name', 'ha_token');
  const password = screen.getByLabelText('Secret value');
  expect(password).toHaveAttribute('type', 'password');
  await enter('Secret value', ' keep spaces ');
  request.mockResolvedValueOnce(new Response(null, { status: 204 }));
  await click('Store secret');
  expect(password).toHaveValue('');
  expectPost('connectors/secret', { name: 'ha_token', value: ' keep spaces ' });
  expect(button('Plan changes')).toBeDisabled();
  await click('Add connector');
  await enter('Connector ID', 'ha');
  await enter('URL', 'https://home.example');
  await enter('Token secret name', 'invalid token');
  expect(button('Save connector')).toBeDisabled();
  await enter('Token secret name', 'ha_token');
  expect(button('Save connector')).toBeDisabled();
  await enter('URL', 'wss://home.example/api/websocket?token=literal');
  expect(button('Save connector')).toBeDisabled();
  await enter('URL', 'wss://home.example/api/websocket');
  await click('Save connector');
  const config: Config = {
    ...saved.config,
    connectors: {
      ha: {
        id: 'ha',
        type: 'home_assistant',
        url: 'wss://home.example/api/websocket',
        token: { secret: 'ha_token' },
      },
    },
  };
  request.mockResolvedValueOnce(Response.json(plan));
  await click('Plan changes');
  expectPost('config/plan', { base: 'original', config });
  expect(within(screen.getByRole('dialog')).getByText('connectors/ha')).toBeInTheDocument();
  await enter('Commit message', '  Connect the house  ');
  request.mockResolvedValueOnce(Response.json({ ...saved, config, revision: 'second' }));
  await click('Apply changes');
  expectPost('config/apply', {
    base: 'original',
    config,
    token: 'reviewed',
    message: 'Connect the house',
  });
  expect(button('Plan changes')).toBeDisabled();
  expect(screen.queryByRole('dialog')).toBeNull();
  await click('Delete connector ha');
  request.mockResolvedValueOnce(new Response(null, { status: 409 }));
  await click('Plan changes');
  expectPost('config/plan', { base: 'second', config: saved.config });
  expect(screen.getByRole('alert')).toHaveTextContent(/reload/i);
  expect(button('Plan changes')).toBeDisabled();
});

it('clears a rejected secret without displaying the value or submitting it again', async () => {
  await open();
  await click('Set secret');
  await enter('Secret name', 'hook');
  await enter('Secret value', 'sensitive');
  request.mockResolvedValueOnce(new Response('sensitive', { status: 422 }));
  await click('Store secret');
  expect(screen.getByLabelText('Secret value')).toHaveValue('');
  expect(screen.getByRole('alert')).not.toHaveTextContent('sensitive');
  expect(button('Store secret')).toBeDisabled();
});

it('edits webhook references, creates an external connector, and stages group changes together', async () => {
  await open({
    connectors: {
      hook: {
        type: 'webhook',
        id: 'hook',
        url: 'https://notify.example',
        secrets: [{ secret: 'old' }],
      },
    },
    machines: {
      lab: { id: 'lab', members: ['linux'], notes: 'Keep me' },
      spare: { id: 'spare', members: ['x'] },
    },
  });
  await click('Edit connector hook');
  await enter('Secret reference 1', 'new');
  await click('Add secret reference');
  await enter('Secret reference 2', 'other');
  await click('Save connector');
  await click('Add connector');
  await userEvent.selectOptions(screen.getByLabelText('Connector type'), 'external');
  await enter('Connector ID', 'hook');
  await enter('Token secret name', 'bridge_token');
  expect(button('Save connector')).toBeDisabled();
  await enter('Connector ID', 'bridge');
  await click('Save connector');
  await click('Edit group lab');
  expect(screen.getByLabelText('Notes')).toHaveValue('Keep me');
  await enter('Notes', 'Keep me\nSecond line');
  await enter('Machine IDs', 'linux, windows');
  await click('Save group');
  await click('Delete group spare');
  await click('Add machine group');
  await enter('Group ID', 'office');
  await enter('Machine IDs', 'desktop,desktop');
  expect(button('Save group')).toBeDisabled();
  await enter('Machine IDs', 'desktop');
  await click('Save group');
  request.mockResolvedValueOnce(Response.json({ ...plan, errors: ['Check member IDs'] }));
  await click('Plan changes');
  expectPost('config/plan', {
    base: 'original',
    config: {
      connectors: {
        hook: {
          id: 'hook',
          type: 'webhook',
          url: 'https://notify.example',
          secrets: [{ secret: 'new' }, { secret: 'other' }],
        },
        bridge: { id: 'bridge', type: 'external', token: { secret: 'bridge_token' } },
      },
      machines: {
        lab: { id: 'lab', members: ['linux', 'windows'], notes: 'Keep me\nSecond line' },
        office: { id: 'office', members: ['desktop'] },
      },
    },
  });
  expect(screen.getByRole('alert')).toHaveTextContent('Check member IDs');
  expect(screen.queryByRole('button', { name: 'Apply changes' })).toBeNull();
  await click('Back to editor');
  await click('Discard draft and reload');
  expect(button('Edit group spare')).toBeEnabled();
  expect(button('Plan changes')).toBeDisabled();
});

it('preserves wake targets by member, isolates canceled edits and rejects mismatched plans', async () => {
  const target = { mac: '00:01:02:03:04:05', destination: '192.168.1.255:9' };
  await open();
  await click('Add connector');
  await enter('Connector ID', 'wake');
  await userEvent.selectOptions(screen.getByLabelText('Connector type'), 'wake_on_lan');
  await enter('Member ID 1', 'desk');
  await enter('MAC address 1', target.mac);
  await enter('Destination 1', target.destination);
  await click('Add wake target');
  await enter('Member ID 2', 'desk');
  await enter('MAC address 2', target.mac);
  await enter('Destination 2', target.destination);
  expect(button('Save connector')).toBeDisabled();
  await enter('Member ID 2', 'studio');
  await click('Save connector');
  await click('Edit connector wake');
  await enter('Destination 1', 'other');
  await click('Cancel');
  request.mockResolvedValueOnce(Response.json({ ...plan, base: 'stale' }));
  await click('Plan changes');
  expectPost('config/plan', {
    base: 'original',
    config: {
      ...saved.config,
      connectors: {
        wake: { id: 'wake', type: 'wake_on_lan', members: { desk: target, studio: target } },
      },
    },
  });
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(button('Plan changes')).toBeDisabled();
});

it('shows live status, pages by 50 and resets the offset for an encoded entity search', async () => {
  await open();
  expect(screen.getByText(/Online · 3 actions · 104 keys/)).toBeInTheDocument();
  expect(screen.getByText(/Offline · 0 actions · 0 keys/)).toBeInTheDocument();
  const page: ConnectorPage = {
    keys: [{ key: 'light.desk', title: 'Desk lamp', ty: { type: 'entity', domain: 'light' } }],
    total: 51,
  };
  request.mockResolvedValueOnce(Response.json(page));
  await click('Catalog for ha');
  expect(request.mock.calls.at(-1)?.[0]).toBe('/api/connectors/catalog?id=ha&query=&offset=0');
  expect(screen.getByText('light.desk')).toBeInTheDocument();
  expect(screen.getByText(/Desk lamp/)).toBeInTheDocument();
  expect(button('Previous')).toBeDisabled();
  request.mockResolvedValueOnce(Response.json(page));
  await click('Next');
  expect(request.mock.calls.at(-1)?.[0]).toBe('/api/connectors/catalog?id=ha&query=&offset=50');
  expect(button('Next')).toBeDisabled();
  await enter('Search entities', 'co2 & pm');
  request.mockResolvedValueOnce(Response.json({ keys: [], total: 0 }));
  await click('Search');
  expect(request.mock.calls.at(-1)?.[0]).toBe(
    '/api/connectors/catalog?id=ha&query=co2+%26+pm&offset=0',
  );
  expect(screen.getByText('No matching entities.')).toBeInTheDocument();
  expect(screen.queryByText('light.desk')).toBeNull();
});

it('clears stale catalog results after a failed search and refreshes status independently of edits', async () => {
  await open({ machines: { lab: { id: 'lab', members: ['linux'] } } });
  await click('Delete group lab');
  request.mockResolvedValueOnce(
    Response.json({ keys: [{ key: 'light.desk', ty: { type: 'bool' } }], total: 1 }),
  );
  await click('Catalog for ha');
  expect(screen.getByText('light.desk')).toBeInTheDocument();
  await enter('Search entities', 'sensor');
  request.mockResolvedValueOnce(new Response(null, { status: 503 }));
  await click('Search');
  expect(screen.getByRole('alert')).toHaveTextContent(/catalog/i);
  expect(screen.queryByText('light.desk')).toBeNull();
  await click('Close');
  request.mockResolvedValueOnce(new Response(null, { status: 503 }));
  await click('Refresh status');
  expect(screen.getByRole('alert')).toHaveTextContent(/status/i);
  expect(screen.queryByText(/Online · 3 actions/)).toBeNull();
  await click('Refresh status');
  expect(button('Catalog for ha')).toBeEnabled();
  expect(button('Plan changes')).toBeEnabled();
  expect(screen.queryByRole('button', { name: 'Edit group lab' })).toBeNull();
});
