import { defineConfig } from '@playwright/test';

const hub = '127.0.0.1:17420';
const baseURL = 'http://127.0.0.1:15173';

export default defineConfig({
  testDir: './e2e',
  use: { baseURL },
  webServer: [
    {
      cwd: '..',
      command: `cargo +stable run -j 4 -p spil-hub --features embed-web -- --bind ${hub} --database :memory: --pc-members desk-linux,desk-windows`,
      env: { SPIL_AGENT_TOKEN: '0123456789abcdef0123456789abcdef' },
      url: `http://${hub}/api/health`,
      timeout: 600_000,
    },
    {
      command: 'pnpm dev --host 127.0.0.1 --port 15173 --strictPort',
      env: { SPIL_HUB: `http://${hub}` },
      url: baseURL,
    },
  ],
});
