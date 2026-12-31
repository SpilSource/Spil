import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { resolve } from 'node:path';
import { createServer } from 'node:net';
import { createServer as httpServer } from 'node:http';
import { expect, test as base } from '@playwright/test';
import { createHash } from 'node:crypto';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import type {
  AudioBoard,
  Config,
  ConfigApply,
  ConfigPlan,
  ConfigView,
  DeviceInfo,
  DeviceRevoke,
  PairOptions,
  PairWindow,
  SessionInfo,
  SoundPad,
  SurfaceTokenInfo,
} from '../src/lib/gen';

const password = 'test-only admin password';
const icon =
  '<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12"><circle cx="6" cy="6" r="5"/></svg>';

const test = base.extend<{ origin: string }>({
  origin: async ({ browserName }, use) => {
    if (browserName !== 'chromium') throw new Error('Tests require the Chromium DNS override');
    const listener = createServer().listen(0, '127.0.0.1');
    await once(listener, 'listening');
    const address = listener.address();
    if (!address || typeof address === 'string') throw new Error('No ephemeral port');
    const port = String(address.port);
    const origin = `https://spil.test:${port}`;
    await new Promise<void>((done) => {
      listener.close(() => {
        done();
      });
    });
    const cwd = await mkdtemp(resolve(tmpdir(), 'spil-https-'));
    const hub = spawn(
      resolve('../target/debug/spil-hub'),
      [
        '--bind',
        `127.0.0.1:${port}`,
        '--origin',
        origin,
        '--database',
        ':memory:',
        '--pc-members',
        'desk',
      ],
      { cwd, env: { ...process.env, SPIL_ADMIN_PASSWORD: password } },
    );
    try {
      await Promise.race([
        once(hub.stdout, 'data'),
        once(hub, 'exit').then(() => {
          throw new Error('TLS hub failed to start');
        }),
      ]);
      await writeFile(resolve(cwd, 'spil.d/assets/fixture.svg'), icon);
      await use(origin);
    } finally {
      if (hub.kill()) await once(hub, 'exit');
      await rm(cwd, { recursive: true, force: true });
    }
  },
});

test.use({
  ignoreHTTPSErrors: true,
  launchOptions: {
    // Keep Web Audio's clock advancing on hosts without a working output device.
    args: [
      '--host-resolver-rules=MAP spil.test 127.0.0.1',
      '--no-proxy-server',
      '--disable-audio-output',
    ],
  },
});

test('MCP edits stay pending until a tablet reviews each action', async ({
  page,
  origin,
  request,
}) => {
  const click = (name: string) => page.getByRole('button', { name, exact: true }).click();
  await page.goto(`${origin}/?admin`);
  await page.getByLabel('Password').fill(password);
  await click('Sign in');
  await page.getByText('MCP', { exact: true }).click();
  await click('New MCP token');
  await page.getByLabel('Client name').fill('Studio assistant');
  await page.getByRole('checkbox', { name: /mcp:edit/ }).check();
  await click('Generate token');
  const token = await page.getByRole('dialog').locator('.token').innerText();
  await click('Done');
  await expect(page.getByRole('button', { name: 'Edit Studio assistant' })).toHaveCount(0);
  const view = () =>
    page.evaluate(async () => (await (await fetch('/api/config')).json()) as ConfigView);
  const before = await view();
  const config: Config = {
    buttons: {
      lamp: {
        id: 'lamp',
        label: 'Desk lamp',
        actions: [{ connector: 'mock', action: 'toggle', params: { key: 'lamp' } }],
      },
    },
    pages: { main: { id: 'main', placements: [{ button: 'lamp', at: { col: 0, row: 0 } }] } },
    profiles: { desk: { id: 'desk', home: 'main' } },
  };
  const url = new URL(origin);
  const submit = () =>
    request.post(`https://127.0.0.1:${url.port}/mcp`, {
      headers: {
        Host: url.host,
        Authorization: `Bearer ${token}`,
        Accept: 'application/json, text/event-stream',
        'MCP-Protocol-Version': '2025-11-25',
      },
      data: {
        jsonrpc: '2.0',
        id: 1,
        method: 'tools/call',
        params: { name: 'propose_config_change', arguments: { base: before.revision, config } },
      },
    });
  const response = await submit();
  expect(response.status()).toBe(200);
  expect(await response.text()).toContain('pending');
  expect((await view()).revision).toBe(before.revision);
  await click('Reload proposals');
  await click('Review proposal');
  await expect(page.getByRole('button', { name: 'Approve proposal' })).toBeDisabled();
  await page.getByRole('checkbox', { name: /Approve 1/ }).check();
  await click('Approve proposal');
  await expect(page.getByText('Proposal approved.')).toBeVisible();
  expect((await view()).config.buttons?.lamp?.label).toBe('Desk lamp');
  await click('Revoke Studio assistant');
  await page
    .getByRole('dialog')
    .getByRole('button', { name: /Revoke/ })
    .click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  expect((await submit()).status()).toBe(401);
});

