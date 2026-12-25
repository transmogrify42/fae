import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { Gatherer, Repeating } from "../src/lanes.ts";

/** What the server sends for a picture with 3000 bytes, then two parities, and then for a question. */
const packets = readFileSync(new URL("packets.txt", import.meta.url), "utf8")
  .trim()
  .split("\n")
  .map((line) => new Uint8Array(Buffer.from(line, "hex")));
const picture = Uint8Array.from({ length: 3000 }, (_, i) => i * 7);
const parts = 7;

test("a picture that lost some packets is whole with as much parity", () => {
  const messages: Uint8Array[] = [];
  const gatherer = new Gatherer((message) => messages.push(message), () => {});
  assert.equal(packets.length, parts + 5);
  for (const packet of packets.slice(0, parts + 1).filter((_, i) => i !== 1 && i !== 6)) {
    gatherer.packet(packet);
  }
  assert.equal(messages.length, 0);
  gatherer.packet(packets[parts + 1]!);
  gatherer.close();
  assert.deepEqual(messages, [picture]);
});

test("it asks for what is missing", async () => {
  const sent: Uint8Array[] = [];
  const gatherer = new Gatherer(() => {}, (packet) => sent.push(packet));
  for (const packet of packets.slice(0, parts).filter((_, i) => i !== 1 && i !== 2)) {
    gatherer.packet(packet);
  }
  await new Promise((resolve) => setTimeout(resolve, 40));
  gatherer.close();
  const question = sent.find((packet) => packet.length > 5);
  assert.deepEqual(question, Uint8Array.of(1, 2, 0, 0, 0, 2, 0, 0, 0, 2));
});

test("what was asked for completes the picture", () => {
  const messages: Uint8Array[] = [];
  const gatherer = new Gatherer((message) => messages.push(message), () => {});
  const arrived = packets.filter((_, i) => i !== 1 && i !== 2 && i !== parts && i !== parts + 1);
  // One of the two is lost again.
  for (const packet of arrived.filter((_, i) => i !== parts - 2)) {
    gatherer.packet(packet);
  }
  gatherer.close();
  assert.deepEqual(messages, [picture]);
});

test("what someone says is in the next packet too", () => {
  const repeating = new Repeating();
  assert.deepEqual(repeating.packet(Uint8Array.of(7, 8)), Uint8Array.of(6, 1, 0, 0, 0, 7, 8));
  assert.deepEqual(repeating.packet(Uint8Array.of(9)), Uint8Array.of(6, 2, 0, 0, 0, 9, 7, 8));
  assert.equal(repeating.packet(new Uint8Array(1200)), undefined);
  assert.deepEqual(repeating.packet(Uint8Array.of(5)), Uint8Array.of(6, 4, 0, 0, 0, 5));
});
