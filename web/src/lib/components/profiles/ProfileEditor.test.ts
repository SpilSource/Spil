import { fireEvent, render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import type { Config, StateKeyDecl } from '$lib/gen';
import ProfileEditor from './ProfileEditor.svelte';

const keys: StateKeyDecl[] = [
  { key: 'pc.focused_app', ty: { type: 'string' } },
  { key: 'mock.live', ty: { type: 'bool' } },
];
const pages = { main: { id: 'main' }, game: { id: 'game' }, bar: { id: 'bar' } };
const base = { id: 'base', home: 'main' };
const button = (name: string) => screen.getByRole('button', { name });
const click = (name: string) => userEvent.click(button(name));
const select = (name: string, value: string) =>
  userEvent.selectOptions(screen.getByLabelText(name), value);
const input = (name: string, value: string) =>
  fireEvent.input(screen.getByLabelText(name), { target: { value } });

function open(config: Config) {
  const change = vi.fn((next: Config) => {
    void view.rerender({ config: next });
  });
  const view = render(ProfileEditor, { config, keys, change });
  return change;
}

it('requires a page and a unique stable ID, then includes home across page edits', async () => {
  const change = open({ pages, profiles: { base } });
  expect(screen.queryByRole('button', { name: 'Add profile' })).toBeEnabled();
  await click('Add profile');
  await input('Profile ID', 'Bad id');
  expect(button('Create profile')).toBeDisabled();
  await input('Profile ID', 'base');
  expect(button('Create profile')).toBeDisabled();
  await input('Profile ID', 'gaming');
  await click('Create profile');
  expect(screen.getByLabelText('Profile')).toHaveValue('gaming');
  expect(change).toHaveBeenLastCalledWith({
    pages,
    profiles: { base, gaming: { id: 'gaming', home: 'main', pages: ['main'] } },
  });
  await input('Profile title', 'Games');
  await input('Profile notes', 'Dual boot');
  await select('Home page', 'game');
  expect(screen.getByLabelText('Include game')).toBeChecked();
  expect(screen.getByLabelText('Include game')).toBeDisabled();
  await userEvent.click(screen.getByLabelText('Include main'));
  await userEvent.click(screen.getByLabelText('Extend base'));
  await select('Dock page', 'bar');
  await select('Unavailable controls', 'hide');
  expect(change).toHaveBeenLastCalledWith({
    pages,
    profiles: {
      base,
      gaming: {
        id: 'gaming',
        title: 'Games',
        notes: 'Dual boot',
        home: 'game',
        pages: ['game'],
        extends: ['base'],
        dock: 'bar',
        unavailable: 'hide',
      },
    },
  });
  await select('Dock page', '');
  expect(change.mock.lastCall?.[0].profiles?.gaming).not.toHaveProperty('dock');
  await click('Delete profile');
  expect(change).toHaveBeenLastCalledWith({ pages, profiles: { base } });
  expect(screen.getByLabelText('Profile')).toHaveValue('base');
});

it('blocks missing-page creation and still allows aliases on a blank deck', () => {
  open({});
  expect(screen.queryByRole('button', { name: 'Add profile' })).toBeDisabled();
  expect(button('Add alias')).toBeEnabled();
});

it('includes an implicit home when editing a file-authored profile', async () => {
  const change = open({ pages, profiles: { base } });
  await input('Profile title', 'Studio');
  expect(change).toHaveBeenLastCalledWith({
    pages,
    profiles: { base: { ...base, title: 'Studio', pages: ['main'] } },
  });
});

it('restores a clean draft when the last new profile, context and alias are removed', async () => {
  const change = open({ pages });
  await click('Add profile');
  await input('Profile ID', 'desk');
  await select('Initial home page', 'game');
  await click('Create profile');
  expect(change.mock.lastCall?.[0].profiles?.desk?.home).toBe('game');
  expect(screen.getByLabelText('Home page')).toHaveValue('game');
  await click('Add context');
  await input('Context ID', 'work');
  await click('Create context');
  await click('Delete context');
  await click('Delete profile');
  await click('Add alias');
  await input('Canonical name', 'cs2');
  await input('Alternate names', 'cs2.exe');
  await click('Save alias');
  await click('Delete alias cs2');
  expect(change).toHaveBeenLastCalledWith({ pages });
});

it('prevents indirect cycles and dangling references while preserving authored overlays', async () => {
  const root = { ...base, overrides: { pages: { main: { title: 'Custom' } } } };
  const child = { id: 'child', home: 'main', extends: ['base'] };
  const leaf = { id: 'leaf', home: 'game', extends: ['child'] };
  const config = { pages, profiles: { base: root, child, leaf }, future: 42 };
  const change = open(config);
  expect(screen.queryByLabelText('Extend leaf')).toBeDisabled();
  expect(screen.queryByLabelText('Extend base')).toBeNull();
  expect(button('Delete profile')).toBeDisabled();
  await userEvent.click(screen.getByLabelText('Include game'));
  expect(change).toHaveBeenLastCalledWith({
    ...config,
    profiles: { base: { ...root, pages: ['main', 'game'] }, child, leaf },
  });
  expect(root).not.toHaveProperty('pages');
});

it('scopes contexts to a profile, keeps required rules and accepts signed priority and zero delay', async () => {
  const other = { id: 'other', profile: 'work', when: { state: 'mock.live', eq: true } };
  const config = {
    pages,
    profiles: { base, work: { id: 'work', home: 'main' } },
    contexts: { other },
  };
  const change = open(config);
  expect(screen.queryByRole('button', { name: 'Add context' })).toBeEnabled();
  expect(screen.queryByLabelText('Priority')).toBeNull();
  await click('Add context');
  await input('Context ID', 'other');
  expect(button('Create context')).toBeDisabled();
  await input('Context ID', 'playing');
  await click('Create context');
  expect(button('Delete profile')).toBeDisabled();
  expect(screen.getByLabelText('Priority')).toHaveValue(0);
  expect(screen.getByLabelText('Debounce (ms)')).toHaveValue(1500);
  await input('Priority', '-5');
  await input('Debounce (ms)', '0');
  await input('Context notes', 'On focus');
  await click('Add condition');
  await input('Value', 'cs2');
  await click('Negate');
  const playing = {
    id: 'playing',
    profile: 'base',
    priority: -5,
    debounce_ms: 0,
    notes: 'On focus',
    when: { not: { state: 'pc.focused_app', eq: 'cs2' } },
  };
  expect(change).toHaveBeenLastCalledWith({ ...config, contexts: { other, playing } });
  await click('Remove condition');
  expect(change.mock.lastCall?.[0].contexts?.playing).toEqual({ ...playing, when: { any: [] } });
  await click('Delete context');
  expect(change).toHaveBeenLastCalledWith(config);
  await select('Profile', 'work');
  expect(screen.getByLabelText('State key')).toHaveValue('mock.live');
});

it('adds, renames and deletes alias sets without overwriting other app spellings', async () => {
  const config = { app_aliases: { obs: ['OBS Studio'] } };
  const change = open(config);
  expect(screen.queryByRole('button', { name: 'Add alias' })).toBeEnabled();
  await click('Add alias');
  await input('Canonical name', 'cs2');
  await input('Alternate names', 'obs studio');
  expect(button('Save alias')).toBeDisabled();
  await input('Alternate names', ' Counter-Strike 2 \n\ncs2.exe');
  await click('Save alias');
  expect(change).toHaveBeenLastCalledWith({
    app_aliases: { obs: ['OBS Studio'], cs2: ['Counter-Strike 2', 'cs2.exe'] },
  });
  await click('Edit alias cs2');
  await input('Canonical name', 'OBS');
  expect(button('Save alias')).toBeDisabled();
  await input('Canonical name', 'counter');
  await input('Alternate names', 'cs2.exe');
  await click('Save alias');
  expect(change).toHaveBeenLastCalledWith({
    app_aliases: { obs: ['OBS Studio'], counter: ['cs2.exe'] },
  });
  await click('Delete alias counter');
  expect(change).toHaveBeenLastCalledWith(config);
});
