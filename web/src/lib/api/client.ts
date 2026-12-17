export type ApiError =
  | { kind: 'http'; status: number }
  | { kind: 'network'; message: string }
  | { kind: 'parse'; message: string };

export type ApiResult<T> = { ok: true; data: T } | { ok: false; error: ApiError };

export interface GetJsonOptions {
  signal?: AbortSignal;
}

function messageOf(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

/** Typed GET returning JSON. Never throws; failures are values. */
export async function getJson<T>(
  path: string,
  options: GetJsonOptions = {},
): Promise<ApiResult<T>> {
  let response: Response;
  try {
    response = await fetch(path, {
      headers: { Accept: 'application/json' },
      mode: 'same-origin',
      cache: 'no-store',
      redirect: 'error',
      ...(options.signal ? { signal: options.signal } : {}),
    });
  } catch (e) {
    return { ok: false, error: { kind: 'network', message: messageOf(e) } };
  }
  if (!response.ok) return { ok: false, error: { kind: 'http', status: response.status } };
  try {
    return { ok: true, data: (await response.json()) as T };
  } catch (e) {
    return { ok: false, error: { kind: 'parse', message: messageOf(e) } };
  }
}
