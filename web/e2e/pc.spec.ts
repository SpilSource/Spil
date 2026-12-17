import { expect, test } from '@playwright/test';

test('PC deck connects to the hub with all controls unavailable until a machine joins', async ({
  page,
}) => {
  await page.goto('/?deck=pc');
  await expect(page.getByRole('heading', { name: 'PC' })).toBeVisible();
  await expect(page.getByRole('status', { name: 'Hub' })).toHaveText(/connected/i);
  await expect(page.getByRole('status', { name: 'Machine' })).toHaveText('Machine offline');
  await expect(page.getByRole('button')).toHaveCount(12);
  await expect(page.getByRole('button', { disabled: true })).toHaveCount(12);
  await expect(page.getByRole('button', { name: /play/i })).toBeDisabled();
});
