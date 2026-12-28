import assert from "node:assert/strict";
import { test } from "node:test";
import { Message } from "capnp-es";
import { chosen, runs } from "../src/blocks.ts";
import { whoWrites } from "../src/chat.ts";
import { begins } from "../src/written.ts";
import { started } from "../src/composer.ts";
import { Joiner } from "../src/connection.ts";
import { Pace } from "../src/courier.ts";
import { size, sorted, steps } from "../src/files.ts";
import { parse, plain } from "../src/markdown.ts";
import { Layout } from "../src/layout.ts";
import { ToClient } from "../src/messages.ts";
import { initials, isTooLarge, summary } from "../src/people.ts";
import { compare, convert } from "../src/plain.ts";
import { FRAME, Playing, RATE } from "../src/playing.ts";
import { describe } from "../src/quality.ts";
import { ON_THE_WAY, Rate } from "../src/rate.ts";
import { rate } from "../src/screen.ts";
import { fold, hits, outline } from "../src/shapes.ts";
import { Fingers, stylus } from "../src/touch.ts";
import { read } from "../src/gamepads.ts";
import { type Planes, codec, codecOfAv1, planes } from "../src/video.ts";

test("a screen's speed shows in when pictures are drawn", () => {
  const drawn = (each: number) => Array.from({ length: 41 }, (_, index) => index * each);
  assert.equal(rate(drawn(1000 / 60)), 60);
  assert.equal(rate(drawn(1000 / 144).map(Math.round)), 144);
  // One of them was late.
  assert.equal(rate(drawn(1000 / 120).toSpliced(20, 2)), 120);
  assert.equal(rate([5]), undefined);
});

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

test("the name of AV1 is found only where a video can start", () => {
  // From videos of 1920 by 1080 pixels, without and with a color for each pixel.
  const small = [18, 0, 10, 11, 0, 0, 0, 74, 171, 191, 195, 115, 75, 228, 1, 50, 143, 136];
  const full = [18, 0, 10, 11, 32, 0, 0, 74, 171, 191, 195, 115, 75, 228, 8, 50, 178, 153];
  assert.equal(codecOfAv1(new Uint8Array(small)), "av01.0.09M.08");
  assert.equal(codecOfAv1(new Uint8Array(full)), "av01.1.09M.08");
  assert.equal(codecOfAv1(new Uint8Array([0x12, 0, 0x32, 3, 1, 2, 3])), undefined);
});

test("colors are what the shader makes of them", () => {
  const [width, height] = [48, 16];
  const noise = (length: number, seed: number) =>
    Uint8Array.from({ length }, (_, i) => Math.imul(i + seed, 2654435761) >>> 24);
  const quarter = (width * height) / 4;
  const separate: Planes = {
    width,
    height,
    isFull: false,
    data: noise(quarter * 6, 1),
    layout: [
      { offset: 0, stride: width },
      { offset: quarter * 4, stride: width / 2 },
      { offset: quarter * 5, stride: width / 2 },
    ],
  };
  const shared: Planes = {
    width,
    height,
    isFull: false,
    data: noise(quarter * 6, 7),
    layout: [{ offset: 0, stride: width }, { offset: quarter * 4, stride: width }],
  };
  const full: Planes = {
    width,
    height,
    isFull: true,
    data: noise(quarter * 12, 3),
    layout: [0, 4, 8].map((start) => ({ offset: quarter * start, stride: width })),
  };
  const value = ({ data, layout }: Planes, plane: number, x: number, y: number) => {
    const isShared = layout.length === 2 && plane > 0;
    const { offset, stride } = layout[isShared ? 1 : plane]!;
    return data[offset + y * stride + (isShared ? x * 2 + plane - 1 : x)]!;
  };
  const limit = (value: number) => Math.min(Math.max(value, 0), 255);

  for (const [video, details] of [
    [separate, shared],
    [shared, separate],
    [shared, undefined],
    [full, undefined],
  ]) {
    const words = new Uint32Array(width * height);
    const pixels = new Uint8Array(words.buffer);
    // The details of the second block are out of date.
    convert(words, video!, details, new Uint8Array([0, 1, 0]), [0, height], [0, width]);
    for (let y = 0; y < height; y++) {
      for (let x = 0; x < width; x++) {
        const [across, down] = [1 - 2 * (x & 1), 1 - 2 * (y & 1)];
        const [column, row] = video!.isFull ? [x, y] : [x >> 1, y >> 1];
        const [u, v] = [0, 1].map((which) => {
          const plain = value(video!, 1 + which, column, row);
          if (!details || x >> 4 === 1) {
            return plain;
          }
          const place = column + (which * width) / 2;
          return limit(
            plain +
              across * (value(details, 0, place, row) - 128) +
              down * (value(details, 0, place, row + height / 2) - 128) +
              across * down * (value(details, 1 + which, column, row) - 128),
          );
        }) as [number, number];
        const light = (value(video!, 0, x, y) - 16) / 219;
        const [blue, red] = [(u - 128) / 224, (v - 128) / 224];
        const expected = [
          light + 1.5748 * red,
          light - 0.1873 * blue - 0.4681 * red,
          light + 1.8556 * blue,
        ];
        expected.forEach((color, i) => {
          const difference = pixels[(y * width + x) * 4 + i]! - limit(color * 255);
          assert.ok(Math.abs(difference) <= 0.51, `${x} ${y} ${i}: ${difference}`);
        });
      }
    }
  }
});

