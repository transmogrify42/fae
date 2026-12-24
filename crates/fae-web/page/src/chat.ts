// Where people write to each other: in a desktop, whose apps never see it, and in the rooms of their
// teams, which stay when a desktop ends.

import type { Input, Person, Said } from "./between.ts";
import { Composer } from "./composer.ts";
import { type Around, Room, brief } from "./room.ts";

/** Where the browser keeps when someone last read a room. */
const READ = "read:";

/** Who is writing, for a person to read. */
export function whoWrites(names: string[]): string {
  if (names.length > 2) {
    return "Several people are writing";
  }
  return names.length === 0 ? "" : `${names.join(" and ")} ${names.length > 1 ? "are" : "is"} writing`;
}

export class Chat {
  #title: HTMLElement;
  #choice: HTMLSelectElement;
  #scrolls: HTMLElement;
  #typing: HTMLElement;
  #preview: HTMLElement;
  #picker: HTMLElement;
  #composer: Composer;
  #tell: (input: Input) => void;
  #around: Around;
  /** What the people in the desktop write. */
  #desktop: Room;
  #rooms: Room[] = [];
  /** The one that shows. */
  #current: Room;
  #isOpen = false;
  #isAtEnd = true;
  /** Whether this person may chat in the desktop. */
  isAllowed = false;
  /** Whether someone else is in the desktop. */
  hasOthers = false;

