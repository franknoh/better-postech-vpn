export declare const VIEWBOX: string;
export declare const ACCENT: string;
export declare const OUTER_ARCH: string;
export declare const INNER_ARCH: string;
export declare const OUTER_STROKE: number;
export declare const INNER_STROKE: number;
export declare const INNER_OPACITY: number;
export declare const TILE: { x: number; y: number; size: number; radius: number };
export declare function iconSvg(opts?: {
  tile?: string | null;
  glyph?: string;
  glyphOpacity?: number;
  innerOpacity?: number;
  inner?: boolean;
  tileRect?: { x: number; y: number; size: number; radius: number };
}): string;
