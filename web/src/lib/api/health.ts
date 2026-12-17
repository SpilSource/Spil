import type { HealthResponse } from '$lib/gen/HealthResponse';
import { getJson, type ApiResult } from './client';

export function getHealth(signal?: AbortSignal): Promise<ApiResult<HealthResponse>> {
  return getJson<HealthResponse>('/api/health', signal ? { signal } : {});
}
