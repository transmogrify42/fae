import assert from "node:assert/strict";
import { test } from "node:test";
import { pieceAt, taken } from "../src/player.ts";
import { length } from "../src/recordings.ts";

test("the messages of a piece come out as they went in", () => {
  const bytes = new Uint8Array([1, 0, 0, 0, 2, 0, 0, 0, 7, 8, 0, 1, 0, 0, 1, 0, 0, 0, 9]);
  assert.deepEqual(
    taken(bytes).map(({ at, bytes }) => [at, ...bytes]),
    [
      [1, 7, 8],
      [256, 9],
    ],
  );
});

test("each time is in the piece that starts before it", () => {
  const pieces = [0, 100, 250].map((start, number) => ({ number, start }));
  assert.deepEqual(
    [0, 99, 100, 249, 900].map((at) => pieceAt(pieces, at)),
    [0, 0, 1, 1, 2],
  );
  // It can have forgotten the beginning.
  assert.equal(pieceAt(pieces.slice(1), 20), 0);
});

test("lengths read like on any player", () => {
  assert.deepEqual([0, 61_500, 3_725_000].map(length), ["0:00", "1:01", "1:02:05"]);
});
