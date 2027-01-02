import { useSyncExternalStore } from 'react';
import { Capacitor, registerPlugin } from '@capacitor/core';

// App icons. On Android each one is an activity-alias (AndroidManifest.xml); AppIconPlugin enables the chosen one
// and disables the others when the app leaves the screen, so the launcher does not kill the app mid-use.
export const APP_ICONS = [
  {
    id: 'pierogi_dark',
    name: 'Pierogi Dark',
    subtitle: 'Vidro líquido escuro iridescente',
    preview: '/icons/pierogi-dark-192.png',
    tile: '/icons/pierogi-dark-tile-192.png', // cropped without the transparent margin (in-app preview)
  },
  {
    id: 'pierogi_light',
    name: 'Pierogi Light',
    subtitle: 'Vidro líquido claro translúcido',
    preview: '/icons/pierogi-light-192.png',
    tile: '/icons/pierogi-light-tile-192.png', // cropped without the transparent margin (in-app preview)
  },
];

const KEY = 'modularchat_app_icon';
const native = Capacitor.isNativePlatform();
const NativeIcon = registerPlugin('AppIcon');
const known = (id) => APP_ICONS.find((i) => i.id === id) || APP_ICONS[0];
const listeners = new Set();

export function getSelectedAppIcon() {
  try {
    return known(localStorage.getItem(KEY)).id;
  } catch {
    return APP_ICONS[0].id;
  }
}

let currentId = getSelectedAppIcon();
let visibilityWired = false;

function notifyIconChange(id) {
  if (id === currentId) return;
  currentId = id;
  for (const fn of listeners) fn();
}

export function subscribeAppIcon(listener) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function useAppIcon() {
  const id = useSyncExternalStore(subscribeAppIcon, () => currentId, () => APP_ICONS[0].id);
  return known(id);
}

export const ICON_VERSION = '5.1.2';

export function faviconHref(icon) {
  const base = icon?.tile || icon?.preview || '/icons/pierogi-dark-tile-192.png';
  return `${base}?v=${ICON_VERSION}&icon=${encodeURIComponent(icon?.id || 'pierogi_dark')}`;
}

export function mapServerAppIcon(value) {
  const norm = String(value || '').trim().toLowerCase();
  if (norm === 'light' || norm === 'pierogi_light') return 'pierogi_light';
  if (norm === 'dark' || norm === 'pierogi_dark') return 'pierogi_dark';
  return null;
}

function setFavicon(icon) {
  if (typeof document === 'undefined') return;
  const href = faviconHref(icon);
  for (const rel of ['icon', 'shortcut icon', 'apple-touch-icon']) {
    let link = document.querySelector(`link[rel='${rel}']`);
    if (!link) {
      link = document.createElement('link');
      link.rel = rel;
      document.head.appendChild(link);
    }
    if (rel !== 'apple-touch-icon') link.type = 'image/png';
    link.href = href;
  }
}

// Returns the applied id. On the device the home-screen icon change is scheduled for when the app goes to the
// background; `pending` tells the screen to say so.
export async function applyAppIcon(iconId) {
  const icon = known(iconId);
  try {
    localStorage.setItem(KEY, icon.id);
  } catch {}
  notifyIconChange(icon.id);
  setFavicon(icon);
  if (!native) return { id: icon.id, pending: false };
  const r = await NativeIcon.set({ id: icon.id });
  return { id: icon.id, pending: !!r?.pending };
}

export async function syncWebAppIconFromServer(server = '') {
  if (native || typeof fetch !== 'function') return currentId;
  try {
    const resp = await fetch(`${server}/api/health`, { cache: 'no-store' });
    if (!resp.ok) return currentId;
    const data = await resp.json().catch(() => null);
    const mapped = mapServerAppIcon(data?.appIcon);
    if (mapped) {
      const icon = known(mapped);
      try { localStorage.setItem(KEY, icon.id); } catch {}
      notifyIconChange(icon.id);
      setFavicon(icon);
      return icon.id;
    }
  } catch { /* ignore when offline */ }
  return currentId;
}

export async function initAppIcon() {
  let id = getSelectedAppIcon();
  if (native) {
    try {
      // the device is the source of truth (the icon may have been changed by an earlier install)
      const r = await NativeIcon.get();
      id = known(r?.id).id;
      localStorage.setItem(KEY, id);
    } catch {}
    notifyIconChange(id);
    setFavicon(known(id));
    return id;
  }
  notifyIconChange(id);
  setFavicon(known(id));
  if (!visibilityWired && typeof document !== 'undefined') {
    visibilityWired = true;
    document.addEventListener('visibilitychange', () => {
      if (document.visibilityState === 'visible') {
        void syncWebAppIconFromServer();
      }
    });
    if (typeof window !== 'undefined') {
      window.addEventListener('focus', () => {
        void syncWebAppIconFromServer();
      });
    }
  }
  return syncWebAppIconFromServer();
}
