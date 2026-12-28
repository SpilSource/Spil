import type { Connector } from '$lib/gen';

export const connectorNames = {
  home_assistant: 'Home Assistant',
  webhook: 'Webhook',
  wake_on_lan: 'Wake-on-LAN',
  external: 'External',
} satisfies Record<Connector['type'], string>;
