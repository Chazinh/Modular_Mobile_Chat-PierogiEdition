import { isLocalAddress, normalizePcServer, normalizeServer } from './server-address.js';

export const PC_HOST_META_KEY = 'mc.pc_host_meta';

const BUILTIN_LOCAL_NAMES = new Set([
  'android local',
  'local android',
  'host android',
  'host local',
  'aparelho android',
  'aparelho android (local)',
  'android host',
  'android device',
  'embedded android',
  'local',
]);

function normalizeText(value, maxLen = 80) {
  if (typeof value !== 'string') return '';
  return value.trim().replace(/\s+/g, ' ').slice(0, maxLen);
}

export function normalizeMacAddress(raw) {
  if (typeof raw !== 'string') return '';
  const cleaned = raw.trim().replace(/-/g, ':').toUpperCase();
  if (!/^([0-9A-F]{2}:){5}[0-9A-F]{2}$/.test(cleaned)) return '';
  if (cleaned === '00:00:00:00:00:00') return '';
  return cleaned;
}

export function extractLanIpFromUrl(rawUrl) {
  const value = String(rawUrl || '').trim();
  if (!value) return '';
  try {
    const withScheme = /^https?:\/\//i.test(value) ? value : `http://${value}`;
    const parsed = new URL(withScheme);
    const host = parsed.hostname.replace(/^\[|\]$/g, '').trim();
    if (!host || host === '127.0.0.1' || host === 'localhost' || host === '::1') return '';
    return host;
  } catch {
    return '';
  }
}

export function extractHostPortFromUrl(rawUrl) {
  const value = String(rawUrl || '').trim();
  if (!value) return '';
  try {
    const withScheme = /^https?:\/\//i.test(value) ? value : `http://${value}`;
    const parsed = new URL(withScheme);
    return parsed.host || '';
  } catch {
    return '';
  }
}

function isLoopbackHost(hostname) {
  const host = String(hostname || '').toLowerCase().replace(/^\[|\]$/g, '').replace(/\.$/, '');
  return host === 'localhost'
    || host.endsWith('.localhost')
    || /^127\./.test(host)
    || host === '::1'
    || /^::ffff:7f[0-9a-f]{2}:/.test(host)
    || host === '0.0.0.0'
    || host === '::';
}

export function isBuiltInLocalHostDevice(entry) {
  if (!entry || typeof entry !== 'object') return false;
  if (entry.builtIn === true || entry.built_in === true || entry.isLocalHost === true || entry.protected === true) {
    return true;
  }
  const kind = String(entry.kind || '').trim().toLowerCase();
  if (kind === 'local') return true;
  const id = String(entry.id || '').trim().toLowerCase();
  if (id === 'local' || id === 'android-local' || id === 'builtin-local') return true;
  const name = normalizeText(entry.name || '', 120).toLowerCase();
  if (name && BUILTIN_LOCAL_NAMES.has(name)) return true;
  return false;
}

export function canDeleteHostEntry(entry) {
  if (!entry || typeof entry !== 'object') return false;
  if (isBuiltInLocalHostDevice(entry)) return false;
  if (entry.removable === false || entry.deletable === false) return false;
  return true;
}

export function filterRemovablePairedDevices(devices, { originKind } = {}) {
  if (!Array.isArray(devices)) return [];
  if (originKind === 'local') return [];
  return devices.filter((device) => (
    device
    && typeof device === 'object'
    && !device.revoked_at
    && !isBuiltInLocalHostDevice(device)
    && canDeleteHostEntry(device)
  ));
}

function getStorage(storage) {
  if (storage) return storage;
  try {
    return typeof localStorage !== 'undefined' ? localStorage : null;
  } catch {
    return null;
  }
}

