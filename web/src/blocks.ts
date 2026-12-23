// Pictures are divided into blocks. Messages count them in rows from the top: first how many
// are not chosen, then how many are, and so on.

/** Blocks have this many pixels on each side. */
export const SIDE = 16;

/** Returns 1 for each chosen block and 0 for the others. */
export function chosen(counts: Uint8Array, blocks: number): Uint8Array {
  const result = new Uint8Array(blocks);
  let from = 0;
  counts.forEach((count, i) => {
    if (i % 2 === 1) {
      result.fill(1, from, from + count);
    }
    from += count;
  });
  return result;
}

/** Returns where chosen blocks begin and end, joining those next to each other. */
export function runs(chosen: Uint8Array): [number, number][] {
  const result: [number, number][] = [];
  for (let from = chosen.indexOf(1); from !== -1; ) {
    const next = chosen.indexOf(0, from);
    const to = next === -1 ? chosen.length : next;
    result.push([from, to]);
    from = chosen.indexOf(1, to);
  }
  return result;
}
