import { describe, expect, it } from "vitest";
import { formatBps, formatBytes, formatElapsed, formatRatePair } from "./format";

describe("format", () => {
  it("formats elapsed time as HH:MM:SS", () => {
    expect(formatElapsed(0)).toBe("00:00:00");
    expect(formatElapsed(5048)).toBe("01:24:08");
    expect(formatElapsed(100 * 3600 + 1)).toBe("100:00:01");
    expect(formatElapsed(-5)).toBe("00:00:00");
  });
  it("formats bytes with decimal units", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(999)).toBe("999 B");
    expect(formatBytes(24_800_000)).toBe("24.8 MB");
    expect(formatBytes(1_500_000_000)).toBe("1.5 GB");
    expect(formatBytes(512_000_000)).toBe("512 MB");
  });
  it("formats throughput as down / up", () => {
    expect(formatBps(0)).toEqual({ value: "0", unit: "Kbps" });
    expect(formatBps(850_000)).toEqual({ value: "850", unit: "Kbps" });
    expect(formatBps(1_240_000)).toEqual({ value: "1.2", unit: "Mbps" });
    expect(formatRatePair(100_000_000, 100_000_000)).toBe("100 / 100 Mbps");
    expect(formatRatePair(1_000_000, 5_000_000)).toBe("1.0 / 5.0 Mbps");
    expect(formatRatePair(850_000, 1_200_000)).toBe("850 Kbps / 1.2 Mbps");
  });
});
