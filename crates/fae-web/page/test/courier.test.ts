import assert from "node:assert/strict";
import { test } from "node:test";
import { Message } from "capnp-es";
import type { Item, ToPage, Transfer } from "../src/between.ts";
import { Courier, PART } from "../src/courier.ts";
import { FilesTold, FilesWanted } from "../src/messages.ts";
import { foldersOf } from "../src/tree.ts";

/** A desktop that refuses what is called "bad", and a page. */
class Desktop {
  files: Blob[] = [];
  courier = new Courier(
    (message: ToPage) => {
      if (message.tells === "copying") {
        this.news.push(message.transfer);
      } else if (message.tells === "downloaded") {
        this.files.push(message.file);
      }
    },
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

  constructor(makeFolders = true, pause = false) {
    this.say((told) => {
      Object.assign(told._initMayUse(), { send: true, get: true, makeFolders, pause });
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

const wait = (): Promise<void> => new Promise((resolve) => setTimeout(resolve, 5));

/** Those that were asked for since the last time. */
async function next(desktop: Desktop): Promise<FilesWanted[]> {
  await wait();
  return desktop.wanted.splice(0);
}

const bytesOf = (parts: FilesWanted[]): number[] =>
  parts.flatMap((wanted) => [...wanted.part.data.toUint8Array()]);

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

test("an upload goes on from where the desktop says", async () => {
  const desktop = new Desktop(true, true);
  const data = Uint8Array.from({ length: 2 * PART + 9 }, (_, index) => index % 251);
  desktop.courier.wish({ does: "upload", files: [new File([data], "a")], folder: "/home" });
  const [first, ...parts] = await next(desktop);
  const { number, key, changed, isAgain } = first!.send;
  assert.ok(!isAgain && key.length === 16 && changed > 0n);
  assert.deepEqual(bytesOf(parts), [...data.subarray(0, 2 * PART)]);
  desktop.courier.wish({ does: "pause copying", key: 1 });
  const [paused, ...none] = await next(desktop);
  assert.deepEqual([paused!.pause, none.length], [number, 0]);
  assert.equal(desktop.news.at(-1)!.state, "paused");
  // A new connection doesn't wake it, and it doesn't hold up others.
  desktop.courier.connected();
  const others = ["b", "c", "d", "e"].map((name) => new File([name], name));
  desktop.courier.wish({ does: "upload", files: others, folder: "/home" });
  const asked = (await next(desktop)).filter((wanted) => wanted.which() === FilesWanted.SEND);
  assert.deepEqual(asked.map((wanted) => wanted.send.name), ["b", "c", "d", "e"]);

  desktop.courier.wish({ does: "stop copying", key: 2 });
  await next(desktop);
  desktop.courier.wish({ does: "resume copying", key: 1 });
  const [again, ...early] = await next(desktop);
  assert.ok(again!.send.isAgain && early.length === 0);
  assert.deepEqual([...again!.send.key.toUint8Array()], [...key.toUint8Array()]);
  desktop.say((told) => Object.assign(told._initOpened(), { number: again!.send.number, from: BigInt(PART) }));
  assert.deepEqual(bytesOf(await next(desktop)), [...data.subarray(PART)]);
  desktop.courier.wish({ does: "pause copying", key: 1 });
  desktop.courier.wish({ does: "stop copying", key: 1 });
  const kinds = (await next(desktop)).map((wanted) => wanted.which());
  assert.deepEqual(kinds, [FilesWanted.PAUSE, FilesWanted.FORGET]);
});

test("a download goes on with what is here", async () => {
  const desktop = new Desktop(true, true);
  const open = (number: bigint, size: bigint, changed: bigint, from: bigint): void =>
    desktop.say((told) => Object.assign(told._initOpened(), { number, name: "a", size, changed, from }));
  const part = (number: bigint, text: string): void =>
    desktop.say((told) => {
      const part = told._initPart();
      part.number = number;
      part._initData(text.length).copyBuffer(new TextEncoder().encode(text));
    });
  desktop.courier.wish({ does: "download", path: "/home/a", size: 9 });
  open(1n, 9n, 5n, 0n);
  part(1n, "123");
  desktop.courier.wish({ does: "pause copying", key: 1 });
  // This was still on its way.
  part(1n, "456");
  await next(desktop);
  desktop.courier.wish({ does: "resume copying", key: 1 });
  const { from, size, changed } = (await next(desktop))[0]!.get;
  assert.deepEqual([from, size, changed], [3n, 9n, 5n]);
  open(2n, 9n, 5n, 3n);
  part(2n, "456");
  desktop.courier.connected();
  open(3n, 9n, 5n, 6n);
  part(3n, "789");
  assert.equal(await desktop.files[0]!.text(), "123456789");

  // Another version starts over.
  desktop.courier.wish({ does: "download", path: "/home/a", size: 9 });
  open(4n, 9n, 5n, 0n);
  part(4n, "123");
  desktop.courier.connected();
  open(5n, 3n, 6n, 0n);
  part(5n, "new");
  assert.equal(await desktop.files[1]!.text(), "new");
});

test("the desktop makes a video before it sends it", async () => {
  const desktop = new Desktop(true, true);
  desktop.courier.wish({ does: "export video", recording: "7", name: "a.mp4", since: 1000, until: 2500 });
  const { file, since, until } = (await next(desktop))[0]!.getVideo;
  assert.deepEqual([file.path, file.name, since, until], ["7", "a.mp4", 1000, 2500]);
  desktop.say((told) => Object.assign(told._initMaking(), { number: 1n, percent: 40 }));
  assert.equal(desktop.news.at(-1)!.percent, 40);
  desktop.say((told) => Object.assign(told._initOpened(), { number: 1n, name: "a.mp4", size: 3n }));
  desktop.say((told) => {
    const part = told._initPart();
    part.number = 1n;
    part._initData(3).copyBuffer(new TextEncoder().encode("123"));
  });
  const { percent, state } = desktop.news.at(-1)!;
  assert.deepEqual([percent, state], [undefined, "done"]);
  assert.equal(await desktop.files[0]!.text(), "123");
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
