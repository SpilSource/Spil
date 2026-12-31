import { fireEvent, render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it, vi } from 'vitest';
import type { McpDecision, McpProposal, McpTokenInfo, McpTokenRequest } from '$lib/gen';
import McpPanel from './McpPanel.svelte';

const request = vi.fn<typeof fetch>();
const button = (name: string) => screen.getByRole('button', { name });
const checkbox = (name: RegExp) => screen.getByRole('checkbox', { name });
const info: McpTokenInfo = { id: 'client-1', token: 'once-only-secret' };
const proposal: McpProposal = {
  id: 'proposal-1',
  device: info.id,
  name: 'Studio assistant',
  tool: 'install_template',
  plan: {
    base: 'revision-1',
    token: 'plan-token',
    changes: [
      { path: '/buttons/desk', before: { label: 'Old' }, after: { label: 'New' } },
      { path: '/buttons/bin', before: null },
      { path: '/buttons/live', after: false },
    ],
    assets: ['assets/live.png'],
    errors: [],
  },
  effects: [
    {
      button: 'desk',
      call: { connector: 'ha', action: 'call_service', params: { entity: 'light.desk' } },
      side_effect: 'network',
      changed: true,
    },
    {
      button: 'mic',
      call: { connector: 'obs', action: 'mute', params: { input: 'studio mic' } },
      side_effect: 'local',
      changed: false,
    },
    {
      button: 'live',
      call: { connector: 'pc', action: 'run', params: { command: 'start-live' } },
      side_effect: 'shell',
      changed: true,
    },
  ],
};

async function open(proposals: McpProposal[] = []) {
  const user = userEvent.setup();
  const refresh = vi.fn<() => Promise<void>>().mockResolvedValue(undefined);
  vi.stubGlobal('fetch', request);
  request.mockResolvedValueOnce(Response.json(proposals));
  render(McpPanel, { refresh });
  expect(request).not.toHaveBeenCalled();
  await user.click(screen.getByText('MCP'));
  expect(request.mock.calls[0]?.[0]).toBe('/api/mcp/proposals');
  return { user, refresh };
}

function expectPost(endpoint: string, data: McpDecision | McpTokenRequest) {
  const options = request.mock.calls.find(([url]) => url === `/api/mcp/${endpoint}`)?.[1];
  expect(options).toMatchObject({ method: 'POST', mode: 'same-origin', redirect: 'error' });
  expect(new Headers(options?.headers).get('X-Spil-CSRF')).toBe('1');
  expect(typeof options?.body === 'string' && JSON.parse(options.body)).toEqual(data);
}

afterEach(() => {
  vi.unstubAllGlobals();
  request.mockReset();
});

it('issues only selected MCP scopes and clears the one-time token and scopes on close', async () => {
  const { user, refresh } = await open();
  await user.click(button('New MCP token'));
  expect(screen.getAllByRole('checkbox')).toHaveLength(3);
  expect(checkbox(/mcp:execute/)).not.toBeChecked();
  await user.type(screen.getByLabelText('Client name'), '  Studio assistant  ');
  expect(button('Generate token')).toBeDisabled();
  await user.click(checkbox(/mcp:edit/));
  await user.click(checkbox(/mcp:read/));
  request.mockResolvedValueOnce(Response.json(info));
  await user.click(button('Generate token'));
  expectPost('token', { name: 'Studio assistant', scopes: ['mcp:read', 'mcp:edit'] });
  expect(screen.getByText(`https://${location.host}/mcp`)).toBeInTheDocument();
  expect(screen.getByText(/shown only once/i)).toBeInTheDocument();
  expect(screen.getByText(info.token)).toBeInTheDocument();
  await user.click(button('Copy token'));
  expect(await navigator.clipboard.readText()).toBe(info.token);
  await fireEvent(screen.getByRole('dialog'), new Event('cancel', { cancelable: true }));
  expect(refresh).toHaveBeenCalledTimes(1);
  expect(screen.queryByText(info.token)).toBeNull();
  await user.click(button('New MCP token'));
  expect(screen.getByLabelText('Client name')).toHaveValue('');
  expect(screen.queryByRole('checkbox', { checked: true })).toBeNull();
  await user.click(button('Cancel'));
  expect(refresh).toHaveBeenCalledTimes(1);
});

it('keeps the selection on token errors and refreshes devices after a successful retry', async () => {
  const { user, refresh } = await open();
  await user.click(button('New MCP token'));
  await user.click(checkbox(/mcp:execute/));
  expect(button('Generate token')).toBeDisabled();
  await user.type(screen.getByLabelText('Client name'), 'Mixer');
  request.mockResolvedValueOnce(new Response(null, { status: 429 }));
  await user.click(button('Generate token'));
  expect(screen.getByRole('alert')).toHaveTextContent(/too many attempts/i);
  expect(checkbox(/mcp:execute/)).toBeChecked();
  expect(refresh).not.toHaveBeenCalled();
  request.mockResolvedValueOnce(Response.json(info));
  refresh.mockRejectedValueOnce(new Error('offline'));
  await user.click(button('Generate token'));
  await user.click(button('Done'));
  expect(screen.queryByText(info.token)).toBeNull();
  expect(refresh).toHaveBeenCalledTimes(1);
  expect(screen.getByRole('alert')).toHaveTextContent(/refresh.*devices/i);
});

