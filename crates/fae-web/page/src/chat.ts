// Where people in a desktop write to each other. The apps there never see it.

import type { Input, Said } from "./between.ts";
import { Composer } from "./composer.ts";
import { type Around, Written, brief } from "./written.ts";

/** Who is writing, for a person to read. */
export function whoWrites(names: string[]): string {
  if (names.length > 2) {
    return "Several people are writing";
  }
  return names.length === 0 ? "" : `${names.join(" and ")} ${names.length > 1 ? "are" : "is"} writing`;
}

export class Chat {
  #scrolls: HTMLElement;
  #typing: HTMLElement;
  #preview: HTMLElement;
  #composer: Composer;
  #around: Around;
  #written: Written;
  #isOpen = false;
  #isAtEnd = true;
  unread = 0;
  /** Whether this person may write here. */
  isAllowed = false;
  /** Whether there is someone to write to. */
  hasOthers = false;

  constructor(
    find: <Kind extends HTMLElement>(what: string) => Kind,
    around: Around,
    tell: (input: Input) => void,
    say: (problem: string) => void,
    onClose: () => void,
  ) {
    const panel = find("#chat");
    this.#scrolls = find("#messages");
    this.#typing = find("#typing");
    this.#preview = find("#said");
    this.#around = around;
    this.#composer = new Composer(find("#chat footer"), tell);
    this.#composer.names = around.names;
    this.#composer.onProblem = say;
    this.#composer.last = () => this.#written.lastOfYours;
    this.#written = new Written(around, find("#reactions"), tell);
    this.#written.onReply = (said) => this.#composer.reply(said);
    this.#written.onChange = (said) => this.#composer.change(said);
    this.#written.onImage = () => this.#isAtEnd && this.#goToEnd();
    this.#scrolls.append(this.#written.log);
    this.#scrolls.addEventListener("scroll", () => (this.#isAtEnd = this.#seesEnd));
    find("#chat .close").addEventListener("click", onClose);
    panel.addEventListener("dragover", (event) => event.preventDefault());
    panel.addEventListener("drop", (event) => {
      event.preventDefault();
      this.#composer.drop(event);
    });
  }

  get isUseful(): boolean {
    return this.isAllowed && this.hasOthers;
  }

  /** Returns whether someone else has written something that this person hasn't seen. */
  add(more: Said[]): boolean {
    let news: Said | undefined;
    for (const said of more) {
      const isNews = this.#written.isNews(said);
      this.#written.put(said);
      if (isNews && !said.isYou && !this.#isOpen) {
        this.unread += 1;
        news = said;
      }
    }
    // Someone who reads further up stays there.
    if (this.#isAtEnd || (more.length === 1 && more[0] === this.#written.last && more[0]!.isYou)) {
      this.#goToEnd();
    }
    if (news) {
      this.preview(this.#written.face(news), news.name, brief(news));
    }
    return news !== undefined;
  }

  /** Says for a moment what someone has done. */
  preview(face: HTMLElement, name: string, what: string): void {
    const text = document.createElement("p");
    const who = document.createElement("strong");
    who.textContent = name;
    text.append(who, " ", what);
    this.#preview.replaceChildren(face, text);
  }

  showTyping(people: bigint[]): void {
    const names = people.map(this.#around.nameOf).filter((name) => name !== undefined);
    this.#typing.textContent = whoWrites(names);
  }

  /** Call this while the panel shows. */
  open(): void {
    this.unread = 0;
    if (!this.#isOpen) {
      this.#isOpen = true;
      this.#goToEnd();
      this.#composer.focus();
    }
  }

  close(): void {
    this.#isOpen = false;
  }

  /** For another desktop. */
  clear(): void {
    this.#written.clear();
    this.#composer.clear();
    this.#typing.textContent = "";
    this.unread = 0;
    this.isAllowed = false;
  }

  get #seesEnd(): boolean {
    const { scrollHeight, scrollTop, clientHeight } = this.#scrolls;
    return scrollHeight - scrollTop - clientHeight < 8;
  }

  #goToEnd(): void {
    this.#scrolls.scrollTop = this.#scrolls.scrollHeight;
    this.#isAtEnd = true;
  }
}
