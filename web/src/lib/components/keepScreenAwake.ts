export function keepScreenAwake() {
  if (!('wakeLock' in navigator)) return;

  let lock: WakeLockSentinel | undefined;
  let requesting = false;
  let disposed = false;

  async function acquire() {
    if (document.hidden || requesting || (lock && !lock.released)) return;
    requesting = true;
    try {
      lock = await navigator.wakeLock.request('screen');
      if (disposed) await lock.release();
    } catch {
      // Power saving or browser policy can deny the lock.
    } finally {
      requesting = false;
    }
  }

  const onVisibilityChange = () => void acquire();
  document.addEventListener('visibilitychange', onVisibilityChange);
  void acquire();
  return () => {
    disposed = true;
    document.removeEventListener('visibilitychange', onVisibilityChange);
    if (lock) void lock.release();
  };
}
