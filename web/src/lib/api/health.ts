import type { HealthResponse } from '$lib/gen/HealthResponse';
import { getJson, type ApiResult } from './client';

function isHealth(value: unknown): value is HealthResponse {
  return (
    typeof value === 'object' &&
    value !== null &&
    'status' in value &&
    value.status === 'ok' &&
    'version' in value &&
    typeof value.version === 'string' &&
    'protocol_version' in value &&
    typeof value.protocol_version === 'number' &&
    Number.isInteger(value.protocol_version) &&
    value.protocol_version >= 0 &&
    value.protocol_version <= 0xffffffff
  );
}

export async function getHealth(signal?: AbortSignal): Promise<ApiResult<HealthResponse>> {
  const result = await getJson<unknown>('/api/health', signal ? { signal } : {});
  if (!result.ok) return result;
  if (!isHealth(result.data)) {
    return { ok: false, error: { kind: 'parse', message: 'Unexpected hub health response' } };
  }
  return { ok: true, data: result.data };
}