test("only blocks that have changed are drawn again", () => {
  const [width, height] = [40, 20];
  const chroma = { offset: 800, stride: 40 };
  const kinds = [
    [{ offset: 0, stride: 40 }, { offset: 800, stride: 20 }, { offset: 1000, stride: 20 }],
    [{ offset: 0, stride: 40 }, chroma],
  ];
  for (const layout of kinds) {
    const before: Planes = { width, height, isFull: false, data: new Uint8Array(1200), layout };
    const changes = (at: number[]) => {
      const now = { ...before, data: before.data.slice() };
      at.forEach((i) => (now.data[i] = 1));
      const changed = new Uint8Array(6);
      assert.ok(compare(now, before, changed));
      return [...changed];
    };
    assert.deepEqual(changes([]), [0, 0, 0, 0, 0, 0]);
    assert.deepEqual(changes([15, 40 * 19 + 39]), [1, 0, 0, 0, 0, 1]);
    // The last value of U and V, and one of the second block.
    assert.deepEqual(changes([1199]), [0, 0, 0, 0, 0, 1]);
    assert.deepEqual(changes([800 + (layout.length === 3 ? 8 : 16)]), [0, 1, 0, 0, 0, 0]);
    assert.equal(compare({ ...before, width: 32 }, before, new Uint8Array(6)), false);
  }
});

test("the list of people says who else is there", () => {
  const people = ["me", "Zoë", "Ana", "Bo"].map((name, i) => {
    return { number: BigInt(i), name, access: "watching", isYou: i === 0 } as const;
  });
  assert.equal(summary(people.slice(0, 2)), "With Zoë");
  assert.equal(summary(people.slice(0, 3)), "With Zoë and Ana");
  assert.equal(summary(people), "With 3 others");
});

test("people without a picture have initials", () => {
  const names = ["Zoë Müller", "ana maria de souza", "jdf", "bo.lee@example.com", "李 小龍", ""];
  assert.deepEqual(names.map(initials), ["ZM", "AS", "J", "BC", "李小", ""]);
});

test("shapes go from the first point to the last, and a pen ends at the hand", () => {
  const points = [[0, 0], [500, 500], [100, 50]].map(([x, y]) => ({ x: x!, y: y! }));
  const [shaft, head] = outline("arrow", points);
  assert.deepEqual(shaft, [points[0], points[2]]);
  assert.deepEqual(head![1], points[2]);
  assert(outline("oval", points)[0]!.every(({ x, y }) => x > -0.1 && x < 100.1 && y < 50.1));
  for (const count of [1, 2, 3]) {
    const line = outline("pen", points.slice(0, count))[0]!;
    assert.deepEqual([line[0], line.at(-1)], [points[0], points[count - 1]]);
  }
  assert.deepEqual(outline("pen", []), []);
});