it('shows the complete review and submits changed indices from the full list only once', async () => {
  const { user } = await open([proposal]);
  await user.click(button('Review proposal'));
  for (const value of [
    proposal.name,
    proposal.device,
    proposal.tool,
    proposal.plan.base,
    'assets/live.png',
    '/buttons/desk',
    '/buttons/bin',
    '/buttons/live',
    'Removed',
    'Added',
    'null',
    'false',
  ]) {
    expect(screen.getByText(value)).toBeInTheDocument();
  }
  for (const value of [
    /"label": "Old"/,
    /"label": "New"/,
    /light\.desk/,
    /studio mic/,
    /start-live/,
  ]) {
    expect(screen.getByText(value)).toBeInTheDocument();
  }
  expect(screen.queryByText(proposal.plan.token)).toBeNull();
  expect(screen.getAllByRole('checkbox')).toHaveLength(2);
  expect(button('Approve proposal')).toBeDisabled();
  await user.click(checkbox(/live/));
  expect(button('Approve proposal')).toBeDisabled();
  await user.click(checkbox(/desk/));
  let reply: ((response: Response) => void) | undefined;
  request
    .mockReturnValueOnce(
      new Promise((resolve) => {
        reply = resolve;
      }),
    )
    .mockResolvedValueOnce(Response.json([]));
  await user.click(button('Approve proposal'));
  expectPost('decide', {
    id: proposal.id,
    token: proposal.plan.token,
    accept: true,
    approved: [0, 2],
  });
  expect(button('Approve proposal')).toBeDisabled();
  expect(button('Reject proposal')).toBeDisabled();
  reply?.(new Response(null, { status: 204 }));
  expect(await screen.findByText('No pending proposals.')).toBeInTheDocument();
  expect(request.mock.calls.map(([url]) => url)).toEqual([
    '/api/mcp/proposals',
    '/api/mcp/decide',
    '/api/mcp/proposals',
  ]);
});

it('discards checks on back and rejects only on an explicit click, even for an invalid plan', async () => {
  const invalid = { ...proposal, plan: { ...proposal.plan, errors: ['Unknown connector'] } };
  const { user } = await open([invalid]);
  await user.click(button('Review proposal'));
  expect(screen.getByRole('alert')).toHaveTextContent('Unknown connector');
  await user.click(checkbox(/live/));
  await user.click(checkbox(/desk/));
  expect(button('Approve proposal')).toBeDisabled();
  await user.click(button('Back to proposals'));
  await user.click(button('Review proposal'));
  expect(screen.queryByRole('checkbox', { checked: true })).toBeNull();
  await user.click(checkbox(/desk/));
  expect(request).toHaveBeenCalledTimes(1);
  request
    .mockResolvedValueOnce(new Response(null, { status: 204 }))
    .mockResolvedValueOnce(Response.json([]));
  await user.click(button('Reject proposal'));
  expectPost('decide', {
    id: proposal.id,
    token: proposal.plan.token,
    accept: false,
    approved: [],
  });
  expect(screen.getByText('No pending proposals.')).toBeInTheDocument();
});

it('requires a new review after a conflict and blocks empty or unsigned plans', async () => {
  const plain = { ...proposal, tool: 'propose_config_change', effects: [] };
  const { user } = await open([plain]);
  await user.click(button('Review proposal'));
  request.mockResolvedValueOnce(new Response(null, { status: 409 }));
  await user.click(button('Approve proposal'));
  expectPost('decide', { id: plain.id, token: plain.plan.token, accept: true, approved: [] });
  expect(screen.getByRole('alert')).toHaveTextContent(/reload/i);
  expect(screen.queryByRole('button', { name: 'Approve proposal' })).toBeNull();
  for (const change of [{ changes: [] }, { token: '' }]) {
    request.mockResolvedValueOnce(
      Response.json([{ ...plain, plan: { ...plain.plan, ...change } }]),
    );
    await user.click(button('Reload proposals'));
    await user.click(button('Review proposal'));
    expect(button('Approve proposal')).toBeDisabled();
    await user.click(button('Back to proposals'));
  }
});

it('drops stale approvals if the panel closes and a reload fails', async () => {
  const { user } = await open([proposal]);
  await user.click(button('Review proposal'));
  await user.click(checkbox(/desk/));
  await user.click(screen.getByText('MCP'));
  expect(request).toHaveBeenCalledTimes(1);
  request.mockRejectedValueOnce(new Error('offline'));
  await user.click(screen.getByText('MCP'));
  expect(await screen.findByRole('alert')).toHaveTextContent(/reload proposals/i);
  expect(screen.queryByText(proposal.name)).toBeNull();
  request.mockResolvedValueOnce(Response.json([proposal]));
  await user.click(button('Reload proposals'));
  await user.click(button('Review proposal'));
  expect(checkbox(/desk/)).not.toBeChecked();
  expect(request.mock.calls.every(([url]) => url === '/api/mcp/proposals')).toBe(true);
});
