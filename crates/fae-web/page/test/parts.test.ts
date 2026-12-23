import assert from "node:assert/strict";
import { test } from "node:test";
import { Message } from "capnp-es";
import { chosen, runs } from "../src/blocks.ts";
import { Joiner } from "../src/connection.ts";
import { Layout } from "../src/layout.ts";
import { ToClient } from "../src/messages.ts";
import { codec } from "../src/video.ts";

test("messages come back from parts of any size", () => {
  const messages = ["", "The desktop has ended", "x".repeat(1000)].map((reason) => {
    const message = new Message();
    message.initRoot(ToClient).ended = reason;
    return new Uint8Array(message.toArrayBuffer());
  });
  const all = new Uint8Array(messages.flatMap((message) => [...message]));
  for (const size of [1, 7, 8, 100, all.length]) {
    const joiner = new Joiner();
    const received: string[] = [];
    for (let from = 0; from < all.length; from += size) {
      for (const message of joiner.add(all.subarray(from, from + size))) {
        received.push(new Message(message, false).getRoot(ToClient).ended);
      }
    }
    assert.deepEqual(received, ["", "The desktop has ended", "x".repeat(1000)]);
  }
});

test("blocks are counted as the desktop does", () => {
  const counts = new Uint8Array([255, 0, 46, 9, 10, 255, 0, 65]);
  const blocks = chosen(counts, 640);
  assert.deepEqual(runs(blocks), [[301, 310], [320, 640]]);
  assert.deepEqual(runs(chosen(new Uint8Array(), 4)), []);
  assert.deepEqual(runs(chosen(new Uint8Array([0, 9]), 4)), [[0, 4]]);
});

test("a video can only start where its settings are", () => {
  const settings = [0, 0, 0, 1, 0x67, 0x42, 0xc0, 0x28, 0xda];
  const other = [0, 0, 1, 0x09, 0x10, 0, 0];
  assert.equal(codec(new Uint8Array([...other, ...settings])), "avc1.42c028");
  assert.equal(codec(new Uint8Array([0, 0, 0, 1, 0x41, 0x9a, 0x24, 0x6c, ...settings])), undefined);
});

test("the desktop hears once what each key types", () => {
  const layout = new Layout(false);
  const press = (code: string, key: string, held: string[] = []) =>
    layout.pressed({
      code,
      key,
      shiftKey: held.includes("Shift"),
      altKey: held.includes("Alt"),
      metaKey: held.includes("Meta"),
      getModifierState: (name: string) => held.includes(name),
    } as unknown as KeyboardEvent);
  const plain = new Map([["Semicolon", "ö"], ["Equal", "´"], ["Digit2", "2"]]);
  assert.deepEqual(layout.setPlain(plain), [
    { code: 39, level: 0, character: 0xf6 },
    { code: 39, level: 1, character: 0xd6 },
    { code: 13, level: 0, character: 0xb4 },
    { code: 3, level: 0, character: 0x32 },
  ]);
  assert.equal(press("Semicolon", "ö"), undefined);
  assert.deepEqual(press("Equal", "Dead"), { code: 13, level: 0, character: 0x301 });
  assert.deepEqual(press("Digit2", '"', ["Shift"]), { code: 3, level: 1, character: 0x22 });
  assert.deepEqual(press("AltRight", "AltGraph"), { code: 100, level: 0, character: 0 });
  assert.deepEqual(press("KeyQ", "@", ["AltGraph"]), { code: 16, level: 2, character: 0x40 });
  assert.equal(press("KeyQ", "@", ["AltGraph"]), undefined);
  assert.equal(press("KeyW", "W", ["CapsLock"]), undefined);
  assert.equal(press("Enter", "Enter"), undefined);
  layout.startOver();
  assert.deepEqual(press("Semicolon", "ö"), { code: 39, level: 0, character: 0xf6 });
});