test("the eraser only hits what is close", () => {
  const line = [{ x: 0, y: 0 }, { x: 100, y: 0 }];
  assert.ok(hits([line], { x: 50, y: 10 }));
  assert.ok(!hits([line], { x: 50, y: 20 }));
  assert.ok(!hits([line], { x: 120, y: 0 }));
  assert.ok(hits([[{ x: 5, y: 5 }]], { x: 5, y: 5 }));
  assert.ok(!hits([], { x: 0, y: 0 }));
});

test("long texts go on in the next line", () => {
  const measure = (text: string): number => text.length;
  assert.equal(fold("one two three", 7, measure), "one two\nthree");
  assert.equal(fold("abcdefgh ij", 3, measure), "abc\ndef\ngh\nij");
  assert.equal(fold("a\n\nb", 3, measure), "a\n\nb");
});

test("only much smaller windows make the desktop too large", () => {
  const desktop = { width: 1920, height: 1000 };
  assert(isTooLarge(desktop, { width: 1280, height: 1000 }));
  assert(!isTooLarge(desktop, { width: 1900, height: 960 }));
  assert(!isTooLarge(desktop, { width: 0, height: 0 }));
});

test("the settings say what lowers the quality", () => {
  const quality = {
    delay: 12.4,
    framesPerSecond: 59.7,
    dropped: 0.001,
    kilobitsPerSecond: 12_345,
    limit: "nothing",
    isOnGpu: true,
    processor: 0.254,
    graphics: -1,
  } as const;
  assert.deepEqual(describe(quality, false, true), [
    "Full quality",
    "12 ms",
    "60 per second",
    "1%",
    "12.3 Mbit/s",
    "GPU",
    "CPU 25%",
  ]);
  const state = (limit: "nothing" | "connection" | "person", isLess: boolean, isFull: boolean) =>
    describe({ ...quality, limit }, isLess, isFull)[0];
  assert.equal(state("nothing", false, false), "Reduced color");
  assert.equal(state("nothing", true, false), "Using less data");
  assert.equal(state("connection", true, false), "Your connection is lowering the quality");
  assert.equal(state("person", true, false), "Your speed limit is lowering the quality");
});

test("messages of one person are together for a while", () => {
  const said = (person: number, time: number) => ({
    number: 1n,
    person: BigInt(person),
    name: "Zoë",
    text: "Hello",
    time,
    isYou: false,
    replyTo: 0n,
    hasChanged: false,
    isGone: false,
    reactions: [],
    image: new Uint8Array(),
    hasImage: false,
  });
  assert.equal(begins(undefined, said(1, 0)), true);
  assert.equal(begins(said(1, 0), said(1, 10)), false);
  assert.equal(begins(said(1, 0), said(2, 10)), true);
  assert.equal(begins(said(1, 0), said(1, 1000)), true);
  assert.equal(whoWrites(["Zoë", "Bo"]), "Zoë and Bo are writing");
});

