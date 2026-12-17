import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { resolve } from 'node:path';
import { createServer } from 'node:net';
import { expect, test } from '@playwright/test';

test.use({
  ignoreHTTPSErrors: true,
  launchOptions: { args: ['--host-resolver-rules=MAP spil.test 127.0.0.1', '--no-proxy-server'] },
});

test('HTTPS admin, passkey, scoped QR pairing and live revocation', async ({
  page,
  browser,
}, testInfo) => {
  const listener = createServer().listen(0, '127.0.0.1');
  await once(listener, 'listening');
  const address = listener.address();
  if (!address || typeof address === 'string') throw new Error('No ephemeral port');
  const port = String(address.port);
  const origin = `https://spil.test:${port}`;
  const password = 'test-only admin password';
  await new Promise<void>((done) => {
    listener.close(() => {
      done();
    });
  });
  const hub = spawn(
    resolve('../target/debug/spil-hub'),
    ['--bind', `127.0.0.1:${port}`, '--origin', origin, '--database', ':memory:'],
    { cwd: testInfo.outputPath('.'), env: { ...process.env, SPIL_ADMIN_PASSWORD: password } },
  );
  const remote = await browser.newContext({ ignoreHTTPSErrors: true, hasTouch: true });
  try {
    await Promise.race([
      once(hub.stdout, 'data'),
      once(hub, 'exit').then(() => {
        throw new Error('TLS hub failed to start');
      }),
    ]);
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
    hub.kill();
    await remote.close();
  }
});
