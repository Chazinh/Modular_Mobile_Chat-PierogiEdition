// Android may freeze the WebView. The native resume also works when it
// does not deliver visibilitychange, and restarts sockets that went silent.
import { useEffect } from 'react';
import { isNative } from './api.js';

const RESUME_COALESCE_MS = 400;

export function useResume(callback) {
  useEffect(() => {
    let lastAt = -Infinity;
    const trigger = () => {
      const now = Date.now();
      if (now - lastAt < RESUME_COALESCE_MS) return;
      lastAt = now;
      callback();
    };
    const visible = () => { if (document.visibilityState === 'visible') trigger(); };
    document.addEventListener('visibilitychange', visible);
    window.addEventListener('mc:resume', trigger);
    window.addEventListener('online', trigger);
    return () => {
      document.removeEventListener('visibilitychange', visible);
      window.removeEventListener('mc:resume', trigger);
      window.removeEventListener('online', trigger);
    };
  }, [callback]);
}

export function useNativeLifecycle() {
  useEffect(() => {
    if (!isNative()) return;
    let alive = true, listener, wasInactive = false;
    import('@capacitor/app').then(async ({ App }) => {
      listener = await App.addListener('appStateChange', ({ isActive }) => {
        if (!isActive) {
          wasInactive = true;
          return;
        }
        if (wasInactive) {
          wasInactive = false;
          window.dispatchEvent(new Event('mc:resume'));
        }
      });
      if (!alive) listener.remove();
    }).catch(() => {});
    return () => { alive = false; listener?.remove(); };
  }, []);
}
