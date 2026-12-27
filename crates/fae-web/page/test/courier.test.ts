import assert from "node:assert/strict";
import { test } from "node:test";
import { Message } from "capnp-es";
import type { Item, ToPage, Transfer } from "../src/between.ts";
import { Courier } from "../src/courier.ts";
import { FilesTold, FilesWanted } from "../src/messages.ts";
import { foldersOf } from "../src/tree.ts";

/** A desktop that refuses what is called "bad", and a page. */
class Desktop {
  courier = new Courier(
    (message: ToPage) => message.tells === "copying" && this.news.push(message.transfer),
    (write) => {
      const message = new Message().initRoot(FilesWanted);
      write(message);
      this.wanted.push(message);
    },
  );
  news: Transfer[] = [];
  wanted: FilesWanted[] = [];
  there: string[] = [];
  /** What each file that is on its way still needs. */
  going = new Map<bigint, { path: string; name: string; size: bigint }>();

  constructor(makeFolders = true) {
    this.say((told) => {
      Object.assign(told._initMayUse(), { send: true, get: true, makeFolders });
    });
  }

  say(write: (told: FilesTold) => void): void {
    const told = new Message().initRoot(FilesTold);
    write(told);
    this.courier.hear(told);
  }

  upload(name: string, is: Item["is"], key = -1): void {
    this.courier.wish({ does: "upload folder", key, name, folder: "/home" });
    this.courier.wish({ does: "fill folder", key, is });
  }

  /** Answers so many things, or all. */
  async answer(most = Infinity): Promise<void> {
    for (let count = 0; count < most; count++) {
      // Files are read in between.
      await new Promise((resolve) => setTimeout(resolve, 1));
      const wanted = this.wanted.shift();
      if (!wanted) {
        return;
      }
      switch (wanted.which()) {
        case FilesWanted.MAKE_FOLDER:
          this.#end(wanted.makeFolder, "/");
          break;
        case FilesWanted.SEND: {
          const { number, path, name, size } = wanted.send;
          this.going.set(number, { path, name, size });
          if (size === 0n) {
            this.#end(wanted.send, "");
          }
          break;
        }
        case FilesWanted.PART: {
          const { number } = wanted.part;
          this.#end({ number, ...this.going.get(number)! }, "");
        }
      }
    }
  }

  #end(file: { number: bigint; path: string; name: string }, slash: string): void {
    const { number, path, name } = file;
    this.going.delete(number);
    if (name === "bad") {
      this.say((told) => Object.assign(told._initStopped(), { number, reason: "No" }));
    } else {
      this.there.push(`${path}/${name}${slash}`);
      this.say((told) => Object.assign(told._initDone(), { number, path, name }));
    }
  }
}

const file = (name: string, text = name): Item => ({ name, is: new File([text], name) });

test("a folder goes with everything in it", async () => {
  const desktop = new Desktop();
  const inside = { name: "in", is: [file("c"), { name: "empty", is: [] }] };
  desktop.upload("data", [file("a"), inside, file(".b", "")]);
  await desktop.answer();
  const expected = ["", ".b", "a", "in/", "in/c", "in/empty/"].map((path) => `/home/data/${path}`);
  assert.deepEqual(desktop.there.sort(), expected);
  assert.ok(desktop.news.every(({ key, name }) => key === -1 && name === "data"));
  const { state, text } = desktop.news.at(-1)!;
  assert.deepEqual([state, text], ["done", "/home"]);
});

test("the rest of a folder goes if something in it can't", async () => {
  const desktop = new Desktop();
  const inside = { name: "bad", is: [file("c"), file("d")] };
  desktop.upload("data", [file("a"), inside, { name: "e", is: "It can't be read." }]);
  await desktop.answer();
  assert.deepEqual(desktop.there, ["/home/data/", "/home/data/a"]);
  const { state, text } = desktop.news.at(-1)!;
  assert.equal(state, "failed");
  assert.equal(text, "4 of 5 items couldn't be uploaded. e: It can't be read.");

  desktop.upload("bad", [file("a")], -2);
  await desktop.answer();
  assert.equal(desktop.news.at(-1)!.text, "No");
});

test("a folder goes on after a new connection", async () => {
  const desktop = new Desktop();
  const names = Array.from({ length: 20 }, (_, number) => `${number}`);
  desktop.upload("data", names.map((name) => file(name)));
  await desktop.answer(12);
  assert.ok(desktop.there.length > 1 && desktop.there.length < 20);
  desktop.wanted = [];
  desktop.courier.connected();
  await desktop.answer();
  assert.equal(new Set(desktop.there).size, 21);
  assert.equal(desktop.there.length, 21);
  assert.equal(desktop.news.at(-1)!.state, "done");
});

test("cancel stops all of a folder", async () => {
  const desktop = new Desktop();
  desktop.upload("data", Array.from({ length: 20 }, (_, number) => file(`${number}`)));
  await desktop.answer(1);
  await new Promise((resolve) => setTimeout(resolve, 5));
  desktop.wanted = [];
  desktop.courier.wish({ does: "stop copying", key: -1 });
  assert.deepEqual(desktop.wanted.map((wanted) => wanted.which()), Array(4).fill(FilesWanted.STOP));
  await desktop.answer();
  assert.equal(desktop.there.length, 1);
});

test("older desktops only take files", () => {
  const desktop = new Desktop(false);
  desktop.upload("data", [file("a")]);
  assert.equal(desktop.wanted.length, 0);
  assert.match(desktop.news.at(-1)!.text, /restarted/);
});

test("the folders of what someone has chosen are found by their paths", () => {
  const files = ["data/a", "data/in/deep/b", "data/in/c"].map((webkitRelativePath) =>
    Object.assign(new File([], webkitRelativePath.split("/").at(-1)!), { webkitRelativePath }),
  );
  const names = (is: Item["is"]): unknown =>
    Array.isArray(is) ? is.map((item) => [item.name, names(item.is)]) : "file";
  assert.deepEqual(foldersOf(files).map(({ name, is }) => [name, names(is)]), [
    ["data", [["a", "file"], ["in", [["deep", [["b", "file"]]], ["c", "file"]]]]],
  ]);
});
