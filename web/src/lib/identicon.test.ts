import { describe, expect, it } from "vitest";
import { IDENTICON_SIZE, identicon } from "./identicon";

const SIZE = IDENTICON_SIZE;

describe("identicon", () => {
  it("is stable for a seed and differs between seeds", () => {
    const a = identicon("01a27fe3-5572-7183-91a1-686690efa825");
    expect(identicon("01a27fe3-5572-7183-91a1-686690efa825")).toEqual(a);
    const others = ["admin", "alice", "01a27fe3-5572-7183-91a1-686690efa826"].map(identicon);
    for (const other of others) expect(other).not.toEqual(a);
  });

  it("is mirrored left to right, never empty or full, and has a valid hue", () => {
    for (let i = 0; i < 500; i++) {
      const { cells, hue } = identicon(`seed-${i}`);
      expect(cells).toHaveLength(SIZE * SIZE);
      for (let row = 0; row < SIZE; row++) {
        for (let col = 0; col < SIZE; col++) {
          expect(cells[row * SIZE + col]).toBe(cells[row * SIZE + (SIZE - 1 - col)]);
        }
      }
      const filled = cells.filter(Boolean).length;
      expect(filled).toBeGreaterThan(0);
      expect(filled).toBeLessThan(SIZE * SIZE);
      expect(hue).toBeGreaterThanOrEqual(0);
      expect(hue).toBeLessThan(360);
    }
  });

  it("spreads hues across the wheel", () => {
    const buckets = new Set<number>();
    for (let i = 0; i < 200; i++) buckets.add(Math.floor(identicon(`id-${i}`).hue / 30));
    expect(buckets.size).toBe(12);
  });
});
