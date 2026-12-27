// What a card shows. It is small, so that the page can have all of them at once, and search them.
// `face.rs` makes the same.

import * as rich from "./rich.ts";

export type Kind = "text" | "richText" | "image";

/** Something that was copied, in one of its forms. Images are PNG. */
export type Thing = { kind: Kind; data: Uint8Array<ArrayBuffer> };

/** Where something was copied. */
export type Source = {
  /** The desktop's name. Empty for the person's own computer. */
  desktop: string;
  /** Empty if nobody knows it. */
  app: string;
  /** One that fits its icon, such as `#1a66c2`. */
  color: string;
  isTerminal: boolean;
};

export type Face = {
  text: string;
  /** Only if it has more to show than the text. */
  rich: rich.Rich | null;
  link: { title: string; host: string } | null;
  /** In Base64, and how large the whole picture is. */
  picture: { jpeg: string; width: number; height: number } | null;
  /** The body has these, one after the other. */
  parts: [Kind, number][];
  source: Source;
  /** The ids of those that it is in. */
  groups: string[];
  isEdited: boolean;
};

/** The same limits as in `face.rs`. */
const TEXT = 20_000;
const RICH = 2000;
const LONGEST_LINK = 2000;
const PICTURE = { width: 552, height: 432 };

export const TYPES: Record<Kind, string> = {
  text: "text/plain",
  richText: "text/html",
  image: "image/png",
};

export const KINDS = Object.keys(TYPES) as Kind[];

export function readText(data: Uint8Array): string {
  return new TextDecoder().decode(data);
}

export async function faceOf(things: Thing[], source: Source): Promise<Face> {
  const find = (kind: Kind): Uint8Array<ArrayBuffer> | undefined =>
    things.find((thing) => thing.kind === kind)?.data;
  const html = find("richText");
  const formatted = html ? rich.read(readText(html), RICH) : undefined;
  const plain = find("text");
  const text = plain ? readText(plain) : formatted ? rich.textOf(formatted.blocks) : "";
  const image = find("image");
  return {
    link: linkOf(text.trim(), formatted) ?? null,
    text: [...text.slice(0, 2 * TEXT)].slice(0, TEXT).join(""),
    rich: formatted && (!rich.isPlain(formatted) || formatted.isCode) ? formatted : null,
    picture: (image && (await pictureOf(image))) ?? null,
    parts: things.map(({ kind, data }) => [kind, data.length]),
    source,
    groups: [],
    isEdited: false,
  };
}

/** All of it in one piece, as `parts` describes it. */
export function bodyOf(things: Thing[]): Uint8Array<ArrayBuffer> {
  const body = new Uint8Array(things.reduce((sum, { data }) => sum + data.length, 0));
  let at = 0;
  for (const { data } of things) {
    body.set(data, at);
    at += data.length;
  }
  return body;
}

/** The other way around. */
export function thingsOf(body: Uint8Array<ArrayBuffer>, parts: Face["parts"]): Thing[] {
  let at = 0;
  const things = parts.map(([kind, size]) => ({ kind, data: body.subarray(at, (at += size)) }));
  if (at !== body.length) {
    throw new Error("This card is damaged");
  }
  return things;
}

function linkOf(text: string, formatted: rich.Rich | undefined): Face["link"] | undefined {
  const [, rest] = /^https?:\/\/(\S+)$/.exec(text) ?? [];
  if (!rest || text.length > LONGEST_LINK) {
    return undefined;
  }
  const [address = ""] = rest.split(/[/?#]/, 1);
  // Without a name and a password, which can be there.
  const host = address.split("@").at(-1)!.replace(/^www\./, "");
  if (host === "") {
    return undefined;
  }
  // Some apps bring the title along.
  const named = formatted ? rich.textOf(formatted.blocks).trim() : "";
  const path = rest.slice(address.length).split(/[?#]/, 1)[0]!;
  const last = readable(path.replace(/\/+$/, "").split("/").at(-1)!);
  const title = named !== "" && named !== text ? named : last || host;
  return { title: [...title].slice(0, 200).join(""), host };
}

/** The last part of an address, as its author could have written it. */
function readable(part: string): string {
  let text = part;
  try {
    text = decodeURIComponent(part);
  } catch {
    // It stays as it is.
  }
  text = text.replace(/[_+-]/g, " ").replace(/\.html$/, "").trim();
  // Many have only a number there.
  return /\p{L}/u.test(text) ? text.charAt(0).toUpperCase() + text.slice(1) : "";
}

async function pictureOf(png: Uint8Array<ArrayBuffer>): Promise<Face["picture"] | undefined> {
  const image = await createImageBitmap(new Blob([png], { type: TYPES.image })).catch(() => undefined);
  if (!image) {
    return undefined;
  }
  const { width, height } = image;
  const scale = Math.min(1, Math.max(PICTURE.width / width, PICTURE.height / height));
  // Very long ones only show their beginning.
  const cut = {
    width: Math.min(width, Math.ceil((PICTURE.width * 4) / scale)),
    height: Math.min(height, Math.ceil((PICTURE.height * 4) / scale)),
  };
  const canvas = new OffscreenCanvas(Math.ceil(cut.width * scale), Math.ceil(cut.height * scale));
  const context = canvas.getContext("2d")!;
  // What isn't there is white, like paper.
  context.fillStyle = "#fff";
  context.fillRect(0, 0, canvas.width, canvas.height);
  context.imageSmoothingQuality = "high";
  context.drawImage(image, 0, 0, cut.width, cut.height, 0, 0, canvas.width, canvas.height);
  image.close();
  const jpeg = await canvas.convertToBlob({ type: "image/jpeg", quality: 0.82 });
  return { jpeg: encode(new Uint8Array(await jpeg.arrayBuffer())), width, height };
}

export function encode(data: Uint8Array): string {
  let text = "";
  for (let at = 0; at < data.length; at += 0x8000) {
    text += String.fromCharCode(...data.subarray(at, at + 0x8000));
  }
  return btoa(text);
}

export function decode(text: string): Uint8Array<ArrayBuffer> {
  return Uint8Array.from(atob(text), (letter) => letter.charCodeAt(0));
}
