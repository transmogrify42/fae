import assert from "node:assert/strict";
import { test } from "node:test";
import { bars, zoom } from "../src/timeline.ts";

const stretches = [
  { at: 0, app: "Editor", title: "one" },
  { at: 100, app: "Editor", title: "two" },
  { at: 200, app: "", title: "" },
  { at: 300, app: "Terminal", title: "" },
  { at: 302, app: "Browser", title: "" },
];

test("an app has one bar, whatever its titles are", () => {
  assert.deepEqual(bars(stretches, 500, { from: 50, to: 500 }, 1), [
    { from: 50, to: 200, app: "Editor" },
    { from: 300, to: 302, app: "Terminal" },
    { from: 302, to: 500, app: "Browser" },
  ]);
});

test("a very short stretch goes to its neighbor", () => {
  assert.deepEqual(bars(stretches, 500, { from: 250, to: 500 }, 10), [
    { from: 300, to: 500, app: "Browser" },
  ]);
});

test("zooming keeps what is under the mouse, and never leaves the recording", () => {
  const whole = { from: 0, to: 100_000 };
  assert.deepEqual(zoom(whole, 0.5, 50_000, whole), { from: 25_000, to: 75_000 });
  assert.deepEqual(zoom(whole, 0.5, 0, whole), { from: 0, to: 50_000 });
  assert.deepEqual(zoom({ from: 0, to: 50_000 }, 4, 40_000, whole), whole);
  assert.deepEqual(zoom({ from: 0, to: 20_000 }, 0.01, 10_000, whole), { from: 5000, to: 15_000 });
});
