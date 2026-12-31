import type {
  BrowserPair,
  DeviceInfo,
  DeviceRevoke,
  DeviceUpdate,
  LoginRequest,
  PairOptions,
  PairWindow,
  PasskeyFinish,
  PasskeyStart,
  SessionInfo,
} from '$lib/gen';
import { getJson } from './client';

export class HubError extends Error {
  constructor(readonly status: number) {
    super(`Hub request failed (${String(status)})`);
  }
}

export function errorMessage(error: unknown, fallback: string) {
  if (error instanceof HubError && error.status === 429)
    return 'Too many attempts. Try again later.';
  if (error instanceof DOMException && error.name === 'NotAllowedError')
    return 'Passkey request cancelled or timed out.';
  return fallback;
}

export async function get<T>(path: string, signal?: AbortSignal): Promise<T> {
  const timeout = AbortSignal.timeout(15_000);
  const result = await getJson<T>(path, {
    signal: signal ? AbortSignal.any([signal, timeout]) : timeout,
  });
  if (result.ok) return result.data;
  throw new HubError(result.error.kind === 'http' ? result.error.status : 0);
}

export async function post(path: string, body: object = {}) {
  const upload = body instanceof Blob;
  const timeout =
    path === 'audio/play'
      ? 105_000
      : path === 'sources/plan' ||
          path === 'sources/apply' ||
          path.startsWith('templates/') ||
          path === 'mcp/decide'
        ? 40_000
        : upload
          ? 60_000
          : 15_000;
  const response = await fetch(`/api/${path}`, {
    method: 'POST',
    mode: 'same-origin',
    credentials: 'same-origin',
    redirect: 'error',
    signal: AbortSignal.timeout(timeout),
    headers: {
      'Content-Type': upload ? 'application/octet-stream' : 'application/json',
      'X-Spil-CSRF': '1',
    },
    body: upload ? body : JSON.stringify(body),
  });
  if (!response.ok) throw new HubError(response.status);
  return response;
}

export function takePairing(): BrowserPair | null {
  const params = new URLSearchParams(location.hash.slice(1));
  if (!params.has('pair')) return null;
  history.replaceState(history.state, '', location.pathname + location.search);
  return { token: params.get('pair') ?? '', fingerprint: params.get('fingerprint') ?? '' };
}

export async function getSession() {
  const info = await get<SessionInfo>('/api/session');
  if (
    typeof info.secured !== 'boolean' ||
    typeof info.insecure !== 'boolean' ||
    typeof info.passkeys !== 'boolean' ||
    typeof info.fingerprint !== 'string' ||
    (info.device !== null &&
      (!Array.isArray(info.device.scopes) || !Array.isArray(info.device.profiles)))
  ) {
    throw new Error('Invalid session');
  }
  return info;
}

// Tabs share rotating HttpOnly cookies. Serialize exchanges where Web Locks are available.
function withSessionLock<T>(
  exchange: () => Promise<T>,
  locks: LockManager | null | undefined = navigator.locks,
): Promise<T> {
  if (locks) return locks.request('spil-session', exchange);
  return exchange();
}

export function refresh(info: SessionInfo) {
  return withSessionLock(async () => {
    try {
      await post('refresh');
    } catch (error) {
      if (error instanceof HubError && (error.status === 401 || error.status === 403)) {
        return { ...info, device: null };
      }
      throw error;
    }
    return getSession();
  });
}

export const login = (data: LoginRequest) => withSessionLock(() => post('login', data));
export const logout = () => withSessionLock(() => post('logout'));
export const pairBrowser = (data: BrowserPair) => withSessionLock(() => post('pair/browser', data));
export const devices = () => get<DeviceInfo[]>('/api/devices');
export const revoke = (data: DeviceRevoke) => post('devices/revoke', data);
export const update = (data: DeviceUpdate) => post('devices/update', data);
export async function openPair(data: PairOptions): Promise<PairWindow> {
  return (await post('pair/open', data)).json() as Promise<PairWindow>;
}

export function supportsPasskeys() {
  return (
    typeof PublicKeyCredential !== 'undefined' &&
    typeof PublicKeyCredential.parseCreationOptionsFromJSON === 'function' &&
    typeof PublicKeyCredential.parseRequestOptionsFromJSON === 'function' &&
    typeof PublicKeyCredential.prototype.toJSON === 'function'
  );
}

export async function passkey(action: 'register' | 'login') {
  const path = `passkeys/${action}`;
  const start = (await (await post(`${path}/start`)).json()) as PasskeyStart;
  const options: unknown = start.options;
  const credential =
    action === 'register'
      ? await navigator.credentials.create({
          publicKey: PublicKeyCredential.parseCreationOptionsFromJSON(
            options as PublicKeyCredentialCreationOptionsJSON,
          ),
        })
      : await navigator.credentials.get({
          publicKey: PublicKeyCredential.parseRequestOptionsFromJSON(
            options as PublicKeyCredentialRequestOptionsJSON,
          ),
        });
  if (!(credential instanceof PublicKeyCredential)) throw new Error('No passkey returned');
  await post(`${path}/finish`, {
    challenge_id: start.challenge_id,
    credential: credential.toJSON() as unknown as PasskeyFinish['credential'],
  } satisfies PasskeyFinish);
}