export function loadPcHostMeta(storage) {
  const store = getStorage(storage);
  if (!store) return null;
  try {
    const raw = store.getItem(PC_HOST_META_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object') return null;
    return {
      name: normalizeText(parsed.name || ''),
      lanIp: normalizeText(parsed.lanIp || '', 64),
      mac: normalizeMacAddress(parsed.mac || ''),
      server: normalizeText(parsed.server || '', 256),
      remote: normalizeText(parsed.remote || '', 256),
      updatedAt: Number(parsed.updatedAt) || 0,
    };
  } catch {
    return null;
  }
}

export function savePcHostMeta(patch, storage) {
  const store = getStorage(storage);
  if (!patch || typeof patch !== 'object') return null;
  const prev = loadPcHostMeta(store);
  const nextServer = normalizeText(patch.server || '', 256) || prev?.server || '';
  const serverChanged = Boolean(prev?.server && patch.server && prev.server !== patch.server);
  const base = serverChanged ? {} : (prev || {});
  const next = {
    name: normalizeText(patch.name || patch.hostName || patch.hostname || '') || base.name || '',
    lanIp: normalizeText(patch.lanIp || patch.ip || '', 64) || extractLanIpFromUrl(nextServer) || base.lanIp || '',
    mac: normalizeMacAddress(patch.mac || patch.macAddress || '') || base.mac || '',
    server: nextServer,
    remote: patch.remote !== undefined ? normalizeText(patch.remote || '', 256) : (base.remote || ''),
    updatedAt: Date.now(),
  };
  // Skip redundant synchronous localStorage writes on periodic /api/health polls when metadata is unchanged.
  if (
    prev
    && !serverChanged
    && prev.name === next.name
    && prev.lanIp === next.lanIp
    && prev.mac === next.mac
    && prev.server === next.server
    && prev.remote === next.remote
  ) {
    return prev;
  }
  try {
    store?.setItem(PC_HOST_META_KEY, JSON.stringify(next));
  } catch { /* optional metadata cache */ }
  return next;
}

export function clearPcHostMeta(storage) {
  const store = getStorage(storage);
  try {
    store?.removeItem(PC_HOST_META_KEY);
  } catch { /* optional metadata cache */ }
}

export function mergePcHealthMeta(server, healthData, storage) {
  if (!server || !healthData || typeof healthData !== 'object') return null;
  const lanIp = normalizeText(healthData.lanIp || healthData.lan_ip || '', 64) || extractLanIpFromUrl(server);
  const name = normalizeText(healthData.hostName || healthData.hostname || healthData.pcName || '');
  const mac = normalizeMacAddress(healthData.macAddress || healthData.mac_address || healthData.mac || '');
  if (!lanIp && !name && !mac) return loadPcHostMeta(storage);
  return savePcHostMeta({ server, name, lanIp, mac }, storage);
}

function normalizePairingCode(raw) {
  if (typeof raw === 'number' && Number.isInteger(raw) && raw >= 0 && raw <= 999999) {
    return String(raw).padStart(6, '0');
  }
  const digits = String(raw ?? '').trim();
  return /^\d{6}$/.test(digits) ? digits : '';
}

function normalizePairingUrl(rawUrl, { allowLoopbackOrigin = false } = {}) {
  const value = String(rawUrl || '').trim();
  if (!value) throw new Error('Endereço do PC ausente no QR Code.');
  let parsed;
  try {
    const withScheme = /^https?:\/\//i.test(value) ? value : `http://${value}`;
    parsed = new URL(withScheme);
  } catch {
    throw new Error('Endereço do PC inválido no QR Code.');
  }
  if (parsed.username || parsed.password) {
    throw new Error('O endereço do PC não pode conter credenciais.');
  }
  if (allowLoopbackOrigin && isLoopbackHost(parsed.hostname)) {
    return normalizeServer(parsed.origin, false);
  }
  return normalizePcServer(parsed.origin, false);
}

/**
 * Parses QR / deep-link / JSON pairing payloads:
 * 1. Canonical PC Manager URL: `http://<primary-lan-ip>:<PORT>/?pair=<6-digit>&name=<pc-hostname>[&mac=<mac>]`
 * 2. Deep-link scheme: `modularchat://pair?url=http://192.168.1.10:3000&code=123456&name=MyPC[&mac=...]`
 *    or `modularchat://192.168.1.10:3000/?pair=123456&name=MyPC`
 * 3. JSON payload: `{"url":"http://192.168.1.10:3000","code":"123456","name":"MyPC","mac":"AA:BB:CC:DD:EE:FF"}`
 */
export function parsePairingPayload(input, { allowLoopbackOrigin = false } = {}) {
  if (input == null) return { ok: false, error: 'QR Code vazio ou inválido.' };

  let rawUrl = '';
  let rawRemote = '';
  let rawCode = '';
  let rawName = '';
  let rawMac = '';

  if (typeof input === 'object' && !Array.isArray(input)) {
    rawUrl = input.url || input.server || input.local || input.lanUrl || input.lan_url || '';
    rawRemote = input.remote || input.remoteUrl || input.remote_url || '';
    rawCode = input.code ?? input.pair ?? input.pairingCode ?? input.pairing_code ?? '';
    rawName = input.name || input.hostName || input.hostname || input.pcName || '';
    rawMac = input.mac || input.macAddress || input.mac_address || '';
  } else {
    const text = String(input).trim();
    if (!text) return { ok: false, error: 'QR Code vazio ou inválido.' };

    if (text.startsWith('{')) {
      let obj;
      try {
        obj = JSON.parse(text);
      } catch {
        return { ok: false, error: 'JSON de pareamento inválido.' };
      }
      if (!obj || typeof obj !== 'object' || Array.isArray(obj)) {
        return { ok: false, error: 'Formato JSON de pareamento inválido.' };
      }
      return parsePairingPayload(obj, { allowLoopbackOrigin });
    }

    if (/^modularchat:\/\//i.test(text)) {
      let parsed;
      try {
        parsed = new URL(text);
      } catch {
        return { ok: false, error: 'Link modularchat:// inválido.' };
      }
      const params = parsed.searchParams;
      rawCode = params.get('code') || params.get('pair') || '';
      rawName = params.get('name') || params.get('host') || params.get('hostname') || '';
      rawMac = params.get('mac') || params.get('macAddress') || '';
      rawRemote = params.get('remote') || '';
      rawUrl = params.get('url') || params.get('server') || params.get('local') || '';
      if (!rawUrl && parsed.hostname && parsed.hostname.toLowerCase() !== 'pair') {
        const portPart = parsed.port ? `:${parsed.port}` : '';
        const scheme = isLocalAddress(parsed.hostname) ? 'http' : 'https';
        rawUrl = `${scheme}://${parsed.hostname}${portPart}`;
      }
    } else if (/^https?:\/\//i.test(text)) {
      let parsed;
      try {
        parsed = new URL(text);
      } catch {
        return { ok: false, error: 'URL de pareamento inválida.' };
      }
      if (parsed.username || parsed.password) {
        return { ok: false, error: 'O endereço do PC não pode conter credenciais.' };
      }
      const params = parsed.searchParams;
      rawCode = params.get('pair') || params.get('code') || '';
      rawName = params.get('name') || params.get('host') || params.get('hostname') || '';
      rawMac = params.get('mac') || params.get('macAddress') || '';
      rawRemote = params.get('remote') || '';
      rawUrl = parsed.origin;
    } else {
      return { ok: false, error: 'Formato de QR Code não reconhecido. Use o QR exibido pelo servidor no PC.' };
    }
  }

  const code = normalizePairingCode(rawCode);
  if (!code) {
    return { ok: false, error: 'Código de pareamento de 6 dígitos ausente ou inválido.' };
  }

  let url;
  try {
    url = normalizePairingUrl(rawUrl, { allowLoopbackOrigin });
  } catch (err) {
    return { ok: false, error: err.message || 'Endereço do PC inválido no QR Code.' };
  }

  let remote = '';
  if (rawRemote && String(rawRemote).trim()) {
    try {
      remote = normalizePcServer(rawRemote, true);
    } catch {
      remote = '';
    }
  }

  const lanIp = extractLanIpFromUrl(url);
  const name = normalizeText(rawName) || lanIp || extractHostPortFromUrl(url) || 'PC';
  const mac = normalizeMacAddress(rawMac);

  return {
    ok: true,
    url,
    remote,
    code,
    name,
    lanIp,
    mac,
  };
}

export function extractPairingFromLocation(href, { native = false } = {}) {
  if (!href || typeof href !== 'string') return null;
  let parsed;
  try {
    parsed = new URL(href);
  } catch {
    return null;
  }
  const hasPairParam = parsed.searchParams.has('pair')
    || (parsed.protocol === 'modularchat:' && parsed.searchParams.has('code'));
  if (!hasPairParam) return null;
  const result = parsePairingPayload(href, { allowLoopbackOrigin: !native });
  return result.ok ? result : null;
}

export function stripPairingParamsFromUrl(href) {
  if (!href || typeof href !== 'string') return href;
  try {
    const parsed = new URL(href);
    let changed = false;
    for (const key of ['pair', 'code', 'name', 'host', 'hostname', 'mac', 'macAddress', 'url', 'server', 'remote']) {
      if (parsed.searchParams.has(key)) {
        parsed.searchParams.delete(key);
        changed = true;
      }
    }
    if (!changed) return href;
    const search = parsed.searchParams.toString();
    return `${parsed.pathname}${search ? `?${search}` : ''}${parsed.hash || ''}`;
  } catch {
    return href;
  }
}

export function buildHostingViewModel({
  isNative = false,
  kind = 'browser',
  activeServer = '',
  connection = { local: '', remote: '' },
  pcMeta = null,
  health = null,
  pairedDevices = [],
  originKind = kind,
} = {}) {
  const connLocal = typeof connection?.local === 'string' ? connection.local.trim() : '';
  const connRemote = typeof connection?.remote === 'string' ? connection.remote.trim() : '';
  const activePcServer = kind === 'pc' && activeServer && !isLoopbackHost(extractLanIpFromUrl(activeServer) || '')
    ? activeServer.trim()
    : '';
  const lanUrl = connLocal
    || (activePcServer && isLocalAddress(extractLanIpFromUrl(activePcServer)) ? activePcServer : '')
    || (pcMeta?.server && isLocalAddress(extractLanIpFromUrl(pcMeta.server)) ? pcMeta.server : '');
  const primaryUrl = activePcServer || lanUrl || connRemote || pcMeta?.server || '';

  let pcHost = null;
  if (primaryUrl) {
    const lanIp = normalizeText(health?.lanIp || health?.lan_ip || '', 64)
      || normalizeText(pcMeta?.lanIp || '', 64)
      || extractLanIpFromUrl(lanUrl || primaryUrl);
    const mac = normalizeMacAddress(health?.macAddress || health?.mac_address || health?.mac || pcMeta?.mac || '');
    const name = normalizeText(pcMeta?.name || '')
      || normalizeText(health?.hostName || health?.hostname || '')
      || lanIp
      || extractHostPortFromUrl(primaryUrl)
      || 'PC';
    pcHost = {
      id: 'pc-host',
      kind: 'pc',
      name,
      url: primaryUrl,
      lanUrl,
      remoteUrl: connRemote,
      lanIp,
      mac,
      connected: kind === 'pc',
      removable: true,
    };
  }

  // Built-in local Android host is NEVER exposed as a removable/listed host entry.
  const hosts = pcHost ? [pcHost] : [];
  const devices = filterRemovablePairedDevices(pairedDevices, { originKind });

  return {
    pcHost,
    hosts,
    pairedDevices: devices,
    localFallback: {
      active: Boolean(isNative && kind === 'local'),
      available: Boolean(isNative),
      removable: false,
    },
  };
}
