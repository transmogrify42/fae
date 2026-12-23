import assert from "node:assert/strict";
import { test } from "node:test";
import { Message } from "capnp-es";
import { chosen, runs } from "../src/blocks.ts";
import { Joiner } from "../src/connection.ts";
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