  constructor(
    find: <Kind extends HTMLElement>(what: string) => Kind,
    around: Around,
    tell: (input: Input) => void,
    say: (problem: string) => void,
    onClose: () => void,
  ) {
    const panel = find("#chat");
    this.#title = find("#chat h2");
    this.#choice = find("#chat select");
    this.#scrolls = find("#messages");
    this.#typing = find("#typing");
    this.#preview = find("#said");
    this.#picker = find("#reactions");
    this.#around = around;
    this.#tell = tell;
    this.#composer = new Composer(find("#chat footer"), (input) => tell({ ...input, room: this.#current.name }));
    this.#composer.names = () => this.#current.around.names();
    this.#composer.onProblem = say;
    this.#composer.last = () => this.#current.lastOfYours;
    this.#current = this.#desktop = this.#make("", around);
    this.#scrolls.append(this.#current.log);
    this.#scrolls.addEventListener("scroll", () => (this.#isAtEnd = this.#seesEnd));
    this.#choice.addEventListener("change", () => {
      this.#enter(this.#all.find(({ name }) => name === this.#choice.value));
      this.#composer.focus();
    });
    find("#chat .close").addEventListener("click", onClose);
    panel.addEventListener("dragover", (event) => event.preventDefault());
    panel.addEventListener("drop", (event) => {
      event.preventDefault();
      this.#composer.drop(event);
    });
  }

  #make(name: string, around: Around): Room {
    const room = new Room(name, around, this.#picker, this.#tell);
    room.onReply = (said) => this.#composer.reply(said);
    room.onChange = (said) => this.#composer.change(said);
    room.onImage = () => this.#isAtEnd && this.#goToEnd();
    return room;
  }

  /** The desktop is only one of them while there is someone to talk to. */
  get #all(): Room[] {
    return this.isAllowed && this.hasOthers ? [this.#desktop, ...this.#rooms] : this.#rooms;
  }

  /** Whether there is anywhere to write. */
  get isUseful(): boolean {
    return this.#all.length > 0;
  }

  get unread(): number {
    return this.#all.reduce((sum, { unread }) => sum + unread, 0);
  }

  /** What was written in the rooms comes after this, also what was there before. */
  setRooms(names: string[]): void {
    const old = this.#rooms;
    this.#rooms = names.map((name) => {
      // Who has never been here before doesn't have to read everything.
      if (localStorage.getItem(READ + name) === null) {
        localStorage.setItem(READ + name, String(Math.floor(Date.now() / 1000)));
      }
      let people: Person[] = [];
      const room = this.#make(name, {
        face: this.#around.face,
        names: () => people.filter(({ isYou }) => !isYou).map(({ name }) => name),
        nameOf: (person) => people.find(({ number }) => number === person)?.name,
        you: () => people.find(({ isYou }) => isYou)?.name,
        isOwner: () => false,
      });
      room.draft = old.find((one) => one.name === name)?.draft ?? "";
      this.#setPeople.set(room, (now) => (people = now));
      return room;
    });
    if (this.#current !== this.#desktop) {
      const draft = this.#composer.draft;
      this.#enter(this.#rooms.find(({ name }) => name === this.#current.name));
      this.#composer.draft = draft;
    }
    old.forEach((room) => room.clear());
  }

  #setPeople = new WeakMap<Room, (people: Person[]) => void>();

  setPeople(name: string, people: Person[]): void {
    const room = this.#find(name);
    if (room) {
      this.#setPeople.get(room)?.(people);
    }
  }

  #find(name: string): Room | undefined {
    return name === "" ? this.#desktop : this.#rooms.find((room) => room.name === name);
  }

  /** Shows another one. */
  #enter(room = this.#all[0]): void {
    if (!room || room === this.#current) {
      return;
    }
    this.#current.draft = this.#composer.draft;
    this.#current = room;
    this.#composer.clear();
    this.#composer.draft = room.draft;
    this.#scrolls.replaceChildren(room.log);
    this.#typing.textContent = room.typing;
    this.#goToEnd();
    this.#seen();
    this.update();
  }

  /** Someone has read everything in the one that shows. */
  #seen(): void {
    if (this.#isOpen) {
      this.#current.unread = 0;
      this.#remember(this.#current);
    }
  }

  #remember({ name, last }: Room): void {
    if (name !== "" && last) {
      localStorage.setItem(READ + name, String(last.time));
    }
  }

  /** Returns whether someone else has written something that this person hasn't seen. */
  add(name: string, more: Said[]): boolean {
    const room = this.#find(name);
    if (!room) {
      return false;
    }
    const isShown = room === this.#current;
    const read = Number(localStorage.getItem(READ + name));
    let news: Said | undefined;
    for (const said of more) {
      const isNews = room.isNews(said);
      room.put(said);
      // In a room, what is older than someone's last visit isn't new for them.
      const isOld = name !== "" && said.time <= read;
      if (isNews && !said.isYou && !isOld && !(isShown && this.#isOpen)) {
        room.unread += 1;
        news = said;
      }
    }
    // Someone who reads further up stays there.
    if (isShown && (this.#isAtEnd || (more.length === 1 && more[0] === room.last && more[0]!.isYou))) {
      this.#goToEnd();
    }
    if (isShown) {
      this.#seen();
    }
    if (!news) {
      return false;
    }
    this.preview(room.face(news), news.name, brief(news));
    this.#wanted = room;
    return true;
  }

  /** The one with the last news. */
  #wanted: Room | undefined;

  /** Says for a moment what someone has done. */
  preview(face: HTMLElement, name: string, what: string): void {
    const text = document.createElement("p");
    const who = document.createElement("strong");
    who.textContent = name;
    text.append(who, " ", what);
    this.#preview.replaceChildren(face, text);
  }

  showTyping(name: string, people: bigint[]): void {
    const room = this.#find(name);
    if (!room) {
      return;
    }
    const names = people.map(room.around.nameOf).filter((name) => name !== undefined);
    room.typing = whoWrites(names);
    if (room === this.#current) {
      this.#typing.textContent = room.typing;
    }
  }

  /** Call this while the panel shows. */
  open(): void {
    if (!this.#isOpen) {
      this.#isOpen = true;
      const isThere = this.#all.includes(this.#current) && this.#current.unread > 0;
      this.#enter(isThere ? this.#current : (this.#wanted ?? this.#current));
      this.#wanted = undefined;
      this.#goToEnd();
      this.#composer.focus();
    }
    if (!this.#all.includes(this.#current)) {
      this.#enter();
    }
    this.#seen();
    this.update();
  }

  close(): void {
    this.#isOpen = false;
  }

  /** Shows the names of the rooms, and where there is something to read. */
  update(): void {
    const all = this.#all;
    const isAlone = all.length < 2 && this.#rooms.length === 0;
    this.#title.hidden = !isAlone;
    this.#choice.hidden = isAlone;
    const texts = all.map(({ name, unread }) => (name || "This desktop") + (unread > 0 ? ` (${unread})` : ""));
    // An open list would close.
    const isSame = texts.length === this.#choice.length && texts.every((text, i) => this.#choice.options[i]!.text === text);
    if (!isSame) {
      this.#choice.replaceChildren(...all.map(({ name }, i) => new Option(texts[i], name)));
    }
    this.#choice.value = this.#current.name;
    this.#choice.parentElement!.classList.toggle("news", all.some(({ unread }) => unread > 0));
  }

  /** For another desktop. */
  clear(): void {
    this.#desktop.clear();
    if (this.#current === this.#desktop) {
      this.#composer.clear();
      this.#typing.textContent = "";
    }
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
