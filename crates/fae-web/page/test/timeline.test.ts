import assert from "node:assert/strict";
import { test } from "node:test";
import { bars, busyness, zoom } from "../src/timeline.ts";

const stretches = [
  { at: 0, app: "Editor", title: "one", kind: "" },
  { at: 100, app: "Editor", title: "two", kind: "" },
  { at: 200, app: "", title: "", kind: "" },
  { at: 300, app: "Terminal", title: "", kind: "" },
  { at: 302, app: "Browser", title: "", kind: "" },
];

test("an app has one bar, whatever its titles are", () => {
  assert.deepEqual(bars(stretches, 500, { from: 50, to: 500 }, 1), [
    { from: 50, to: 200, app: "Editor", isMeant: true },
    { from: 300, to: 302, app: "Terminal", isMeant: true },
    { from: 302, to: 500, app: "Browser", isMeant: true },
  ]);
});

test("a very short stretch goes to its neighbor", () => {
  assert.deepEqual(bars(stretches, 500, { from: 250, to: 500 }, 10), [
    { from: 300, to: 500, app: "Browser", isMeant: true },
  ]);
});

test("bars differ where only one of an app's kinds is meant", () => {
  const pages = [
    { at: 0, app: "Browser", title: "Inbox", kind: "Email" },
    { at: 100, app: "Browser", title: "News", kind: "News" },
  ];
  const only = { app: "", kind: "News" };
  assert.deepEqual(bars(pages, 200, { from: 0, to: 200 }, 1, only), [
    { from: 0, to: 100, app: "Browser", isMeant: false },
    { from: 100, to: 200, app: "Browser", isMeant: true },
  ]);
});

test("zooming keeps what is under the mouse, and never leaves the recording", () => {
  const whole = { from: 0, to: 100_000 };
  assert.deepEqual(zoom(whole, 0.5, 50_000, whole), { from: 25_000, to: 75_000 });
  assert.deepEqual(zoom(whole, 0.5, 0, whole), { from: 0, to: 50_000 });
  assert.deepEqual(zoom({ from: 0, to: 50_000 }, 4, 40_000, whole), whole);
  assert.deepEqual(zoom({ from: 0, to: 20_000 }, 0.01, 10_000, whole), { from: 5000, to: 15_000 });
});

test("how much people did is spread over the parts", () => {
  const busy = [
    { since: 100, until: 200, percent: 80 },
    { since: 200, until: 300, percent: 40 },
  ];
  const shares = busyness(busy, { from: 50, to: 450 }, 4).map((share) => share.toFixed(2));
  // Half of the first part is before anything has happened.
  assert.deepEqual(shares, ["0.40", "0.60", "0.20", "0.00"]);
});
