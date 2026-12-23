// What the people in a desktop write to each other. The apps there never see it.

import type { Input, Rules, Said } from "./between.ts";

/** Messages of one person that come this soon after each other are together, in seconds. */
const TOGETHER = 5 * 60;

/** Leaves out those that are there already, which come again after the connection was lost. */
export function unknown(known: Said[], more: Said[]): Said[] {
  const last = known.at(-1)?.number ?? 0n;
  return more.filter(({ number }) => number > last);
}

/** Whether it needs a name and a time above it. */
export function begins(before: Said | undefined, said: Said): boolean {
  return before?.person !== said.person || said.time - before.time > TOGETHER;
}

/** Only the time if it was today. */
export function when(time: number, now = new Date()): string {
  const date = new Date(time * 1000);
  const isToday = date.toDateString() === now.toDateString();
  return date.toLocaleString(undefined, {
    timeStyle: "short",
    ...(isToday ? {} : { dateStyle: "medium" }),
  });
}

export class Chat {
  #panel: HTMLElement;
  #log: HTMLOListElement;
  #field: HTMLTextAreaElement;
  #earlier: HTMLInputElement;
  #preview: HTMLElement;
  #said: Said[] = [];
  #rules: Rules = { isAllowed: false, showsEarlier: false };
  #face: (person: bigint, name: string) => HTMLElement;
  #isOpen = false;
  unread = 0;

  constructor(
    find: <Kind extends HTMLElement>(what: string) => Kind,
    face: (person: bigint, name: string) => HTMLElement,
    tell: (input: Input) => void,
    onClose: () => void,
  ) {
    this.#panel = find("#chat");
    this.#log = find("#chat ol");
    this.#field = find("#chat textarea");
    this.#earlier = find("#chat [name=earlier]");
    this.#preview = find("#said");
    this.#face = face;
    const send = (): void => {
      const text = this.#field.value.trim();
      if (text !== "") {
        tell({ does: "say", text });
      }
      this.#field.value = "";
      this.#field.focus();
    };
    this.#field.addEventListener("keydown", (event) => {
      if (event.key === "Enter" && !event.shiftKey && !event.isComposing) {
        event.preventDefault();
        send();
      }
    });
    find("#chat .send").addEventListener("click", send);
    find("#chat .close").addEventListener("click", onClose);
    this.#earlier.addEventListener("change", () => {
      tell({ does: "show earlier", isOn: this.#earlier.checked });
    });
  }

  get isAllowed(): boolean {
    return this.#rules.isAllowed;
  }

  setRules(rules: Rules): void {
    this.#rules = rules;
    this.#earlier.checked = rules.showsEarlier;
  }

  /** Returns whether someone else has written something that this person hasn't seen. */
  add(more: Said[]): boolean {
    const isAtEnd = this.#isAtEnd;
    let news: Said | undefined;
    for (const said of unknown(this.#said, more)) {
      this.#log.append(this.#row(this.#said.at(-1), said));
      this.#said.push(said);
      if (!said.isYou && !this.#isOpen) {
        this.unread += 1;
        news = said;
      }
    }
    // Someone who reads further up stays there.
    if (isAtEnd || more.at(-1)?.isYou) {
      this.#goToEnd();
    }
    if (!news) {
      return false;
    }
    const text = document.createElement("p");
    const name = document.createElement("strong");
    name.textContent = news.name;
    text.append(name, " ", news.text);
    this.#preview.replaceChildren(this.#face(news.person, news.name), text);
    return true;
  }

  /** Call this while the panel shows. */
  open(isOwner: boolean): void {
    if (this.#isOpen) {
      return;
    }
    this.#isOpen = true;
    this.unread = 0;
    this.#panel.querySelector<HTMLElement>("#earlier")!.hidden = !isOwner;
    this.#goToEnd();
    this.#field.focus();
  }

  close(): void {
    this.#isOpen = false;
  }

  /** For another desktop. */
  clear(): void {
    this.#said = [];
    this.#log.replaceChildren();
    this.#field.value = "";
    this.unread = 0;
    this.#rules = { isAllowed: false, showsEarlier: false };
  }

  get #scrolls(): HTMLElement {
    return this.#log.parentElement!;
  }

  get #isAtEnd(): boolean {
    const { scrollHeight, scrollTop, clientHeight } = this.#scrolls;
    return scrollHeight - scrollTop - clientHeight < 8;
  }

  #goToEnd(): void {
    this.#scrolls.scrollTop = this.#scrolls.scrollHeight;
  }

  #row(before: Said | undefined, said: Said): HTMLElement {
    const row = document.createElement("li");
    row.className = said.isYou ? "mine" : "";
    if (begins(before, said)) {
      const head = document.createElement("header");
      const name = document.createElement("strong");
      name.textContent = said.isYou ? "You" : said.name;
      const time = document.createElement("time");
      time.textContent = when(said.time);
      head.append(name, time);
      row.append(...(said.isYou ? [] : [this.#face(said.person, said.name)]), head);
    }
    // Only ever text, whatever someone writes.
    const text = document.createElement("p");
    text.textContent = said.text;
    row.append(text);
    return row;
  }
}
