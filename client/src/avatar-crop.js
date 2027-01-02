// Pure geometry and canvas helpers for interactive avatar cropping (Web + Android).

export const AVATAR_ZOOM_MIN = 1;
export const AVATAR_ZOOM_MAX = 4;
export const AVATAR_OUTPUT_SIZE = 384;
export const AVATAR_MAX_DATA_URL_CHARS = 350000;

export function clampAvatarZoom(zoom) {
  const n = Number(zoom);
  if (!Number.isFinite(n)) return AVATAR_ZOOM_MIN;
  return Math.min(AVATAR_ZOOM_MAX, Math.max(AVATAR_ZOOM_MIN, n));
}

export function coverScale(imgW, imgH, frameSize) {
  const w = Math.max(1, Number(imgW) || 1);
  const h = Math.max(1, Number(imgH) || 1);
  const f = Math.max(1, Number(frameSize) || 1);
  return Math.max(f / w, f / h);
}

export function clampCropOffset({ imgW, imgH, frameSize, zoom = 1, offsetX = 0, offsetY = 0 }) {
  const z = clampAvatarZoom(zoom);
  const f = Math.max(1, Number(frameSize) || 1);
  const scale = coverScale(imgW, imgH, f) * z;
  const dispW = imgW * scale;
  const dispH = imgH * scale;
  const maxX = Math.max(0, (dispW - f) / 2);
  const maxY = Math.max(0, (dispH - f) / 2);
  const rawX = Number.isFinite(Number(offsetX)) ? Number(offsetX) : 0;
  const rawY = Number.isFinite(Number(offsetY)) ? Number(offsetY) : 0;
  return {
    zoom: z,
    scale,
    dispW,
    dispH,
    maxX,
    maxY,
    offsetX: Math.min(maxX, Math.max(-maxX, rawX)),
    offsetY: Math.min(maxY, Math.max(-maxY, rawY)),
  };
}

// Zooms around a focal point (px relative to crop-frame center) while preserving bounds.
export function zoomCropState(state, nextZoom, focal = { x: 0, y: 0 }) {
  const cur = clampCropOffset(state);
  const targetZoom = clampAvatarZoom(nextZoom);
  const ratio = targetZoom / cur.zoom;
  const fx = Number.isFinite(Number(focal?.x)) ? Number(focal.x) : 0;
  const fy = Number.isFinite(Number(focal?.y)) ? Number(focal.y) : 0;
  return clampCropOffset({
    ...state,
    zoom: targetZoom,
    offsetX: fx - (fx - cur.offsetX) * ratio,
    offsetY: fy - (fy - cur.offsetY) * ratio,
  });
}

// Translates viewport crop state into exact source pixel rectangle for ctx.drawImage.
export function computeSourceCropRect({ imgW, imgH, frameSize, zoom = 1, offsetX = 0, offsetY = 0 }) {
  const clamped = clampCropOffset({ imgW, imgH, frameSize, zoom, offsetX, offsetY });
  const f = Math.max(1, Number(frameSize) || 1);
  const sw = Math.min(imgW, f / clamped.scale);
  const sh = Math.min(imgH, f / clamped.scale);
  const rawSx = (imgW - sw) / 2 - (clamped.offsetX / clamped.scale);
  const rawSy = (imgH - sh) / 2 - (clamped.offsetY / clamped.scale);
  const sx = Math.min(Math.max(0, imgW - sw), Math.max(0, rawSx));
  const sy = Math.min(Math.max(0, imgH - sh), Math.max(0, rawSy));
  return { sx, sy, sw, sh };
}

export function renderCroppedAvatar(img, state, outputSize = AVATAR_OUTPUT_SIZE) {
  const imgW = img.naturalWidth || img.width;
  const imgH = img.naturalHeight || img.height;
  const { sx, sy, sw, sh } = computeSourceCropRect({
    imgW,
    imgH,
    frameSize: state.frameSize,
    zoom: state.zoom,
    offsetX: state.offsetX,
    offsetY: state.offsetY,
  });
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = outputSize;
  const ctx = canvas.getContext('2d');
  ctx.imageSmoothingEnabled = true;
  ctx.imageSmoothingQuality = 'high';
  ctx.drawImage(img, sx, sy, sw, sh, 0, 0, outputSize, outputSize);
  let dataUrl = canvas.toDataURL('image/jpeg', 0.88);
  if (dataUrl.length > AVATAR_MAX_DATA_URL_CHARS) {
    dataUrl = canvas.toDataURL('image/jpeg', 0.76);
  }
  return dataUrl;
}