test("messages can have a little Markdown and nothing else", () => {
  const show = (text: string) =>
    parse(text, ["Zoë", "Zoë Müller"]).map((block) =>
      block.kind === "pre"
        ? `pre[${block.text}]`
        : `${block.kind}[${("items" in block ? block.items : [block.pieces])
            .map((pieces) => pieces.map((p) => (p.kind === "text" ? p.text : `<${p.kind}:${p.text}>`)).join(""))
            .join("|")}]`,
    );
  assert.deepEqual(show("**a** *b* _c_ ~~d~~ `*e*`"), [
    "p[<strong:a> <em:b> <em:c> <s:d> <code:*e*>]",
  ]);
  assert.deepEqual(show("2 * 3 * 4 some_long_name <b>x</b>"), ["p[2 * 3 * 4 some_long_name <b>x</b>]"]);
  assert.deepEqual(show("See https://a.example/x_y_z. javascript:alert(1)"), [
    "p[See <link:https://a.example/x_y_z>. javascript:alert(1)]",
  ]);
  assert.deepEqual(show("one\n- a\n- **b**\n1. c\n> d\n> e\n```\n- f\n```\ng"), [
    "p[one]",
    "ul[a|<strong:b>]",
    "ol[c]",
    "blockquote[d\ne]",
    "pre[- f]",
    "p[g]",
  ]);
  assert.deepEqual(show("@Zoë Müller, @Zoë and me@Zoë @Zoës"), [
    "p[<mention:@Zoë Müller>, <mention:@Zoë> and me@Zoë @Zoës]",
  ]);
  assert.deepEqual(show("a\nb\n\n\nc"), ["p[a\nb]", "p[c]"]);
  assert.deepEqual(show("```\nno end"), ["pre[no end]"]);
  assert.equal(plain("**a**\n- b\n- c"), "a b, c");
  assert.equal(started("Hello @Zo"), "Zo");
  assert.equal(started("mail@example"), undefined);
});

test("files use the connection without making others wait", () => {
  const pace = new Pace();
  const PART = 32 << 10;
  // 100 Mbit/s and 40 ms there and back: 500 kB fill that.
  const [each, delay] = [PART / 12_500, 40];
  const arriving: { all: number; at: number }[] = [];
  let [now, free, sent, worst, most] = [0, 0, 0, 0, 0];
  for (let step = 0; step < 3000; step++) {
    while (pace.hasRoom) {
      pace.sent(PART, now);
      sent += PART;
      free = Math.max(free, now) + each;
      arriving.push({ all: sent, at: free + delay });
      if (step > 1000) {
        worst = Math.max(worst, free - now);
        most = Math.max(most, arriving.length * PART);
      }
    }
    const { all, at } = arriving.shift()!;
    now = Math.max(now, at);
    pace.arrived(all, now);
  }
  assert.ok(most > 400_000, String(most));
  assert.ok(worst < 60, String(worst));
});

test("folders are easy to find, and the way back is too", () => {
  const entry = (name: string, isFolder = false, changed = 0) => ({ name, isFolder, size: 1, changed });
  const all = [entry("b10"), entry(".bashrc"), entry("b9", false, 5), entry("z", true)];
  assert.deepEqual(sorted(all, "name").map(({ name }) => name), ["z", "b9", "b10"]);
  assert.deepEqual(sorted(all, "changed").map(({ name }) => name), ["z", "b9", "b10"]);
  assert.deepEqual(steps("/home/ann/work", "/home/ann"), [
    { name: "Home", path: "/home/ann" },
    { name: "work", path: "/home/ann/work" },
  ]);
  assert.deepEqual(steps("/home/anna", "/home/ann").map(({ path }) => path), ["/", "/home", "/home/anna"]);
  assert.deepEqual(steps("/", undefined), [{ name: "Computer", path: "/" }]);
  assert.equal(size(1_234_567), new Intl.NumberFormat(undefined, { style: "unit", unit: "megabyte", maximumFractionDigits: 1 }).format(1.2));
});

test("sound waits as long as it must, and keeps its pitch", () => {
  const playing = new Playing();
  const tone = (at: number) => Math.sin((at * 2 * Math.PI * 440) / RATE);
  /** Its clock is a little faster than the other one, which nobody may notice. */
  const heard: number[] = [];
  let sent = 0;
  const left = new Float32Array(128);
  const right = new Float32Array(128);
  for (let played = 0; played < 60 * RATE; played += 128) {
    for (; sent * FRAME < played * 1.0005; sent++) {
      const packet = new Float32Array(2 * FRAME);
      for (let i = 0; i < FRAME; i++) {
        packet[2 * i] = tone(sent * FRAME + i);
        packet[2 * i + 1] = -packet[2 * i]!;
      }
      playing.put(sent, packet);
    }
    playing.take(left, right);
    assert.ok(left.every((sample, i) => sample + right[i]! === 0));
    heard.push(...left);
  }
  const first = heard.findIndex((sample) => sample !== 0);
  assert.ok(first < 5 * FRAME);
  // A jump would be far larger than what a tone changes from one sample to the next.
  const most = 1.01 * tone(1);
  for (let i = first + 1; i < heard.length; i++) {
    assert.ok(Math.abs(heard[i]! - heard[i - 1]!) <= most, `at ${i}`);
  }
});

