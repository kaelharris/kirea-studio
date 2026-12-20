const CIVITAI_IMAGE_HOST = /(^|\.)image\.civitai\.com$/i;
const CIVITAI_TRANSFORM_SEGMENT = /^(original=true|anim=true|width=\d+)$/i;
const VIDEO_EXTENSION = /\.(mp4|webm|mov|m4v)(?:[?#]|$)/i;

export interface CivitaiImageTransform {
  width?: number;
  quality?: number;
}

export function isCivitaiImageUsable(entry: {
  url?: string | null;
  type?: string | null;
}): boolean {
  const url = (entry.url ?? "").trim();
  if (!url) return false;
  if (entry.type && entry.type.trim().toLowerCase() !== "image") return false;
  return !VIDEO_EXTENSION.test(url);
}

/**
 * Rewrites Civitai CDN image URLs to request a resized JPEG derivative instead of
 * the multi-megabyte `original=true` asset. Non-Civitai or already-untransformed
 * paths are returned unchanged.
 */
export function transformCivitaiImageUrl(
  rawUrl: string,
  { width = 450, quality = 80 }: CivitaiImageTransform = {}
): string {
  const trimmed = rawUrl.trim();
  if (!trimmed) return rawUrl;
  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    return rawUrl;
  }
  if (!CIVITAI_IMAGE_HOST.test(parsed.hostname)) return rawUrl;

  const segments = parsed.pathname.split("/");
  const transformIndex = segments.findIndex((segment, index) => {
    if (index < 3) return false;
    return CIVITAI_TRANSFORM_SEGMENT.test(segment) || /(^|,)width=\d+/i.test(segment);
  });
  if (transformIndex === -1) return rawUrl;

  const safeWidth = Math.max(64, Math.round(width));
  const safeQuality = Math.min(100, Math.max(40, Math.round(quality)));
  segments[transformIndex] = `width=${safeWidth},quality=${safeQuality}`;
  parsed.pathname = segments.join("/");
  return parsed.toString();
}
