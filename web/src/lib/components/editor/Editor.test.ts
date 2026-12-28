import { fireEvent, render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { createRawSnippet } from 'svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type { Config, ConfigPlan, ConfigView } from '$lib/gen';
import Editor from './Editor.svelte';

const request = vi.fn<typeof fetch>();
const exit = createRawSnippet(() => ({ render: () => '<button>Sign out</button>' }));
const button = (name: string) => screen.getByRole('button', { name });
const click = (name: string) => userEvent.click(button(name));
const enter = (name: string, value: string) =>
  fireEvent.input(screen.getByLabelText(name), { target: { value } });
const config: Config = {
  buttons: { studio: { id: 'studio', label: 'Studio', actions: ['home'] } },
  pages: {
    main: {
      id: 'main',
      grid: { cols: 2, rows: 2 },
      placements: [{ button: 'studio', at: { col: 0, row: 0 } }],
    },
  },
  profiles: { work: { id: 'work', home: 'main' } },
};
const saved: ConfigView = {
  revision: 'original',
  config,
  error: null,
  undo: false,
  keys: [],
  actions: {},
};
const plan: ConfigPlan = {
  base: saved.revision,
  changes: [{ path: 'buttons/studio/label', before: 'Studio', after: 'Home' }],
  errors: [],
  assets: ['assets/home.png'],
  token: 'reviewed',
};

function expectPost(endpoint: string, value: object) {
  const [url, options] = request.mock.calls.at(-1) ?? [];
  expect(url).toBe(`/api/config/${endpoint}`);
  expect(options?.method).toBe('POST');
  expect(new Headers(options?.headers).get('X-Spil-CSRF')).toBe('1');
  expect(typeof options?.body === 'string' && JSON.parse(options.body)).toEqual(value);
}

async function open(view = saved) {
  request.mockResolvedValueOnce(Response.json(view));
  render(Editor, { exit });
  expect(request.mock.calls[0]?.[0]).toBe('/api/config');
  await screen.findByRole('button', { name: 'Add button' });
}

beforeEach(() => {
  vi.stubGlobal('fetch', request);
});
afterEach(() => {
  vi.unstubAllGlobals();
  request.mockReset();
});

it('adds catalog keys beyond the first page to the live label picker without editing the draft', async () => {
  await open({
    ...saved,
    config: {
      ...config,
      connectors: {
        ha: { type: 'home_assistant', id: 'ha', url: 'wss://ha.test', token: { secret: 'ha' } },
      },
    },
  });
  await userEvent.click(screen.getByText('Find connector state'));
  await enter('Search state', 'kitchen');
  request.mockResolvedValueOnce(
    Response.json({ keys: [{ key: 'ha.sensor.kitchen', ty: { type: 'number' } }], total: 1 }),
  );
  await click('Search catalog');
  expect(request.mock.calls.at(-1)?.[0]).toBe(
    '/api/connectors/catalog?id=ha&query=kitchen&offset=0',
  );
  await click('Use ha.sensor.kitchen');
  expect(button('Plan changes')).toBeDisabled();
  await click('Add readout');
  expect(screen.getByLabelText('Label state 2')).toHaveValue('ha.sensor.kitchen');
});

it('tests a saved button, reviews the draft and applies only the reviewed revision, then undoes', async () => {
  await open();
  expect(screen.getByRole('link', { name: 'Admin' })).toHaveAttribute('href', '/?admin');
  expect(button('Sign out')).toBeEnabled();
  expect(button('Undo')).toBeDisabled();
  await click('Select studio');
  request.mockResolvedValueOnce(new Response(null, { status: 204 }));
  await click('Test saved button');
  expectPost('test', { base: 'original', id: 'studio' });
  await enter('Button label', 'Home');
  const updated = {
    ...config,
    buttons: { studio: { ...config.buttons?.studio, id: 'studio', label: 'Home' } },
  };
  request.mockResolvedValueOnce(Response.json(plan));
  await click('Plan changes');
  expectPost('plan', { base: 'original', config: updated });
  const review = within(screen.getByRole('dialog'));
  expect(review.getByText('buttons/studio/label')).toBeInTheDocument();
  expect(review.getByText('"Studio"')).toBeInTheDocument();
  expect(review.getByText('"Home"')).toBeInTheDocument();
  expect(review.getByText('assets/home.png')).toBeInTheDocument();
  await enter('Commit message', '   ');
  expect(button('Apply changes')).toBeDisabled();
  await enter('Commit message', 'é'.repeat(129));
  expect(button('Apply changes')).toBeDisabled();
  await enter('Commit message', 'Rename Studio');
  request.mockResolvedValueOnce(
    Response.json({ ...saved, revision: 'second', config: updated, undo: true }),
  );
  await click('Apply changes');
  expectPost('apply', {
    base: 'original',
    config: updated,
    token: 'reviewed',
    message: 'Rename Studio',
  });
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(button('Plan changes')).toBeDisabled();
  request.mockResolvedValueOnce(Response.json(saved));
  await click('Undo');
  expectPost('undo', { base: 'second' });
  expect(screen.getByLabelText('Button label')).toHaveValue('Studio');
});

it('returns from preview if undo removes the last page', async () => {
  await open({ ...saved, undo: true });
  await click('Preview');
  request.mockResolvedValueOnce(Response.json({ ...saved, config: {} }));
  await click('Undo');
  expect(screen.queryByRole('button', { name: 'Add page' })).toBeEnabled();
});

it('explains a refused test and distinguishes an absent field from a JSON null in the plan', async () => {
  await open();
  request.mockResolvedValueOnce(new Response(null, { status: 422 }));
  await click('Test saved button');
  expect(screen.getByRole('alert')).toHaveTextContent(/actions/i);
  expect(button('Test saved button')).toBeEnabled();
  await enter('Button notes', 'New note');
  const additions: ConfigPlan = {
    ...plan,
    changes: [
      { path: '/buttons/studio/notes', after: 'New note' },
      { path: '/buttons/studio/actions/0/params/data', before: null },
    ],
  };
  request.mockResolvedValueOnce(Response.json(additions));
  await click('Plan changes');
  const diff = within(screen.getByRole('dialog'));
  expect(diff.getByText('Added')).toBeInTheDocument();
  expect(diff.getByText('Removed')).toBeInTheDocument();
  expect(diff.getByText('null')).toBeInTheDocument();
});

it('passes hub catalogs and both condition fields through to the planned button', async () => {
  await open({
    ...saved,
    keys: [{ key: 'mock.mic', ty: { type: 'bool' } }],
    actions: { mock: [{ id: 'toggle', title: 'Toggle', params_schema: {}, side_effect: 'none' }] },
  });
  await click('Add step');
  for (const name of ['Active when', 'Available when']) {
    const region = within(screen.getByRole('region', { name }));
    await userEvent.click(region.getByRole('button', { name: 'Add condition' }));
    if (name === 'Available when')
      await userEvent.selectOptions(region.getByLabelText('Value'), 'false');
  }
  request.mockResolvedValueOnce(Response.json(plan));
  await click('Plan changes');
  expectPost('plan', {
    base: saved.revision,
    config: {
      ...config,
      buttons: {
        studio: {
          ...config.buttons?.studio,
          actions: ['home', { connector: 'mock', action: 'toggle' }],
          active_when: { state: 'mock.mic', eq: true },
          available_when: { state: 'mock.mic', eq: false },
        },
      },
    },
  });
});

it('creates reusable buttons and pages from an empty config and previews tap placements offline', async () => {
  await open({ ...saved, config: {} });
  await click('Add page');
  await enter('Page ID', 'Sound FX');
  expect(button('Create page')).toBeDisabled();
  await enter('Page ID', 'fx');
  await click('Create page');
  await enter('Page title', 'Sound FX');
  await enter('Page notes', 'For live shows');
  await userEvent.selectOptions(screen.getByLabelText('Columns'), '3');
  await click('Add button');
  await enter('Button ID', 'bell');
  await click('Create button');
  expect(button('Test saved button')).toBeDisabled();
  await enter('Button label', 'Bell');
  await enter('Button notes', 'Start of round');
  await userEvent.selectOptions(screen.getByLabelText('Press policy'), 'queue');
  await userEvent.selectOptions(screen.getByLabelText('Icon glyph'), 'radio');
  await click('Row 1, column 2: empty');
  await click('Preview');
  expect(screen.getByRole('region', { name: 'Page preview' })).toHaveTextContent('Bell');
  expect(screen.queryByLabelText('Button label')).toBeNull();
  expect(request).toHaveBeenCalledTimes(1);
  await click('Edit');
  await click('Add button');
  await enter('Button ID', 'bell');
  expect(button('Create button')).toBeDisabled();
  await click('Cancel');
  request.mockResolvedValueOnce(Response.json(plan));
  await click('Plan changes');
  expectPost('plan', {
    base: saved.revision,
    config: {
      buttons: {
        bell: {
          id: 'bell',
          label: 'Bell',
          notes: 'Start of round',
          press_policy: 'queue',
          icon: { glyph: 'radio' },
        },
      },
      pages: {
        fx: {
          id: 'fx',
          title: 'Sound FX',
          notes: 'For live shows',
          grid: { cols: 3, rows: 3 },
          placements: [{ button: 'bell', at: { col: 1, row: 0 } }],
        },
      },
    },
  });
});

it('drags placements, moves by tap and removes a placement without deleting its button', async () => {
  await open();
  const first = 'Row 1, column 1: studio';
  const last = 'Row 2, column 2: empty';
  const dataTransfer = new DataTransfer();
  await fireEvent.dragStart(button(first), { dataTransfer });
  await fireEvent.dragOver(button(last), { dataTransfer });
  await fireEvent.drop(button(last), { dataTransfer });
  expect(button('Row 1, column 1: empty')).toBeInTheDocument();
  await click('Row 2, column 2: studio');
  await click('Row 1, column 1: empty');
  expect(button(first)).toBeInTheDocument();
  await click('Remove placement');
  expect(button('Select studio')).toBeInTheDocument();
  expect(button('Row 1, column 1: empty')).toBeInTheDocument();
  await click('Select studio');
  await click(last);
  request.mockResolvedValueOnce(Response.json(plan));
  await click('Plan changes');
  expectPost('plan', {
    base: saved.revision,
    config: {
      ...config,
      pages: {
        main: {
          id: 'main',
          grid: { cols: 2, rows: 2 },
          placements: [{ button: 'studio', at: { col: 1, row: 1 } }],
        },
      },
    },
  });
});

it('preserves authored sources, structured labels and unedited fields; previews only hub hashes', async () => {
  const studio = {
    id: 'studio',
    icon: { url: 'https://example.org/studio.png' },
    label: [{ state: 'obs.scene' }, ' active'],
    variants: [{ when: { state: 'obs.live', eq: true }, actions: [{ delay_ms: 12 }] }],
  };
  await open({ ...saved, config: { ...config, buttons: { studio } } });
  await click('Select studio');
  expect(document.querySelector('img')).toBeNull();
  await enter('Button notes', 'Scene info');
  request.mockResolvedValueOnce(Response.json(plan));
  await click('Plan changes');
  expectPost('plan', {
    base: saved.revision,
    config: { ...config, buttons: { studio: { ...studio, notes: 'Scene info' } } },
  });
  await click('Back to editor');
  await enter('Icon hash', 'sha256:../../api/session');
  expect(document.querySelector('img')).toBeNull();
  expect(button('Plan changes')).toBeDisabled();
  const file = new File(['image'], 'studio.png', { type: 'image/png' });
  const hash = `sha256:${'b'.repeat(64)}`;
  request.mockResolvedValueOnce(Response.json(hash));
  await userEvent.upload(screen.getByLabelText('Upload icon'), file);
  expect(request.mock.calls.at(-1)?.[0]).toBe('/api/assets/icon');
  expect(request.mock.calls.at(-1)?.[1]?.body).toBe(file);
  expect(screen.getByLabelText('Icon hash')).toHaveValue(hash);
  expect(document.querySelector('img')).toHaveAttribute(
    'src',
    `/assets/sha256/${'b'.repeat(64)}/128.png`,
  );
});

it('shows watcher and plan errors, prevents stale writes, and keeps edits until explicit reload', async () => {
  await open({ ...saved, undo: true, error: 'Bad YAML on line 3' });
  expect(screen.getByText(/Bad YAML on line 3/)).toBeInTheDocument();
  await click('Select studio');
  await enter('Button label', 'Home');
  expect(button('Undo')).toBeDisabled();
  request.mockResolvedValueOnce(Response.json({ ...plan, errors: ['Unknown page'] }));
  await click('Plan changes');
  expect(screen.getByText('Unknown page')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Apply changes' })).toBeNull();
  await click('Back to editor');
  request.mockResolvedValueOnce(Response.json(plan));
  await click('Plan changes');
  await enter('Commit message', 'Rename Studio');
  request.mockResolvedValueOnce(new Response(null, { status: 409 }));
  await click('Apply changes');
  expect(screen.getByText(/changed on the hub/i)).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Apply changes' })).toBeNull();
  expect(screen.getByLabelText('Button label')).toHaveValue('Home');
  expect(button('Plan changes')).toBeDisabled();
  request.mockResolvedValueOnce(Response.json(saved));
  await click('Discard draft and reload');
  expect(screen.getByLabelText('Button label')).toHaveValue('Studio');
  expect(request).toHaveBeenCalledTimes(5);
});
