// What the people in a desktop write to each other. The apps there never see it.

import type { Answer, Input, Said } from "./between.ts";
import { Composer } from "./composer.ts";
import { parse, plain, render } from "./markdown.ts";

/** Messages of one person that come this soon after each other are together, in seconds. */
const TOGETHER = 5 * 60;

/** What people can react with. */
const REACTIONS = [..."👍👎👏🙏🎉😂😮😢👀✅❌❓💡🔥🚀💯"];

const ICONS = {
  react: "M10 17.5a7.5 7.5 0 110-15 7.5 7.5 0 010 15zM7 12c.7 1 1.8 1.5 3 1.5s2.3-.5 3-1.5M7.5 8v.1M12.5 8v.1",
  reply: "M8 5L3.5 9.5 8 14M4 9.5h7.5a5 5 0 015 5V16",
  edit: "M3.5 16.5l.9-3.600L13.6 3.700a1.6 1.6 0 012.3 0l.4.4a1.6 1.6 0 010 2.3l-9.2 9.2z",
  delete: "M4 6h12M8 6V4h4v2M5.5 6l.7 10.5h7.600L14.5 6",
};

/** Whether it needs a name and a time above it. */
export function begins(before: Said | undefined, said: Said): boolean {
  return before?.person !== said.person || said.time - before.time > TOGETHER;
}

/** Whether there is something to read. An agent's message comes before it has an answer. */
export function isReady({ isGone, answer }: Said): boolean {
  const isAsking = answer?.permission !== undefined && answer.mayDecide;
  return !isGone && (answer?.state !== "working" || isAsking);
}

