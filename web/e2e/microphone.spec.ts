import { devices, expect, test, type Page, type WebSocketRoute } from '@playwright/test';

function microphone(page: Page) {
  return page.getByRole('button', { name: 'Microphone', exact: true });
}

test('Microphone stays in sync across desktop, touch, reload and reconnect', async ({
  page,
  browser,
}) => {
  const tablet = await browser.newPage(devices['iPad Pro 11']);
  const desktopMic = microphone(page);
  const tabletMic = microphone(tablet);

  await Promise.all([page.goto('/'), tablet.goto('/')]);
  for (const surface of [page, tablet]) {
    await expect(surface.getByText('Spil', { exact: true })).toBeVisible();
    await expect(microphone(surface)).toHaveAttribute('aria-pressed', 'false');
    await expect(microphone(surface)).toBeEnabled();
  }

  await desktopMic.click();
  await expect(desktopMic).toHaveAttribute('aria-pressed', 'true');
  await expect(tabletMic).toHaveAttribute('aria-pressed', 'true');

  // Forward real traffic, but keep the tablet disconnected during one desktop change.
  let offline = false;
  let connection: WebSocketRoute | undefined;
  await tablet.routeWebSocket('**/ws', async (client) => {
    if (offline) {
      await client.close();
      return;
    }
    connection = client;
    client.connectToServer();
  });
  await tablet.reload();
  await expect(tabletMic).toHaveAttribute('aria-pressed', 'true');
  await tabletMic.tap();
  await expect(tabletMic).toHaveAttribute('aria-pressed', 'false');
  await expect(desktopMic).toHaveAttribute('aria-pressed', 'false');

  if (!connection) throw new Error('Tablet did not connect to /ws');
  offline = true;
  await connection.close();
  await expect(tabletMic).toBeDisabled();
  await desktopMic.click();
  await expect(desktopMic).toHaveAttribute('aria-pressed', 'true');
  await expect(tabletMic).toHaveAttribute('aria-pressed', 'false');
  offline = false;
  await expect(tabletMic).toHaveAttribute('aria-pressed', 'true');

  await tabletMic.tap();
  await expect(desktopMic).toHaveAttribute('aria-pressed', 'false');
  await expect(tabletMic).toHaveAttribute('aria-pressed', 'false');
  await tablet.close();
});
