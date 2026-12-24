import assert from "node:assert/strict";
import { test } from "node:test";
import { change } from "../src/softkeys.ts";
import { Pinch, View } from "../src/view.ts";

test("a keyboard on the screen types, corrects and deletes", () => {
  assert.deepEqual(change("ech", "echo"), { deleted: 0, added: "o" });
  assert.deepEqual(change("\nteh", "\nthe "), { deleted: 2, added: "he " });
  assert.deepEqual(change("\n\n", "\n"), { deleted: 1, added: "" });
  // One key press deletes all of it.
  assert.deepEqual(change("a😀", "a"), { deleted: 1, added: "" });
});

const room = { left: 0, top: 0, width: 400, height: 800 };
const size = { width: 1600, height: 900 };

test("two fingers zoom around the place between them", () => {
  const view = new View();
  assert.deepEqual(view.place(size, 0.25, room), { left: 0, top: 287, width: 400, height: 225 });
  view.follow([{ x: 150, y: 400 }, { x: 250, y: 400 }], [{ x: 0, y: 400 }, { x: 400, y: 400 }]);
  assert.deepEqual(view.place(size, 0.25, room), { left: -600, top: -52, width: 1600, height: 900 });
  // It neither leaves the screen nor gets smaller than that.
  view.follow([{ x: 0, y: 0 }, { x: 100, y: 0 }], [{ x: 900, y: 900 }, { x: 1000, y: 900 }]);
  assert.equal(view.place(size, 0.25, room).left, 0);
  view.follow([{ x: 0, y: 0 }, { x: 400, y: 0 }], [{ x: 0, y: 0 }, { x: 4, y: 0 }]);
  assert.equal(view.place(size, 0.25, room).width, 400);
});

test("a desktop that fits doesn't zoom", () => {
  const view = new View();
  view.place({ width: 400, height: 800 }, 1, room);
  assert.equal(view.canZoom, false);
});

test("a keyboard can't hide the place where someone writes", () => {
  const view = new View();
  const all = { width: 400, height: 800 };
  const above = { ...room, height: 450 };
  view.place(all, 1, room);
  assert.equal(view.reveal(600, 450), 198);
  assert.equal(view.place(all, 1, above).top, -198);
  // What it covers can be moved up too, but no further.
  assert.equal(view.canZoom, true);
  view.reveal(5000, 450);
  assert.equal(view.place(all, 1, above).top, -350);
  assert.equal(view.place(all, 1, room).top, 0);
});

test("one finger is for the desktop, and two are not", () => {
  const heard: string[] = [];
  const pinch = new Pinch(
    ({ pointerId }) => heard.push(`start ${pointerId}`),
    () => heard.push("stop"),
    () => heard.push("zoom"),
  );
  const finger = (pointerId: number, clientX: number) =>
    ({ pointerId, clientX, clientY: 0 }) as PointerEvent;

  pinch.down(finger(1, 0));
  assert.equal(pinch.move(finger(1, 2)), false);
  assert.equal(pinch.move(finger(1, 20)), true);
  assert.equal(pinch.up(finger(1, 20)), true);
  assert.deepEqual(heard.splice(0), ["start 1"]);

  // A tap that is over before anyone knows is still one.
  pinch.down(finger(1, 0));
  assert.equal(pinch.up(finger(1, 0)), true);
  assert.deepEqual(heard.splice(0), ["start 1"]);

  pinch.down(finger(1, 0));
  pinch.down(finger(2, 50));
  assert.equal(pinch.move(finger(2, 80)), false);
  assert.equal(pinch.up(finger(1, 0)), false);
  assert.equal(pinch.move(finger(2, 90)), false);
  assert.equal(pinch.up(finger(2, 90)), false);
  assert.deepEqual(heard, ["zoom"]);
});
