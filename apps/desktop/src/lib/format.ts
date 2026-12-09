/** 01:24:08 */
export function formatElapsed(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  const p = (n: number) => String(n).padStart(2, "0");
  return `${p(Math.floor(s / 3600))}:${p(Math.floor(s / 60) % 60)}:${p(s % 60)}`;
}

/** Decimal units, one decimal place from KB on: 24.8 MB */
export function formatBytes(bytes: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let v = bytes;
  let i = 0;
  while (v >= 1000 && i < units.length - 1) {
    v /= 1000;
    i++;
  }
  return i === 0 ? `${bytes} B` : `${v.toFixed(v >= 100 ? 0 : 1)} ${units[i]}`;
}

/** Throughput in bits per second: 850 Kbps, 1.2 Mbps, 100 Mbps. */
export function formatBps(bps: number): { value: string; unit: string } {
  const units = ["Kbps", "Mbps", "Gbps"];
  let v = bps / 1000;
  let i = 0;
  while (v >= 1000 && i < units.length - 1) {
    v /= 1000;
    i++;
  }
  return { value: v >= 10 || v === 0 ? String(Math.round(v)) : v.toFixed(1), unit: units[i] };
}

/** "100 / 20 Mbps", or "850 Kbps / 1.2 Mbps" when the units differ (down / up). */
export function formatRatePair(down: number, up: number): string {
  const d = formatBps(down);
  const u = formatBps(up);
  return d.unit === u.unit ? `${d.value} / ${u.value} ${u.unit}` : `${d.value} ${d.unit} / ${u.value} ${u.unit}`;
}
