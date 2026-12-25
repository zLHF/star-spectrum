import { describe, expect, it } from "vitest";
import { clamp01, hexToRgb, hexToRgba, lerpRgb, rgbToHex } from "./color";

describe("color utils", () => {
  it("parses 6-digit and 3-digit hex colors", () => {
    expect(hexToRgb("#22d3ee")).toEqual({ r: 34, g: 211, b: 238 });
    expect(hexToRgb("#f0a")).toEqual({ r: 255, g: 0, b: 170 });
  });

  it("falls back safely on invalid hex strings", () => {
    expect(hexToRgb("not-a-color", { r: 10, g: 20, b: 30 })).toEqual({ r: 10, g: 20, b: 30 });
  });

  it("linearly interpolates rgb values with clamping", () => {
    const a = { r: 0, g: 100, b: 200 };
    const b = { r: 100, g: 200, b: 0 };
    expect(lerpRgb(a, b, 0.5)).toEqual({ r: 50, g: 150, b: 100 });
    expect(lerpRgb(a, b, -2)).toEqual(a);
    expect(lerpRgb(a, b, 4)).toEqual(b);
  });

  it("round-trips rgbToHex and builds rgba strings", () => {
    expect(rgbToHex({ r: 16, g: 185, b: 129 })).toBe("#10b981");
    expect(hexToRgba("#ff0000", 0.5)).toBe("rgba(255, 0, 0, 0.500)");
    expect(clamp01(Number.NaN)).toBe(0);
  });
});