test('tablet reviews, runs and undoes a reusable Studio control', async ({ page, origin }) => {
  await page.setViewportSize({ width: 820, height: 1180 });
  const click = (name: string) => page.getByRole('button', { name, exact: true }).click();
  await page.goto(`${origin}/?admin`);
  await page.getByLabel('Password').fill(password);
  await click('Sign in');
  await page.getByRole('link', { name: 'Deck editor' }).click();
  await click('Add page');
  await page.getByLabel('Page ID').fill('main');
  await click('Create page');
  await click('Add button');
  await page.getByLabel('Button ID').fill('desk');
  await click('Create button');
  await page.getByLabel('Button label').fill('Desk light');
  await click('Add step');
  await page.getByRole('combobox', { name: 'Key', exact: true }).selectOption('lamp');
  const region = page.getByRole('region', { name: 'Active when' });
  await region.getByRole('button', { name: 'Add condition' }).click();
  await region.getByLabel('State key').selectOption('mock.lamp');
  await click('Row 1, column 2: empty');
  await click('Preview');
  await expect(page.getByRole('region', { name: 'Page preview' })).toContainText('Desk light');
  await click('Edit');
  await click('Plan changes');
  await expect(page.getByRole('dialog')).toContainText('mock.lamp');
  await page.getByLabel('Commit message').fill('Add a light on the main page');
  await click('Apply changes');
  await expect(page.getByText('Changes applied.')).toBeVisible();
  await page.reload();
  await expect(page.getByLabel('Button label')).toHaveValue('Desk light');
  await click('Test saved button');
  await expect(page.getByText('Test sent for desk.')).toBeVisible();
  await click('Undo');
  await expect(page.getByText('Last change undone.')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Select desk' })).toHaveCount(0);
});

test('editor sends a webhook with a vault reference and structural JSON', async ({
  page,
  origin,
}) => {
  const calls: { key: string | undefined; body: string }[] = [];
  const receiver = httpServer((req, res) => {
    let body = '';
    req.setEncoding('utf8');
    req.on('data', (chunk: string) => {
      body += chunk;
    });
    req.on('end', () => {
      calls.push({ key: req.headers['x-key']?.toString(), body });
      res.writeHead(204).end();
    });
  }).listen(0, '127.0.0.1');
  try {
    await once(receiver, 'listening');
    const address = receiver.address();
    if (!address || typeof address === 'string') throw new Error('No webhook port');
    const click = (name: string) => page.getByRole('button', { name, exact: true }).click();
    await page.goto(`${origin}/?admin`);
    await page.getByLabel('Password').fill(password);
    await click('Sign in');
    await expect(page.getByRole('link', { name: 'Deck editor' })).toBeVisible();
    await page.getByText('Connectors and machine groups').click();
    await click('Set secret');
    await page.getByLabel('Secret name').fill('key');
    await page.getByLabel('Secret value').fill('only-for-the-test-server');
    await click('Store secret');
    await expect(page.getByText('Secret stored on the hub.')).toBeVisible();
    await click('Add connector');
    await page.getByLabel('Connector ID').fill('bell');
    await page.getByLabel('Connector type').selectOption('webhook');
    await page.getByLabel('URL', { exact: true }).fill(`http://127.0.0.1:${String(address.port)}/`);
    await click('Add secret reference');
    await page.getByLabel('Secret reference 1').fill('key');
    await click('Save connector');
    await click('Plan changes');
    await page.getByLabel('Commit message').fill('Add bell');
    await click('Apply changes');
    await expect(page.getByText('Changes applied.')).toBeVisible();
    await page.getByRole('link', { name: 'Deck editor' }).click();
    await click('Add page');
    await page.getByLabel('Page ID').fill('main');
    await click('Create page');
    await click('Add button');
    await page.getByLabel('Button ID').fill('ring');
    await click('Create button');
    await click('Add step');
    await page.getByRole('combobox', { name: 'Connector', exact: true }).selectOption('bell');
    await page.getByLabel('Headers (JSON)').fill('{"X-Key":{"secret":"key"}}');
    await page.getByLabel('Body (JSON)').fill('{"event":"ring"}');
    await click('Plan changes');
    await expect(page.getByRole('dialog')).not.toContainText('only-for-the-test-server');
    await page.getByLabel('Commit message').fill('Add bell action');
    await click('Apply changes');
    await expect(page.getByText('Changes applied.')).toBeVisible();
    expect(calls).toHaveLength(0);
    await click('Test saved button');
    await expect(page.getByText('Test sent for ring.')).toBeVisible();
    expect(calls).toEqual([{ key: 'only-for-the-test-server', body: '{"event":"ring"}' }]);
  } finally {
    receiver.close();
  }
});

test('configured tablet defers an automatic switch, renders an inherited dock and pins a profile', async ({
  page,
  origin,
}) => {
  await page.goto(`${origin}/?deck=layout`);
  await page.getByLabel('Password').fill(password);
  const click = (name: string) => page.getByRole('button', { name, exact: true }).click();
  await click('Sign in');
  await expect(page.getByText('No layout available')).toBeVisible();
  const config: Config = {
    buttons: {
      light: {
        id: 'light',
        label: ['Light: ', { state: 'mock.lamp' }],
        actions: [{ connector: 'mock', action: 'toggle', params: { key: 'lamp' } }],
      },
      next: { id: 'next', label: 'Tools', actions: [{ navigate: 'tools' }] },
      tool: {
        id: 'tool',
        label: 'Offline',
        actions: [{ connector: 'pc', action: 'media.play_pause' }],
      },
    },
    pages: {
      main: { id: 'main', placements: [{ button: 'next', at: { col: 0, row: 0 } }] },
      tools: { id: 'tools', placements: [{ button: 'tool', at: { col: 0, row: 0 } }] },
      bar: { id: 'bar', placements: [{ button: 'light', at: { col: 0, row: 0 } }] },
    },
    profiles: {
      desk: { id: 'desk', home: 'main', pages: ['tools'], dock: 'bar' },
      live: {
        id: 'live',
        home: 'main',
        extends: ['desk'],
        overrides: { buttons: { light: { label: 'Lights on' }, next: { label: 'Live tools' } } },
      },
    },
    contexts: {
      lights: {
        id: 'lights',
        profile: 'live',
        when: { state: 'mock.lamp', eq: true },
        debounce_ms: 80,
      },
    },
  };
  await page.evaluate(async (serialized: string) => {
    const config = JSON.parse(serialized) as Config;
    const { revision: base } = (await (await fetch('/api/config')).json()) as ConfigView;
    const post = async (path: string, body: unknown) => {
      const response = await fetch(`/api/config/${path}`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', 'X-Spil-CSRF': '1' },
        body: JSON.stringify(body),
      });
      if (!response.ok) throw new Error(await response.text());
      return response;
    };
    const { token } = (await (await post('plan', { base, config })).json()) as ConfigPlan;
    await post('apply', {
      base,
      config,
      token,
      message: 'Add desk and live profiles',
    } satisfies ConfigApply);
  }, JSON.stringify(config));
  const profile = page.getByRole('combobox', { name: 'Profile' });
  await expect(profile).toHaveValue('desk');
  await page.getByRole('switch', { name: 'Auto switch' }).check();
  await click('Tools');
  await expect(page.getByRole('button', { name: 'Offline' })).toBeDisabled();
  await click('Light: false');
  await expect(page.getByRole('status', { name: 'Pending profile' })).toContainText('live');
  await expect(profile).toHaveValue('desk');
  await click('Home');
  await expect(profile).toHaveValue('live');
  await expect(page.getByRole('region', { name: 'Dock' })).toContainText('Lights on');
  await expect(page.getByRole('region', { name: 'Page' })).toContainText('Live tools');
  await profile.selectOption('desk');
  await expect(page.getByRole('button', { name: 'Unpin' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Light: true' })).toBeEnabled();
  await click('Unpin');
  await expect(profile).toHaveValue('live');
  await page.goto(`${origin}/?admin&simulator`);
  await click('Connect');
  await click('Light: true');
  await expect(page.getByRole('button', { name: 'Light: false' })).toBeEnabled();
  await click('Disconnect');
  const manifest = await page.getByLabel('Manifest (JSON)').inputValue();
  await page.getByRole('link', { name: 'Admin', exact: true }).click();
  await click('New surface token');
  await page.getByLabel('Surface name').fill('CLI pad');
  await page.getByLabel('Profile IDs').fill('desk');
  await page.getByLabel('Button IDs').fill('light');
  const issued = page.waitForResponse('**/api/surfaces/token');
  await click('Generate token');
  const credentials = (await (await issued).json()) as SurfaceTokenInfo;
  await expect(page.getByRole('heading', { name: 'Connect CLI pad' })).toBeVisible();
  await click('Done');
  await page.getByText('Templates', { exact: true }).click();
  await page.getByText('Export profile', { exact: true }).click();
  await page.getByLabel('Export name').fill('tablet');
  await click('Export template');
  await expect(page.getByRole('link', { name: 'Download template.yaml' })).toBeVisible();
  await expect(page.getByRole('link', { name: 'Download buttons/light.yaml' })).toBeVisible();
  const folder = await mkdtemp(resolve(tmpdir(), 'spil-pad-'));
  try {
    const file = resolve(folder, 'pad.json');
    await writeFile(file, manifest);
    const probe = spawn(
      resolve('../target/debug/spil'),
      [
        'surface',
        'test',
        file,
        '--hub',
        `127.0.0.1:${new URL(origin).port}`,
        '--fingerprint',
        credentials.fingerprint,
      ],
      {
        env: { ...process.env, SPIL_SURFACE_TOKEN: credentials.token },
      },
    );
    expect((await once(probe, 'exit'))[0]).toBe(0);
  } finally {
    await rm(folder, { recursive: true, force: true });
  }
});

test('HTTPS admin, passkey, scoped QR pairing and live revocation', async ({
  page,
  browser,
  origin,
}) => {
  const remote = await browser.newContext({ ignoreHTTPSErrors: true, hasTouch: true });
  try {
    const cdp = await page.context().newCDPSession(page);
    await cdp.send('WebAuthn.enable');
    await cdp.send('WebAuthn.addVirtualAuthenticator', {
      options: {
        protocol: 'ctap2',
        transport: 'internal',
        hasResidentKey: true,
        hasUserVerification: true,
        isUserVerified: true,
        automaticPresenceSimulation: true,
      },
    });
    await page.goto(`${origin}/?admin`);
    await page.getByLabel('Password').fill(password);
    await page.getByRole('button', { name: 'Sign in', exact: true }).click();
    await page.getByRole('button', { name: 'Add passkey' }).click();
    await expect(page.getByText(/Passkey added/)).toBeVisible();
    await page.getByRole('button', { name: 'Sign out' }).click();
    await page.getByRole('button', { name: 'Use a passkey' }).click();
    await page.getByRole('button', { name: 'Pair device' }).click();
    await page.getByLabel('Device name').fill('Kitchen');
    await page.getByLabel('Button IDs').fill('mic');
    await page.getByRole('button', { name: 'Create QR code' }).click();
    const link = await page.getByLabel('Single-use link').inputValue();
    const tablet = await remote.newPage();
    await tablet.goto(link);
    await expect(tablet.getByRole('button', { name: /Microphone/ })).toBeEnabled();
    await expect(tablet.getByRole('button', { name: /Camera/ })).toHaveCount(0);
    expect(new URL(tablet.url()).hash).toBe('');
    await page.getByRole('button', { name: 'Done' }).click();
    await page
      .getByRole('article')
      .filter({ hasText: 'Kitchen' })
      .getByRole('button', { name: /Revoke/ })
      .click();
    await page.getByRole('dialog').getByRole('button', { name: 'Revoke access' }).click();
    await expect(tablet.getByRole('button', { name: /Microphone/ })).toBeDisabled();
    await tablet.reload();
    await expect(tablet.getByLabel('Password')).toBeVisible();
  } finally {
    await remote.close();
  }
});

test('admin reviews and resolves a vendored icon without a third-party browser request', async ({
  page,
  origin,
}) => {
  const external: string[] = [];
  page.on('request', (request) => {
    if (new URL(request.url()).origin !== origin) external.push(request.url());
  });
  await page.goto(`${origin}/?admin`);
  await page.getByLabel('Password').fill(password);
  await page.getByRole('button', { name: 'Sign in', exact: true }).click();
  await page.getByText('Asset sources', { exact: true }).click();
  await page.getByLabel('Path or HTTPS URL').fill('assets/fixture.svg');
  await page.getByLabel('Asset kind').selectOption('icon');
  await page.getByRole('button', { name: 'Plan offline' }).click();
  await page.getByRole('button', { name: 'Resolve', exact: true }).click();
  const hash = createHash('sha256').update(icon).digest('hex');
  await expect(page.getByText(`sha256:${hash}`, { exact: true }).first()).toBeVisible();
  await expect
    .poll(() =>
      page
        .locator(`img[src="/assets/sha256/${hash}/128.png"]`)
        .first()
        .evaluate((el: HTMLImageElement) => el.naturalWidth),
    )
    .toBeGreaterThan(0);
  expect(external).toEqual([]);
});

function chime() {
  const wav = Buffer.alloc(1644);
  wav.write('RIFF');
  wav.write('WAVEfmt ', 8);
  wav.write('data', 36);
  for (const [pos, n] of [
    [4, 1636],
    [16, 16],
    [24, 8000],
    [28, 16000],
    [40, 1600],
  ] as const)
    wav.writeUInt32LE(n, pos);
  for (const [pos, n] of [
    [20, 1],
    [22, 1],
    [32, 2],
    [34, 16],
  ] as const)
    wav.writeUInt16LE(n, pos);
  return wav;
}

test('tablet sets up a pad, plays it locally and follows live segments over HTTPS', async ({
  page,
  origin,
}) => {
  await page.setViewportSize({ width: 820, height: 1180 });
  await page.goto(`${origin}/?admin`);
  await page.getByLabel('Password').fill(password);
  await page.getByRole('button', { name: 'Sign in', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Pair device' })).toBeVisible();
  const wav = chime();
  const hash = createHash('sha256').update(wav).digest('hex');
  await page.getByRole('link', { name: 'Audio setup' }).click();
  await page.getByRole('button', { name: 'Add pad' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByLabel('Pad ID').fill('doorbell');
  await dialog.getByLabel('Label', { exact: true }).fill('Doorbell');
  await dialog
    .getByLabel('Sound file')
    .setInputFiles({ name: 'bell.wav', mimeType: 'audio/wav', buffer: wav });
  await dialog.getByLabel('Icon file').setInputFiles({
    name: 'bell.svg',
    mimeType: 'image/svg+xml',
    buffer: Buffer.from(icon),
  });
  await dialog.getByRole('button', { name: 'Save pad' }).click();
  await expect(page.getByRole('button', { name: 'Edit Doorbell' })).toBeVisible();
  await page.getByRole('link', { name: 'Soundboard' }).click();
  await expect(page.getByRole('button', { name: 'Play Doorbell', exact: true })).toBeDisabled();
  await expect
    .poll(() =>
      page
        .locator('img[src$="/128.png"]')
        .first()
        .evaluate((el: HTMLImageElement) => el.naturalWidth),
    )
    .toBeGreaterThan(0);
  const sound = page.locator(`audio[src="/assets/sha256/${hash}"]`);
  await expect(sound).toHaveJSProperty('duration', 0.1);
  await sound.evaluate((player: HTMLAudioElement) => {
    player.addEventListener(
      'playing',
      () => {
        player.dataset.played = player.currentSrc;
      },
      { once: true },
    );
  });
  await page.getByRole('button', { name: 'Play Doorbell here' }).click();
  await expect(sound).toHaveAttribute('data-played', `${origin}/assets/sha256/${hash}`);
  await page.reload();
  await expect(page.getByText('Doorbell', { exact: true }).first()).toBeVisible();
  for (const sequence of [1, 2]) {
    wav[44] = sequence;
    const response = await page.evaluate(
      async ({ sequence, bytes }) =>
        (
          await fetch(`/api/audio/live/doorbell/${String(sequence)}`, {
            method: 'POST',
            headers: { 'X-Spil-CSRF': '1' },
            body: new Uint8Array(bytes),
          })
        ).status,
      { sequence, bytes: [...wav] },
    );
    expect(response).toBe(204);
  }
  const last = createHash('sha256').update(wav).digest('hex');
  const received = page.waitForResponse(`${origin}/assets/sha256/${last}`);
  await page.getByRole('button', { name: /listen.*live/i }).click();
  expect((await received).headers()['cache-control']).toBe('no-store');
  expect(
    await page.evaluate(
      async () =>
        (
          await fetch('/api/audio/live/doorbell/stop', {
            method: 'POST',
            headers: { 'X-Spil-CSRF': '1' },
          })
        ).status,
    ),
  ).toBe(204);
});

test('paired PC prefetches a verified sound and loses access on revocation', async ({
  page,
  origin,
}) => {
  await page.goto(`${origin}/?admin`);
  await page.getByLabel('Password').fill(password);
  await page.getByRole('button', { name: 'Sign in', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Pair device' })).toBeVisible();
  const { fingerprint, pin } = await page.evaluate(
    async (bytes) => {
      const post = async (path: string, body: PairOptions | SoundPad) => {
        const response = await fetch(path, {
          method: 'POST',
          headers: { 'X-Spil-CSRF': '1', 'Content-Type': 'application/json' },
          body: JSON.stringify(body),
        });
        if (!response.ok) throw new Error(path);
        return response;
      };
      const { fingerprint } = (await (await fetch('/api/session')).json()) as SessionInfo;
      const uploaded = await fetch('/api/assets/sound', {
        method: 'POST',
        headers: { 'X-Spil-CSRF': '1' },
        body: new Uint8Array(bytes),
      });
      const sound = (await uploaded.json()) as SoundPad['sound'];
      await post('/api/audio/pad', {
        id: 'bell',
        label: 'Bell',
        sound,
        route: 'monitor',
        icon: null,
        monitor: 1,
        mic: 0,
      });
      const { pin } = (await (
        await post('/api/pair/open', { name: 'desk', scopes: ['agent'], profiles: [], buttons: [] })
      ).json()) as PairWindow;
      return { fingerprint, pin };
    },
    [...chime()],
  );
  if (!pin) throw new Error('Missing pairing PIN');
  const data = await mkdtemp(resolve(tmpdir(), 'spil-pc-'));
  const args = ['--machine', 'desk', '--data-dir', data];
  const agent = resolve('../target/debug/spil-agent');
  try {
    const pair = spawn(agent, [
      'pair',
      ...args,
      '--hub',
      `127.0.0.1:${new URL(origin).port}`,
      '--fingerprint',
      fingerprint,
    ]);
    pair.stdin.end(`${pin}\n`);
    expect((await once(pair, 'exit'))[0]).toBe(0);
    const pc = spawn(agent, ['run', ...args, '--paired']);
    try {
      const readDevice = () =>
        page.evaluate(async () => {
          const devices = (await (await fetch('/api/devices')).json()) as DeviceInfo[];
          return devices.find((device) => device.name === 'desk');
        });
      await expect
        .poll(async () => (await readDevice())?.cache_bytes, { timeout: 15000 })
        .toBe(24044 + chime().length);
      const device = await readDevice();
      if (!device) throw new Error('Missing enrolled PC');
      const machine = () =>
        page.evaluate(
          async () => ((await (await fetch('/api/audio')).json()) as AudioBoard).machine,
        );
      expect(await machine()).toBe('desk');
      expect(
        await page.evaluate(
          async (input: DeviceRevoke) =>
            (
              await fetch('/api/devices/revoke', {
                method: 'POST',
                headers: { 'X-Spil-CSRF': '1', 'Content-Type': 'application/json' },
                body: JSON.stringify(input),
              })
            ).status,
          { id: device.id },
        ),
      ).toBe(204);
      await expect.poll(machine).toBeNull();
      expect((await readDevice())?.revoked).toBe(true);
    } finally {
      if (pc.kill()) await once(pc, 'exit');
    }
  } finally {
    await rm(data, { recursive: true, force: true });
  }
});
