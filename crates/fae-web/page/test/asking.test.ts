import assert from "node:assert/strict";
import { test } from "node:test";
import { milliseconds } from "../src/asking.ts";

test("agents write times like any player", () => {
  assert.deepEqual(["0:07", "1:01", "1:02:05"].map(milliseconds), [7000, 61_000, 3_725_000]);
});
