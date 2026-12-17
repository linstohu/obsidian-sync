// GitHub-style identicons: a 5×5 grid mirrored left to right, with the cells
// and the hue taken from a hash of a stable seed (an administrator's id), so
// renaming does not change the picture (docs/06 §5).

export const IDENTICON_SIZE = 5;

export type Identicon = {
  /** Row-major, IDENTICON_SIZE × IDENTICON_SIZE; true means filled. */
  cells: boolean[];
  /** 0–359, for an oklch() colour. */
  hue: number;
};

/** cyrb53: a small, well-distributed 53-bit string hash. */
function cyrb53(text: string): number {
  let h1 = 0xdeadbeef;
  let h2 = 0x41c6ce57;
  for (let i = 0; i < text.length; i++) {
    const ch = text.charCodeAt(i);
    h1 = Math.imul(h1 ^ ch, 2654435761);
    h2 = Math.imul(h2 ^ ch, 1597334677);
  }
  h1 = Math.imul(h1 ^ (h1 >>> 16), 2246822507) ^ Math.imul(h2 ^ (h2 >>> 13), 3266489909);
  h2 = Math.imul(h2 ^ (h2 >>> 16), 2246822507) ^ Math.imul(h1 ^ (h1 >>> 13), 3266489909);
  return 4294967296 * (2097151 & h2) + (h1 >>> 0);
}

export function identicon(seed: string): Identicon {
  const hash = cyrb53(seed);
  const half = Math.ceil(IDENTICON_SIZE / 2);
  // The low bits choose the cells of the left half (with the centre column).
  const bits = hash % 2 ** (IDENTICON_SIZE * half);
  // The high bits choose the hue, independent of the cells.
  const hue = Math.floor(hash / 2 ** 21) % 360;
  const cells = new Array<boolean>(IDENTICON_SIZE * IDENTICON_SIZE).fill(false);
  for (let row = 0; row < IDENTICON_SIZE; row++) {
    for (let col = 0; col < half; col++) {
      const on = Math.floor(bits / 2 ** (row * half + col)) % 2 === 1;
      cells[row * IDENTICON_SIZE + col] = on;
      cells[row * IDENTICON_SIZE + (IDENTICON_SIZE - 1 - col)] = on;
    }
  }
  // An empty or full grid says nothing: fall back to a centred cross.
  const filled = cells.filter(Boolean).length;
  if (filled === 0 || filled === cells.length) {
    cells.fill(false);
    for (let i = 0; i < IDENTICON_SIZE; i++) {
      cells[i * IDENTICON_SIZE + 2] = true;
      cells[2 * IDENTICON_SIZE + i] = true;
    }
  }
  return { cells, hue };
}
