import assert from "node:assert/strict";
import { test } from "node:test";
import { ago, matches, wordsOf } from "../src/cards.ts";
import { type Card, Desk, History, NOW, type Shelf, type Wanted, withNow } from "../src/clippings.ts";
import { bodyOf, type Face, thingsOf } from "../src/face.ts";

const NOTHING = new Uint8Array();

function card(id: string, text: string, more: Partial<Face> = {}): Card {
  const source = { desktop: "wing", app: "Writer", color: "", isTerminal: false };
  const face = { text, rich: null, link: null, picture: null, parts: [], source, groups: [], isEdited: false };
  return {
    ...{ id, at: 1, changed: 1, bytes: 1, kinds: [], isKept: false, icon: "", display: 1, name: "" },
    face: { ...face, ...more },
  };
}

test("times are easy to read", () => {
  const now = new Date(2026, 5, 17, 9).getTime();
  const [minute, hour] = [60_000, 3_600_000];
  assert.equal(ago(now - 20_000, now), "Just now");
  assert.equal(ago(now - 2 * minute, now), "2 minutes ago");
  assert.equal(ago(now - hour, now), "1 hour ago");
  assert.equal(ago(now - 26 * hour, now), "yesterday");
  assert.equal(ago(now - 8 * 24 * hour, now), "last week");
  // A clock that is a bit ahead.
  assert.equal(ago(now + minute, now), "Just now");
});

test("a search looks at everything that a card shows", () => {
  const one = card("a", "At 20°, Lift peaks");
  assert.ok(matches(one, wordsOf("lift")));
  assert.ok(matches(one, wordsOf("  PEAKS  wing writer ")));
  assert.ok(!matches(one, wordsOf("lift drag")));
});

test("answers go to whoever asked", async () => {
  const said: Wanted[] = [];
  const desk = new Desk((wanted) => said.push(wanted));
  const faces = desk.ask({ does: "get", piece: "face", ids: ["a", "b"] }, undefined, 2);
  const gone = desk.ask({ does: "paste", id: "c" });
  const done = desk.ask({ does: "clear" });
  desk.hear({ tells: "piece", piece: "face", id: "a" }, NOTHING);
  desk.hear({ tells: "piece", piece: "face", id: "b" }, NOTHING);
  desk.hear({ tells: "problem", reason: "This card is gone" }, NOTHING);
  desk.hear({ tells: "done" }, NOTHING);
  assert.equal((await faces).length, 2);
  await assert.rejects(gone, /gone/);
  await done;
  const never = desk.ask({ does: "list" });
  desk.startOver();
  await assert.rejects(never);
  assert.equal(said.length, 4);
});

test("a body comes apart as it was put together", () => {
  const things = [
    { kind: "text" as const, data: new Uint8Array([1, 2]) },
    { kind: "image" as const, data: new Uint8Array([3]) },
  ];
  const body = bodyOf(things);
  assert.deepEqual(thingsOf(body, [["text", 2], ["image", 1]]), things);
  assert.throws(() => thingsOf(body, [["text", 1]]));
});

test("cards leave a group that is deleted, and stay in the others", async () => {
  const cards = new Map([["a", card("a", "one", { groups: ["x", "y"] })]]);
  const groups = new Map(["x", "y"].map((id) => [id, { name: id, color: "#000000", at: 1 }]));
  const write = (what: unknown) => new TextEncoder().encode(JSON.stringify(what));
  const shelf: Shelf = {
    list: async () => ({ clippings: [...cards.values()], groups: [...groups.keys()] }),
    read: async (piece, ids) =>
      new Map(ids.map((id) => [id, write(piece === "face" ? cards.get(id)!.face : groups.get(id))])),
    save: async (clipping, face) => {
      cards.set(clipping.id, { ...clipping, changed: clipping.changed + 1, face });
    },
    put: async () => {},
    delete: async () => {},
    deleteGroup: async (id) => void groups.delete(id),
    clear: async () => {},
  };
  const history = new History(shelf);
  await history.refresh();
  await history.deleteGroup("x");
  assert.deepEqual(history.cards[0]!.face.groups, ["y"]);
  assert.ok(history.cards[0]!.isKept);
  await history.deleteGroup("y");
  assert.ok(!history.cards[0]!.isKept);
});

test("what is on the clipboard goes first, and only once", () => {
  const all = [card("1", "apple"), card("2", "banana")];
  const ids = (now?: Card) => withNow(all, now).map(({ id }) => id);
  assert.deepEqual(ids(), ["1", "2"]);
  assert.deepEqual(ids(card(NOW, "cherry")), [NOW, "1", "2"]);
  assert.deepEqual(ids(card(NOW, "banana")), ["2", "1"]);
});
