import { fireEvent, render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { createRawSnippet } from 'svelte';
import { afterEach, expect, it, vi } from 'vitest';
import type { ConfigView, InputField, TemplateInfo, TemplateReview } from '$lib/gen';
import Admin from '../Admin.svelte';
import TemplatePanel from './TemplatePanel.svelte';

const request = vi.fn<typeof fetch>();
const button = (name: string) => screen.getByRole('button', { name });
const click = (name: string) => userEvent.click(button(name));
const enter = (name: string, value: string) =>
  fireEvent.input(screen.getByLabelText(name), { target: { value } });
const select = (name: string, value: string) =>
  userEvent.selectOptions(screen.getByLabelText(name), value);
const source = 'github:music/studio@main#live';
const hash = `sha256:${'a'.repeat(64)}`;
const saved: ConfigView = {
  revision: 'original',
  config: {
    profiles: { studio: { id: 'studio', home: 'main' } },
    buttons: { mic: { id: 'mic', icon: { asset: hash } } },
    connectors: {
      ha: { id: 'ha', type: 'home_assistant', url: 'wss://ha.example', token: { secret: 'ha' } },
    },
  },
  error: null,
  undo: false,
  actions: {},
  keys: [{ key: 'obs.streaming', ty: { type: 'bool' } }],
};
const field = (kind: string): InputField => ({ kind, choices: [], description: '' });
const info: TemplateInfo = {
  name: 'live',
  version: '1.2.0',
  commit: 'b'.repeat(40),
  connectors: { obs: '^1.0' },
  inputs: { level: { ...field('number'), default: 0, description: 'Volume adjustment' } },
};
const review: TemplateReview = {
  plan: {
    base: saved.revision,
    token: 'reviewed',
    changes: [{ path: '/buttons/mic', before: 'Old label', after: 'New label' }],
    errors: [],
    assets: ['assets/mic.png'],
  },
  effects: [
    {
      button: 'desk',
      call: { connector: 'ha', action: 'call_service' },
      side_effect: 'network',
      changed: true,
    },
    {
      button: 'mic',
      call: { connector: 'obs', action: 'mute' },
      side_effect: 'local',
      changed: false,
    },
    {
      button: 'launch',
      call: { connector: 'pc', action: 'run', params: { command: 'start-live' } },
      side_effect: 'shell',
      changed: true,
    },
  ],
};

async function open(config = saved.config) {
  vi.stubGlobal('fetch', request);
  request.mockResolvedValueOnce(Response.json({ ...saved, config }));
  render(TemplatePanel);
  expect(request).not.toHaveBeenCalled();
  await userEvent.click(screen.getByText('Templates'));
  expect(request.mock.calls[0]?.[0]).toBe('/api/config');
  expect(await screen.findByLabelText('Template source')).toBeEnabled();
}

function expectPost(endpoint: string, data: object) {
  const options = request.mock.calls.findLast(([url]) => url === `/api/templates/${endpoint}`)?.[1];
  expect(options).toMatchObject({ method: 'POST', mode: 'same-origin', redirect: 'error' });
  expect(new Headers(options?.headers).get('X-Spil-CSRF')).toBe('1');
  expect(typeof options?.body === 'string' && JSON.parse(options.body)).toEqual(data);
}

async function inspect(inputs = info.inputs) {
  await enter('Template source', source);
  request.mockResolvedValueOnce(Response.json({ ...info, inputs }));
  await click('Inspect template');
  expectPost('inspect', { source });
}

async function plan(result = review) {
  request.mockResolvedValueOnce(Response.json(result));
  await click('Plan template');
}

afterEach(() => {
  vi.unstubAllGlobals();
  request.mockReset();
});

it('only exposes templates in secured HTTPS admin sessions', async () => {
  vi.stubGlobal('fetch', request);
  request.mockResolvedValueOnce(Response.json([]));
  const session = { secured: true, insecure: true, device: null, fingerprint: '', passkeys: false };
  const exit = createRawSnippet(() => ({ render: () => '<button>Sign out</button>' }));
  const admin = render(Admin, { session, exit });
  expect(screen.queryByText('Templates')).toBeNull();
  await admin.rerender({ session: { ...session, insecure: false }, exit });
  expect(screen.getByText('Templates')).toBeInTheDocument();
  await admin.rerender({ session: { ...session, insecure: false, secured: false }, exit });
  expect(screen.queryByText('Templates')).toBeNull();
});

it('offers resolved assets and requires a relative domain.object_id for entities', async () => {
  await open({});
  await inspect({ icon: field('asset'), lamp: field('entity') });
  request.mockResolvedValueOnce(
    Response.json({
      entries: [{ source: 'assets/mic.png', kind: 'icon', hash, size: 1024 }],
      approved_hosts: [],
      audit: [],
    }),
  );
  await click('Load asset sources');
  expect(request.mock.calls.at(-1)?.[0]).toBe('/api/sources');
  await select('icon', hash);
  await enter('lamp', 'ha.light.desk');
  expect(button('Plan template')).toBeDisabled();
  expect(screen.getByRole('alert')).toHaveTextContent('domain.object_id');
  await enter('lamp', 'light.desk');
  expect(button('Plan template')).toBeEnabled();
});

it('plans typed inputs against the inspected commit and approves only changed effect indices', async () => {
  await open();
  await inspect({
    ...info.inputs,
    caption: field('string'),
    mute: { ...field('bool'), default: true },
    scene: { ...field('enum'), choices: ['Live', 'Break'] },
    active: field('state'),
    lamp: field('entity'),
    icon: field('asset'),
  });
  expect(screen.getByText(/1\.2\.0/)).toBeInTheDocument();
  expect(screen.getByText(info.commit)).toBeInTheDocument();
  expect(screen.getByText(/obs.*\^1\.0/)).toBeInTheDocument();
  expect(screen.getByText('Volume adjustment')).toBeInTheDocument();
  expect(screen.getByLabelText('level')).toHaveValue(0);
  expect(button('Plan template')).toBeDisabled();
  await enter('level', '-2.5');
  await enter('caption', 'Live desk');
  await userEvent.click(screen.getByLabelText('mute'));
  await select('scene', 'Break');
  await select('active', 'obs.streaming');
  await select('icon', hash);
  await enter('Search entities', 'desk & chair');
  request.mockResolvedValueOnce(
    Response.json({
      keys: [{ key: 'ha.light.desk', title: 'Desk lamp', ty: { type: 'bool' } }],
      total: 1,
    }),
  );
  await click('Search');
  expect(request.mock.calls.at(-1)?.[0]).toBe(
    '/api/connectors/catalog?id=ha&query=desk+%26+chair&offset=0',
  );
  await click('Use light.desk');
  await plan();
  const draft = {
    base: saved.revision,
    source,
    name: info.name,
    commit: info.commit,
    mode: 'linked',
    inputs: {
      level: -2.5,
      caption: 'Live desk',
      mute: false,
      scene: 'Break',
      active: 'obs.streaming',
      lamp: 'light.desk',
      icon: hash,
    },
  };
  expectPost('plan', draft);
  expect(screen.getByText('/buttons/mic')).toBeInTheDocument();
  expect(screen.getByText(/Old label/)).toBeInTheDocument();
  expect(screen.getByText(/New label/)).toBeInTheDocument();
  expect(screen.getByText('assets/mic.png')).toBeInTheDocument();
  expect(screen.getByText(/start-live/)).toBeInTheDocument();
  expect(screen.getByText(/mic.*local.*unchanged/i)).toBeInTheDocument();
  expect(screen.getAllByRole('checkbox', { name: /Approve/ })).toHaveLength(2);
  const approve = (name: RegExp) => userEvent.click(screen.getByRole('checkbox', { name }));
  await approve(/Approve.*pc.*run/);
  expect(button('Apply template')).toBeDisabled();
  await approve(/Approve.*ha.*call_service/);
  request
    .mockResolvedValueOnce(new Response(null, { status: 204 }))
    .mockResolvedValueOnce(Response.json(saved));
  await click('Apply template');
  expectPost('apply', { request: draft, approved: [0, 2], token: review.plan.token });
  expect(request.mock.calls.at(-1)?.[0]).toBe('/api/config');
  expect(screen.queryByText('Apply template')).toBeNull();
  expect(screen.getByRole('status')).toHaveTextContent(/applied/i);
});

it('drops approvals on replan and discards a review on input, mode or source edits', async () => {
  await open();
  await inspect();
  await plan();
  const approval = () => screen.getByRole('checkbox', { name: /Approve.*pc/ });
  await userEvent.click(approval());
  await plan();
  expect(approval()).not.toBeChecked();
  await enter('level', '');
  expect(screen.queryByText('Apply template')).toBeNull();
  expect(button('Plan template')).toBeDisabled();
  await enter('level', '3');
  await plan();
  await select('Installation', 'ejected');
  expect(screen.queryByText('Apply template')).toBeNull();
  await plan();
  expectPost('plan', {
    base: saved.revision,
    source,
    name: info.name,
    commit: info.commit,
    mode: 'ejected',
    inputs: { level: 3 },
  });
  await enter('Template source', `${source}-v2`);
  expect(screen.queryByText('Apply template')).toBeNull();
  expect(screen.queryByText('Plan template')).toBeNull();
});

it('updates from saved inputs and ejects from the lock without reusing the inspected update', async () => {
  const link = { source, inputs: { level: 4, removed: true } };
  const commit = 'a'.repeat(40);
  const lock = { commit, upstream: {} };
  await open({ templates: { live: link }, template_locks: { live: lock } });
  expect(screen.getByText(commit)).toBeInTheDocument();
  request.mockResolvedValueOnce(Response.json(info));
  await click('Check update for live');
  expectPost('inspect', { source });
  expect(screen.getByLabelText('level')).toHaveValue(4);
  await plan();
  expectPost('plan', {
    base: saved.revision,
    source,
    name: 'live',
    commit: info.commit,
    mode: 'linked',
    inputs: { level: 4 },
  });
  request.mockResolvedValueOnce(Response.json({ ...review, effects: [] }));
  await click('Eject live');
  expectPost('plan', { base: saved.revision, ...link, name: 'live', commit, mode: 'eject' });
  expect(button('Apply template')).toBeEnabled();
  request.mockResolvedValueOnce(new Response(null, { status: 409 }));
  await click('Apply template');
  expect(screen.getByRole('alert')).toHaveTextContent(/conflict.*reload/i);
  expect(screen.queryByText('Apply template')).toBeNull();
  expect(button('Eject live')).toBeDisabled();
  request.mockResolvedValueOnce(Response.json(saved));
  await click('Reload templates');
  expect(screen.queryByRole('alert')).toBeNull();
});

it('blocks invalid plans and rejects mismatched revisions', async () => {
  await open();
  await inspect();
  await plan({
    ...review,
    plan: { ...review.plan, errors: ['Conflict: overridden button disappeared'] },
    effects: [],
  });
  expect(screen.getByRole('alert')).toHaveTextContent('overridden button disappeared');
  expect(button('Apply template')).toBeDisabled();
  await plan({ ...review, plan: { ...review.plan, base: 'stale' } });
  expect(screen.getByRole('alert')).toHaveTextContent(/reload/i);
  expect(screen.queryByText('Apply template')).toBeNull();
  expect(button('Plan template')).toBeDisabled();
});

it('exports and downloads the returned YAML as text and clears it on edit', async () => {
  await open();
  await userEvent.click(screen.getByText('Export profile'));
  await select('Profile', 'studio');
  await enter('Export name', 'my-show');
  const files = { 'template.yaml': 'name: my-show\n', 'pages/live.yaml': 'title: <Live> & #é\n' };
  request.mockResolvedValueOnce(Response.json(files));
  await click('Export template');
  expectPost('export', { profile: 'studio', name: 'my-show' });
  for (const [path, yaml] of Object.entries(files)) {
    expect(screen.getByText(yaml.trim())).toBeInTheDocument();
    const link = screen.getByRole('link', { name: `Download ${path}` });
    expect(link).toHaveAttribute('download', path.split('/').at(-1));
    expect(decodeURIComponent(link.getAttribute('href')?.split(',')[1] ?? '')).toBe(yaml);
  }
  await enter('Export name', 'another');
  expect(screen.queryByText('name: my-show')).toBeNull();
});
