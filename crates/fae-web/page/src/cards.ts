// Draws the cards of the clipboard history.

import { decode, type Face } from "./face.ts";
import type { Card } from "./clippings.ts";
import { build } from "./rich.ts";

const AGO = new Intl.RelativeTimeFormat("en", { numeric: "auto" });
const MINUTE = 60_000;
const DAY = 24 * 60 * MINUTE;

/** Such as "2 minutes ago", or "yesterday". */
export function ago(at: number, now = Date.now()): string {
  const minutes = Math.floor((now - at) / MINUTE);
  if (minutes < 1) {
    return "Just now";
  }
  if (minutes < 60) {
    return AGO.format(-minutes, "minute");
  }
  if (minutes < 24 * 60) {
    return AGO.format(-Math.floor(minutes / 60), "hour");
  }
  const days = Math.max(1, Math.round((new Date(now).setHours(0, 0, 0, 0) - new Date(at).setHours(0, 0, 0, 0)) / DAY));
  const [count, unit] =
    days < 7
      ? [days, "day" as const]
      : days < 31
        ? [Math.floor(days / 7), "week" as const]
        : days < 365
          ? [Math.floor(days / 30.5), "month" as const]
          : [Math.floor(days / 365), "year" as const];
  return AGO.format(-count, unit);
}

/** The words that someone searches for, in small letters. */
export function wordsOf(text: string): string[] {
  return text.toLowerCase().split(/\s+/).filter(Boolean);
}

export function matches({ face }: Card, words: string[]): boolean {
  const { text, link, source, picture } = face;
  const all = [text, link?.title, link?.host, source.app, source.desktop, picture ? "picture image" : ""];
  const whole = all.join("\n").toLowerCase();
  return words.every((word) => whole.includes(word));
}

/** What a screen reader says about it. */
export function about({ face, at }: Card): string {
  const { text, link, picture } = face;
  const what = link ? `Link, ${link.title}, ${link.host}` : picture && text === "" ? "Picture" : text.slice(0, 200);
  return `${what}. ${whereFrom(face)}, ${face.source.app ? `${face.source.app}, ` : ""}${ago(at)}`;
}

function whereFrom({ source }: Face): string {
  return source.desktop || "Your computer";
}

const pictures = new WeakMap<Face, string>();

function addressOf(face: Face): string {
  let address = pictures.get(face);
  if (!address && face.picture) {
    address = URL.createObjectURL(new Blob([decode(face.picture.jpeg)], { type: "image/jpeg" }));
    pictures.set(face, address);
    // Otherwise the browser would keep it after the card is gone.
    forgotten.register(face, address);
  }
  return address!;
}

const forgotten = new FinalizationRegistry<string>((address) => URL.revokeObjectURL(address));

/** More than fits on a card. */
const SHOWN = 900;

function content(face: Face, words: string[]): HTMLElement {
  const box = document.createElement("div");
  const { text, link, picture, rich, source } = face;
  if (picture && text === "") {
    box.className = "picture";
    const image = new Image();
    image.alt = "";
    image.src = addressOf(face);
    // A picture of a line of text would look strange if it filled the card.
    image.classList.toggle("small", picture.width < 200 && picture.height < 160);
    box.append(image);
    return box;
  }
  if (link) {
    box.className = "link";
    const [title, host] = [document.createElement("b"), document.createElement("span")];
    title.textContent = link.title;
    host.textContent = link.host;
    box.append(title, host);
  } else {
    // Someone who searches wants to see what was found.
    const first = Math.min(...words.map((word) => text.toLowerCase().indexOf(word)).filter((at) => at >= 0));
    const isFar = Number.isFinite(first) && first > 160;
    const from = isFar ? Math.max(0, text.lastIndexOf("\n", first), text.lastIndexOf(" ", first - 40)) : 0;
    const shown = (isFar ? "…" : "") + text.slice(from, from + SHOWN).trimStart();
    if (source.isTerminal) {
      box.className = "terminal";
      box.append(pre(shown, true));
    } else if (rich && !isFar) {
      box.classList.toggle("code", rich.isCode);
      box.append(...build(rich.blocks));
    } else if (rich?.isCode) {
      box.className = "code";
      box.append(pre(shown, false));
    } else {
      box.className = "plain";
      box.append(shown);
    }
  }
  mark(box, words);
  return box;
}

/** Commands look the same in every shell: a name, and then what it gets. */
function pre(text: string, isColored: boolean): HTMLElement {
  const box = document.createElement("pre");
  if (!isColored) {
    box.textContent = text;
    return box;
  }
  let at = 0;
  for (const found of text.matchAll(/^[ \t]*([^\s=]+)|(?<=\s)(-+[a-z][\w-]*)|(?<![\w.-])-?\d+(?:\.\d+)?(?![\w.])/gim)) {
    const [all, first, option] = found;
    const colored = first ?? all;
    const start = found.index + all.length - colored.length;
    // An option has no color, but stays in one line.
    const name = document.createElement(first ? "em" : option ? "span" : "var");
    name.textContent = colored;
    box.append(text.slice(at, start), name);
    at = start + colored.length;
  }
  box.append(text.slice(at));
  return box;
}

function mark(box: HTMLElement, words: string[]): void {
  if (words.length === 0) {
    return;
  }
  const quoted = words.map((word) => word.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  const pattern = new RegExp(quoted.join("|"), "gi");
  const walker = document.createTreeWalker(box, NodeFilter.SHOW_TEXT);
  const texts: Text[] = [];
  while (walker.nextNode()) {
    texts.push(walker.currentNode as Text);
  }
  for (const text of texts) {
    let at = 0;
    const parts: (string | HTMLElement)[] = [];
    for (const found of text.data.matchAll(pattern)) {
      const marked = document.createElement("mark");
      marked.textContent = found[0];
      parts.push(text.data.slice(at, found.index), marked);
      at = found.index + found[0].length;
    }
    if (parts.length > 0) {
      text.replaceWith(...parts, text.data.slice(at));
    }
  }
}

/** `icon` is the address of the app's icon. */
export function draw(card: Card, words: string[], icon: Promise<string | undefined> | undefined): HTMLElement {
  const element = document.createElement("article");
  element.id = `card-${card.id}`;
  element.role = "option";
  element.ariaLabel = about(card);
  const footer = document.createElement("footer");
  const [name, time] = [document.createElement("b"), document.createElement("time")];
  name.textContent = whereFrom(card.face);
  time.textContent = ago(card.at);
  const { color } = card.face.source;
  if (/^#[0-9a-f]{6}$/.test(color)) {
    footer.style.setProperty("--band", color);
  }
  footer.append(name, time);
  void icon?.then(
    (address) => {
      if (address) {
        const image = new Image();
        image.alt = "";
        image.src = address;
        footer.append(image);
      }
    },
    () => {},
  );
  const more = document.createElement("button");
  more.type = "button";
  more.className = "more";
  more.tabIndex = -1;
  more.ariaLabel = "More";
  more.title = "More";
  more.innerHTML = '<svg viewBox="0 0 20 20" aria-hidden="true"><path d="M5 10h.01M10 10h.01M15 10h.01"/></svg>';
  element.append(content(card.face, words), footer, more);
  return element;
}
