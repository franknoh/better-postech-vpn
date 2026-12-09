// Single source of truth for the Better POSTECH VPN mark.
// A tunnel portal seen head-on: an outer arch and a fainter inner arch that
// suggests depth. Used by the React components and by scripts/generate-icons.mjs.

export const VIEWBOX = "0 0 1024 1024";
export const ACCENT = "#A61955";
export const OUTER_ARCH = "M312 724V500a200 200 0 0 1 400 0v224";
export const INNER_ARCH = "M432 724V516a80 80 0 0 1 160 0v208";
export const OUTER_STROKE = 80;
export const INNER_STROKE = 64;
export const INNER_OPACITY = 0.5;
/** Tile used for application icons (macOS-style safe area: 824px within 1024px). */
export const TILE = { x: 100, y: 100, size: 824, radius: 184 };

/**
 * @param {{ tile?: string | null, glyph?: string, glyphOpacity?: number, innerOpacity?: number, inner?: boolean, tileRect?: { x: number, y: number, size: number, radius: number } }} [opts]
 * @returns {string} standalone SVG markup
 */
export function iconSvg(opts = {}) {
  const tile = opts.tile === undefined ? ACCENT : opts.tile;
  const glyph = opts.glyph ?? "#FFFFFF";
  const innerOpacity = opts.innerOpacity ?? INNER_OPACITY;
  const inner = opts.inner ?? true;
  // Glyph-only icons (tray) are scaled up to use the whole canvas.
  const transform = tile ? "" : ' transform="translate(512 512) scale(1.62) translate(-512 -512)"';
  const t = opts.tileRect ?? TILE;
  const glyphOpacity = opts.glyphOpacity ?? 1;
  return [
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="${VIEWBOX}" width="1024" height="1024">`,
    tile ? `<rect x="${t.x}" y="${t.y}" width="${t.size}" height="${t.size}" rx="${t.radius}" fill="${tile}"/>` : "",
    `<g fill="none" stroke="${glyph}" stroke-linecap="round" opacity="${glyphOpacity}"${transform}>`,
    `<path d="${OUTER_ARCH}" stroke-width="${OUTER_STROKE}"/>`,
    inner ? `<path d="${INNER_ARCH}" stroke-width="${INNER_STROKE}" stroke-opacity="${innerOpacity}"/>` : "",
    `</g></svg>`,
  ].join("");
}