/** In one line. */
export function brief({ text, answer }: Said): string {
  return answer?.permission ? `Allow this? ${answer.permission.title}` : plain(text) || "Image";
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

/** Who is writing, for a person to read. */
export function whoWrites(names: string[]): string {
  if (names.length > 2) {
    return "Several people are writing";
  }
  return names.length === 0 ? "" : `${names.join(" and ")} ${names.length > 1 ? "are" : "is"} writing`;
}

type Shown = { said: Said; row: HTMLElement; image?: string };

/** What the chat has to know about the people. */
export type Around = {
  face: (person: bigint, name: string, isAgent: boolean) => HTMLElement;
  /** Of the others, to mention them. */
  names: () => string[];
  /** This person's own name. */
  you: () => string | undefined;
  /** Whether this person owns the desktop. */
  isOwner: () => boolean;
};

export class Chat {
  #log: HTMLOListElement;
  #typing: HTMLElement;
  #preview: HTMLElement;
  #picker: HTMLElement;
  #composer: Composer;
  /** In the order of their numbers. */
  #all: Shown[] = [];
  #around: Around;
  #tell: (input: Input) => void;
  #isOpen = false;
  isAllowed = false;
  unread = 0;

  constructor(
    find: <Kind extends HTMLElement>(what: string) => Kind,
    around: Around,
    tell: (input: Input) => void,
    say: (problem: string) => void,
    onClose: () => void,
  ) {
    const panel = find("#chat");
    this.#log = find("#chat ol");
    this.#typing = find("#typing");
    this.#preview = find("#said");
    this.#picker = find("#reactions");
    this.#around = around;
    this.#tell = tell;
    this.#composer = new Composer(find("#chat footer"), tell);
    this.#composer.names = around.names;
    this.#composer.onProblem = say;
    this.#composer.last = () => this.#all.findLast(({ said }) => said.isYou)?.said;
    find("#chat .close").addEventListener("click", onClose);
    panel.addEventListener("dragover", (event) => event.preventDefault());
    panel.addEventListener("drop", (event) => {
      event.preventDefault();
      this.#composer.drop(event);
    });
    // Without a mouse, the arrow keys go through the messages, and Tab to what they offer.
    this.#log.addEventListener("keydown", (event) => {
      const row = (event.target as HTMLElement).closest("ol > li");
      const next = { ArrowUp: row?.previousElementSibling, ArrowDown: row?.nextElementSibling }[event.key];
      if (next instanceof HTMLElement) {
        event.preventDefault();
        next.focus();
      }
    });
  }

  /** Returns whether someone else has written something that this person hasn't seen. */
  add(more: Said[]): boolean {
    const isAtEnd = this.#isAtEnd;
    let news: Said | undefined;
    for (const said of more) {
      const old = this.#all.find((one) => one.said.number === said.number)?.said;
      const isNews = isReady(said) && !(old && isReady(old));
      this.#put(said);
      if (isNews && !said.isYou && !this.#isOpen) {
        this.unread += 1;
        news = said;
      }
    }
    // Someone who reads further up stays there.
    if (isAtEnd || (more.length === 1 && more[0]!.number === this.#all.at(-1)?.said.number && more[0]!.isYou)) {
      this.#goToEnd();
    }
    if (!news) {
      return false;
    }
    this.preview(this.#face(news), news.name, brief(news));
    return true;
  }

  /** Says for a moment what someone has done. */
  preview(face: HTMLElement, name: string, what: string): void {
    const text = document.createElement("p");
    const who = document.createElement("strong");
    who.textContent = name;
    text.append(who, " ", what);
    this.#preview.replaceChildren(face, text);
  }

  #face({ person, name, answer }: Said): HTMLElement {
    return this.#around.face(person, name, answer !== undefined);
  }

  showTyping(names: string[]): void {
    this.#typing.textContent = whoWrites(names);
  }

  /** Call this while the panel shows. */
  open(): void {
    if (this.#isOpen) {
      return;
    }
    this.#isOpen = true;
    this.unread = 0;
    this.#goToEnd();
    this.#composer.focus();
  }

  close(): void {
    this.#isOpen = false;
  }

  /** For another desktop. */
  clear(): void {
    this.#all.forEach(({ image }) => image && URL.revokeObjectURL(image));
    this.#all = [];
    this.#log.replaceChildren();
    this.#composer.clear();
    this.showTyping([]);
    this.unread = 0;
    this.isAllowed = false;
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

  /** Adds, changes or removes one. */
  #put(said: Said): void {
    const at = this.#all.findIndex((one) => one.said.number === said.number);
    const old = this.#all[at];
    if (said.isGone) {
      if (old) {
        this.#all.splice(at, 1);
        old.row.remove();
        if (old.image) {
          URL.revokeObjectURL(old.image);
        }
        // The next one may need a name now.
        this.#draw(at);
      }
      return;
    }
    const image =
      said.image.length > 0
        ? URL.createObjectURL(new Blob([said.image as BlobPart]))
        : old?.image;
    const shown: Shown = { said, row: document.createElement("li"), ...(image ? { image } : {}) };
    shown.row.tabIndex = -1;
    if (old) {
      if (image !== old.image && old.image) {
        URL.revokeObjectURL(old.image);
      }
      shown.row = old.row;
      this.#all[at] = shown;
      this.#draw(at);
      return;
    }
    const next = this.#all.findIndex((one) => one.said.number > said.number);
    const place = next < 0 ? this.#all.length : next;
    this.#log.insertBefore(shown.row, this.#all[place]?.row ?? null);
    this.#all.splice(place, 0, shown);
    this.#draw(place);
    // Tab only stops at the last one.
    this.#all.at(-2)?.row.setAttribute("tabindex", "-1");
    this.#all.at(-1)!.row.tabIndex = 0;
  }

  #draw(at: number): void {
    const shown = this.#all[at];
    if (!shown) {
      return;
    }
    const { said, row, image } = shown;
    const names = this.#around.names();
    const you = this.#around.you();
    const isForYou = parse(said.text, you ? [you] : []).some((block) => {
      const pieces = block.kind === "pre" ? [] : "items" in block ? block.items.flat() : block.pieces;
      return pieces.some(({ kind }) => kind === "mention");
    });
    // A screen reader waits until it is all there.
    row.ariaBusy = String(!isReady(said));
    row.className = said.isYou ? "mine" : isForYou ? "for-you" : "";
    const parts: HTMLElement[] = [];
    if (begins(this.#all[at - 1]?.said, said)) {
      const head = document.createElement("header");
      const name = document.createElement("strong");
      name.textContent = said.isYou ? "You" : said.name;
      const time = document.createElement("time");
      time.textContent = when(said.time);
      head.append(name, time);
      parts.push(...(said.isYou ? [] : [this.#face(said)]), head);
    }
    const bubble = document.createElement("div");
    if (said.replyTo > 0n) {
      bubble.append(this.#quote(said.replyTo));
    }
    if (image) {
      const link = document.createElement("a");
      link.href = image;
      link.target = "_blank";
      const picture = document.createElement("img");
      picture.src = image;
      picture.alt = `Image from ${said.name}`;
      // Its height isn't known before.
      const isAtEnd = this.#isAtEnd;
      picture.onload = () => isAtEnd && this.#goToEnd();
      link.append(picture);
      bubble.append(link);
    } else if (said.hasImage) {
      const gone = document.createElement("p");
      gone.textContent = "This image is no longer available";
      bubble.append(gone);
    }
    bubble.append(...render(said.text, you ? [...names, you] : names));
    if (said.answer) {
      bubble.append(...this.#answer(said, said.answer));
    }
    if (said.hasChanged) {
      const changed = document.createElement("small");
      changed.textContent = "edited";
      bubble.append(changed);
    }
    parts.push(bubble);
    if (said.reactions.length > 0) {
      const all = document.createElement("menu");
      for (const { emoji, names, isYours } of said.reactions) {
        const one = document.createElement("button");
        one.type = "button";
        one.textContent = `${emoji} ${names.length}`;
        one.title = names.join(", ");
        one.ariaLabel = `${emoji} ${names.join(", ")}`;
        one.ariaPressed = String(isYours);
        one.onclick = () => this.#react(said, emoji, !isYours);
        all.append(one);
      }
      parts.push(all);
    }
    parts.push(this.#actions(said, row));
    // What someone has opened, or is about to press, stays.
    const isOpen = row.querySelector("details")?.open;
    const focused = row.contains(document.activeElement) ? document.activeElement : undefined;
    const label = focused?.ariaLabel || focused?.textContent;
    row.replaceChildren(...parts);
    if (isOpen) {
      row.querySelector("details")!.open = true;
    }
    if (focused && focused !== row) {
      const buttons = [...row.querySelectorAll("button")];
      const again = buttons.find((one) => (one.ariaLabel || one.textContent) === label);
      (again ?? row).focus();
    }
  }

  /** What an agent has done, is doing and wants to do. */
  #answer(said: Said, { state, steps, permission, mayDecide }: Answer): HTMLElement[] {
    const isWorking = state === "working";
    const parts: HTMLElement[] = [];
    if (steps.length > 0) {
      const all = document.createElement("details");
      const summary = document.createElement("summary");
      summary.textContent = isWorking
        ? steps.at(-1)!.title
        : steps.length === 1
          ? "1 step"
          : `${steps.length} steps`;
      const list = document.createElement("ul");
      for (const { title, state } of steps) {
        const step = document.createElement("li");
        step.className = state;
        step.textContent = state === "failed" ? `${title} (failed)` : title;
        list.append(step);
      }
      all.append(summary, list);
      parts.push(all);
    }
    const buttons = document.createElement("menu");
    if (permission) {
      const card = document.createElement("div");
      card.className = "wish";
      const question = document.createElement("p");
      question.textContent = `${said.name} asks for permission`;
      const what = document.createElement("p");
      what.append(document.createElement("strong"));
      what.firstElementChild!.textContent = permission.title;
      card.append(question, what);
      if (permission.detail !== "" && permission.detail !== permission.title) {
        const detail = document.createElement("pre");
        detail.textContent = permission.detail;
        card.append(detail);
      }
      if (!mayDecide) {
        const note = document.createElement("small");
        note.textContent = "Whoever asked, or the owner, decides";
        card.append(note);
      }
      parts.push(card);
      for (const { id, name, isYes } of mayDecide ? permission.choices : []) {
        const choice = document.createElement("button");
        choice.type = "button";
        choice.textContent = name;
        choice.className = isYes ? "main" : "";
        choice.onclick = () => this.#tell({ does: "decide", message: said.number, choice: id });
        buttons.append(choice);
      }
    } else if (isWorking) {
      const work = document.createElement("p");
      work.className = "works";
      work.ariaLabel = `${said.name} is working`;
      work.append(...[1, 2, 3].map(() => document.createElement("span")));
      parts.push(work);
    }
    if (isWorking && mayDecide && !permission) {
      const stop = document.createElement("button");
      stop.type = "button";
      stop.textContent = "Stop";
      stop.onclick = () => this.#tell({ does: "stop answer", message: said.number });
      buttons.append(stop);
    }
    if (buttons.childElementCount > 0) {
      parts.push(buttons);
    }
    if (state === "stopped") {
      const note = document.createElement("small");
      note.textContent = "Stopped";
      parts.push(note);
    }
    return parts;
  }

  #quote(number: bigint): HTMLElement {
    const quoted = this.#all.find(({ said }) => said.number === number);
    const quote = document.createElement("button");
    quote.type = "button";
    quote.className = "quote";
    if (!quoted) {
      quote.disabled = true;
      quote.textContent = "This message is gone";
      return quote;
    }
    const name = document.createElement("strong");
    name.textContent = quoted.said.isYou ? "You" : quoted.said.name;
    quote.append(name, brief(quoted.said));
    quote.onclick = () => {
      quoted.row.scrollIntoView({ block: "center" });
      quoted.row.focus();
    };
    return quote;
  }

  #actions(said: Said, row: HTMLElement): HTMLElement {
    const actions = document.createElement("nav");
    actions.ariaLabel = "Message actions";
    const add = (name: keyof typeof ICONS, label: string, done: (button: HTMLElement) => void): void => {
      const button = document.createElement("button");
      button.type = "button";
      button.title = button.ariaLabel = label;
      const icon = document.createElementNS("http://www.w3.org/2000/svg", "svg");
      icon.setAttribute("viewBox", "0 0 20 20");
      icon.ariaHidden = "true";
      const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
      path.setAttribute("d", ICONS[name]);
      icon.append(path);
      button.append(icon);
      button.onclick = () => done(button);
      actions.append(button);
    };
    add("react", "React", (button) => this.#pick(said, row, button));
    add("reply", "Reply", () => this.#composer.reply(said));
    if (said.isYou) {
      add("edit", "Edit", () => this.#composer.change(said));
    }
    if (said.isYou || this.#around.isOwner()) {
      add("delete", "Delete", () => this.#tell({ does: "unsay", message: said.number }));
    }
    return actions;
  }

  /** Shows the reactions to choose from below a message. */
  #pick(said: Said, row: HTMLElement, from: HTMLElement): void {
    this.#picker.replaceChildren(
      ...REACTIONS.map((emoji) => {
        const one = document.createElement("button");
        one.type = "button";
        one.textContent = emoji;
        one.onclick = () => {
          this.#picker.hidePopover();
          this.#react(said, emoji, true);
          row.focus();
        };
        return one;
      }),
    );
    this.#picker.showPopover();
    const { left, width, bottom } = from.getBoundingClientRect();
    const middle = left + width / 2 - this.#picker.offsetWidth / 2;
    const inside = Math.min(Math.max(8, middle), innerWidth - this.#picker.offsetWidth - 8);
    this.#picker.style.left = `${inside}px`;
    this.#picker.style.top = `${Math.min(bottom + 6, innerHeight - this.#picker.offsetHeight - 8)}px`;
    this.#picker.querySelector("button")!.focus();
  }

  #react({ number }: Said, emoji: string, isOn: boolean): void {
    this.#tell({ does: "react", message: number, emoji, isOn });
  }
}