test("a slow connection gets less of the camera", () => {
  const rate = new Rate(0);
  rate.follow(2, 20_000);
  assert.equal(rate.share, 1, "it is the best already");
  rate.follow(ON_THE_WAY, 22_000);
  assert.equal(rate.share, 0.6);
  rate.follow(ON_THE_WAY, 22_500);
  assert.equal(rate.share, 0.6, "too soon");
  rate.follow(0, 33_000);
  assert.ok(rate.share > 0.8);
  for (let now = 40_000; now < 80_000; now += 2000) {
    rate.follow(ON_THE_WAY, now);
  }
  assert.equal(rate.bits(1000), 220);
});

const PEN = { pointerId: 1, buttons: 0, pressure: 0, tiltX: 0, tiltY: 0, twist: 0 };

test("a finger keeps its number until it is up", () => {
  const fingers = new Fingers();
  const place = { x: 1, y: 2 };
  const number = (pointerId: number, starts: boolean): number | undefined =>
    fingers.get({ ...PEN, pointerId }, place, starts)?.number;
  assert.deepEqual([number(70, true), number(90, true), number(70, false)], [0, 1, 0]);
  fingers.forget({ ...PEN, pointerId: 70 });
  assert.deepEqual([number(70, false), number(50, true), number(90, false)], [undefined, 0, 1]);
});

test("a pen has two ends and two buttons", () => {
  const about = (buttons: number): unknown[] => {
    const { near, down, eraser, buttons: pressed } = stylus({ ...PEN, buttons }, { x: 0, y: 0 });
    return [near, down, eraser, pressed];
  };
  assert.deepEqual(about(0), [true, false, false, 0]);
  assert.deepEqual(about(1 | 2), [true, true, false, 1]);
  assert.deepEqual(about(32 | 4), [true, true, true, 2]);
});

test("a gamepad's state has a bit for each button", () => {
  const buttons = Array.from({ length: 17 }, (_, at) => ({
    pressed: at === 0 || at === 16,
    value: at === 7 ? 0.5 : 0,
  }));
  const { buttons: pressed, axes, triggers } = read({ axes: [-1, 0.5, 1.2], buttons });
  assert.deepEqual([pressed, axes, triggers], [0x10001, [-32767, 16384, 32767, 0], [0, 128]]);
});

test("colors become Y, U and V again", () => {
  // White, black, and an orange that is 92, 99 and 205 by the standard.
  const [white, black, red] = [[255, 255, 255, 255], [0, 0, 0, 255], [27, 54, 227, 255]];
  const rows = [[white, white, red], [white, white, red], [black, black, red]];
  const pixels = new Uint8Array(rows.flatMap((row) => [...row.flat(), 0, 0, 0, 0]));
  const data = new Uint8Array(9 + 8);
  const layout = planes(pixels, { offset: 0, stride: 16 }, 2, 3, 3, data);
  assert.deepEqual(layout.map(({ offset, stride }) => [offset, stride]), [[0, 3], [9, 2], [13, 2]]);
  assert.deepEqual([...data.subarray(0, 9)], [235, 235, 92, 235, 235, 92, 16, 16, 92]);
  assert.deepEqual([...data.subarray(9)], [128, 99, 128, 99, 128, 205, 128, 205]);

  const all = new Uint8Array(27);
  planes(pixels, { offset: 0, stride: 16 }, 2, 3, 3, all, true);
  assert.deepEqual([...all.subarray(9, 18)], [128, 128, 99, 128, 128, 99, 128, 128, 99]);
  assert.deepEqual([...all.subarray(18)], [128, 128, 205, 128, 128, 205, 128, 128, 205]);
});
