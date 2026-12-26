import assert from "node:assert/strict";
import { test } from "node:test";
import { milliseconds } from "../src/asking.ts";
import { clock } from "../src/recordings.ts";

test("agents write times like any player", () => {
  assert.deepEqual(["0:07", "1:01", "1:02:05"].map(milliseconds), [7000, 61_000, 3_725_000]);
});

test("the clock of a question has the time zone", () => {
  const now = new Date("2026-12-26T09:12:34Z");
  assert.match(clock(now), /^2026-12-\d\dT\d\d:\d\d:34[+-]\d\d:\d\d$/);
  assert.equal(Date.parse(clock(now)), now.getTime());
});
