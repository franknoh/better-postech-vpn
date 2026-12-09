// Generates every raster icon from the SVG source in packages/ui/src/brand/geometry.js.
//
//   pnpm icons
//
// Outputs:
//   apps/desktop/src-tauri/icons/   application icons (PNG, ICO, ICNS via `tauri icon`)
//   apps/desktop/src-tauri/icons/tray/   tray icons (colour tiles and macOS templates)
//   apps/website/public/            favicon PNGs
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, copyFileSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { Resvg } from "@resvg/resvg-js";
import { iconSvg, ACCENT } from "../packages/ui/src/brand/geometry.js";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const iconsDir = join(root, "apps/desktop/src-tauri/icons");
const trayDir = join(iconsDir, "tray");
mkdirSync(trayDir, { recursive: true });

function png(svg, size) {
  return new Resvg(svg, { fitTo: { mode: "width", value: size } }).render().asPng();
}

function tauriIcon(source, out) {
  const cli = join(root, "node_modules/.bin/tauri");
  execFileSync(cli, ["icon", source, "-o", out], { stdio: "ignore" });
}

const tmp = mkdtempSync(join(tmpdir(), "pvpn-icons-"));
try {
  // macOS draws icons inside a safe area; other platforms use the full canvas.
  const padded = join(tmp, "padded.png");
  const tight = join(tmp, "tight.png");
  writeFileSync(padded, png(iconSvg(), 1024));
  writeFileSync(tight, png(iconSvg({ tileRect: { x: 40, y: 40, size: 944, radius: 212 } }), 1024));

  tauriIcon(tight, iconsDir);
  const mac = join(tmp, "mac");
  tauriIcon(padded, mac);
  copyFileSync(join(mac, "icon.icns"), join(iconsDir, "icon.icns"));
  // Mobile targets are not built.
  rmSync(join(iconsDir, "android"), { recursive: true, force: true });
  rmSync(join(iconsDir, "ios"), { recursive: true, force: true });
} finally {
  rmSync(tmp, { recursive: true, force: true });
}

// Tray: Windows and Linux panels vary between light and dark, so the tray
// uses a solid tile that reads on both. Grey when disconnected.
const trayTile = { x: 64, y: 64, size: 896, radius: 200 };
for (const [name, tile] of [
  ["connected", ACCENT],
  ["disconnected", "#71717A"],
]) {
  writeFileSync(join(trayDir, `${name}.png`), png(iconSvg({ tile, tileRect: trayTile }), 64));
}
// macOS menu bar: template images (black + alpha), tinted by the system.
writeFileSync(join(trayDir, "template-connected.png"), png(iconSvg({ tile: null, glyph: "#000000", innerOpacity: 0.55 }), 44));
writeFileSync(join(trayDir, "template-disconnected.png"), png(iconSvg({ tile: null, glyph: "#000000", glyphOpacity: 0.45, innerOpacity: 0.55 }), 44));

// Website favicons (the SVG favicon lives in apps/website/app/icon.svg).
const pub = join(root, "apps/website/public");
mkdirSync(pub, { recursive: true });
writeFileSync(join(pub, "apple-touch-icon.png"), png(iconSvg({ tileRect: { x: 0, y: 0, size: 1024, radius: 0 } }), 180));
writeFileSync(join(root, "packages/ui/src/brand/icon.svg"), iconSvg() + "\n");
console.log("icons written");
