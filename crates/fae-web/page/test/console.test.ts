import assert from "node:assert/strict";
import { test } from "node:test";
import { roundUp } from "../src/console-charts.ts";
import { connection, csv, headline, memory, time } from "../src/console-text.ts";

test("the headline says what needs an administrator", () => {
  const load = { processors: 8, processor: 0.5, memory: 0.5, graphics: null, encoder: null };
  const one = { name: "s1", load, isResting: false, desktops: [] };
  assert.deepEqual(headline([one]), { title: "No desktops on s1", about: "" });
  const away = { name: "s2", problem: "it takes too long to answer" };
  const resting = { ...one, name: "s3", isResting: true };
  assert.deepEqual(headline([one, away, resting]), {
    title: "No desktops on 2 servers",
    about: "s2 doesn\u2019t answer. s3 takes no new desktops.",
  });
  assert.equal(headline([away]).title, "No server answers");
  const off = { name: "s4", power: "off" } as const;
  assert.deepEqual(headline([one, off]), { title: "No desktops on s1", about: "1 server is off." });
  assert.equal(headline([off]).title, "All servers are off");
});

test("numbers are easy to read", () => {
  assert.deepEqual([time(5), time(90), time(60 * 20), time(60 * 72)], ["5 min", "1.5 h", "20 h", "3 days"]);
  assert.deepEqual([memory(5e8), memory(3.21e9)], ["500 MB", "3.2 GB"]);
  assert.deepEqual([0, 3, 4, 7, 11, 60].map(roundUp), [4, 4, 4, 10, 20, 100]);
});

test("a connection says how well it works and who is there", () => {
  const person = { address: null, kilobits: 2500, pictures: 30, milliseconds: 12 };
  const zoe = { ...person, name: "zoe", role: "owner" };
  const guest = { ...person, name: "Al", role: "watching" };
  assert.deepEqual(connection([zoe, guest]), ["12 ms delay, 2.5 Mbit/s", "With Al"]);
  assert.deepEqual(connection([]), ["Not connected", ""]);
});

test("names can't become formulas or break the table", () => {
  assert.equal(csv([["=1+1", 'a "b", c', -5, null]]), `'=1+1,"a ""b"", c",-5,\r\n`);
});
