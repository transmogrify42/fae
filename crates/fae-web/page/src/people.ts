// Who else is connected. Their faces show while someone is, so that nobody is watched without
// knowing.

import type { Caller, Fit, Input, Person } from "./between.ts";
import { colorOf } from "./overlay.ts";

type Change = Extract<Input, { does: "allow" | "remove" | "ask for control" | "fit everyone" }>;

/** What a screen reader says for the faces. */
export function summary(people: Person[]): string {
  const names = people.filter((person) => !person.isYou).map((person) => person.name);
  return names.length > 2 ? `With ${names.length} others` : `With ${names.join(" and ")}`;
}

/** The first letters of the first name and the last. */
export function initials(name: string): string {
  const words = name.split(/[\s.\-_@]+/).filter((word) => word !== "");
  const picked = words.length > 1 ? [words[0]!, words.at(-1)!] : words;
  return picked.map((word) => [...word][0]!.toLocaleUpperCase()).join("");
}

/** Only the owner can answer them. */
export function whoAsks(people: Person[]): Person[] {
  const isOwner = people.some(({ isYou, access }) => isYou && access === "owner");
  return isOwner ? people.filter(({ asksForControl }) => asksForControl) : [];
}

/** Someone who sees the desktop smaller than this share of its size may not be able to read it. */
const READABLE = 0.9;

type Size = { width: number; height: number };

/** Whether the desktop is too large for someone. */
export function isTooLarge(desktop: Size, fit: Size): boolean {
  const isMuchSmaller = (are: number, need: number): boolean => are < need * READABLE;
  return (
    fit.width > 0 &&
    (isMuchSmaller(fit.width, desktop.width) || isMuchSmaller(fit.height, desktop.height))
  );
}

/** How many faces fit before the rest is a number. */
const MOST_FACES = 4;

const MAY = { watching: "View only", control: "Can control", owner: "Owner" };

export class People {
  #faces: HTMLElement;
  #question: HTMLElement;
  #rows: HTMLElement;
  #count: HTMLElement;
  /** Asks the owner to let this person control the desktop. */
  #asking: HTMLElement;
  #people: Person[] = [];
  /** What the owner can choose, and what they said no to. */
  #fit: Fit = { width: 0, height: 0, isOn: false };
  #refused: Size | undefined;
  #desktop: Size = { width: 0, height: 0 };
  /** The one that the owner is about to remove. */
  #leaving: bigint | undefined;
  /** By what the picture is, so that each is only read once. */
  #pictures = new Map<string, string>();
  /** Who is in the call. */
  #callers = new Map<bigint, Caller>();
  #tell: (change: Change) => void;
  /** Otherwise this person can only watch. The desktop makes sure of it. */
  canControl = true;
  /** Nobody connected can change how large the desktop is. */
  sizeStays = false;
  /** Has the gear in the row of this person. */
  onSettings = (): void => {};
  /** A question has gone without telling the desktop. */
  onAnswer = (): void => {};
  /** Your own number. */
  you = 0n;

  constructor(find: (what: string) => HTMLElement, tell: (change: Change) => void) {
    this.#faces = find("#faces");
    this.#question = find("#question");
    this.#rows = find("#list ul");
    this.#count = find("#list h2");
    this.#asking = find("#list .ask");
    this.#asking.addEventListener("click", () => this.#tell({ does: "ask for control" }));
    this.#tell = tell;
  }

  /** Guests don't decide how large the owner's windows are. The desktop makes sure of it. */
  get canResize(): boolean {
    const hasOwner = this.#people.some(({ access }) => access === "owner");
    return !this.sizeStays && (this.isOwner || (this.canControl && !hasOwner));
  }

  get isOwner(): boolean {
    return this.#people.some(({ isYou, access }) => isYou && access === "owner");
  }

  /** Whether someone else is there. */
  get hasOthers(): boolean {
    return this.#people.length > 1;
  }

  /** Of the others, once each. */
  get names(): string[] {
    const others = this.#people.filter(({ isYou }) => !isYou);
    return [...new Set(others.map(({ name }) => name))];
  }

  get yourName(): string | undefined {
    return this.#people.find(({ isYou }) => isYou)?.name;
  }

  nameOf(number: bigint): string | undefined {
    return this.#people.find((one) => one.number === number)?.name;
  }

  get numbers(): Set<bigint> {
    return new Set(this.#people.map(({ number }) => number));
  }

  get hasQuestion(): boolean {
    return whoAsks(this.#people).length > 0 || this.#isTooLarge;
  }

  get #isTooLarge(): boolean {
    // After a no, only a much smaller window is a reason to ask again.
    return [this.#desktop, this.#refused ?? this.#desktop].every((size) =>
      isTooLarge(size, this.#fit),
    );
  }

  setDesktop(desktop: Size): void {
    this.#desktop = desktop;
    this.#draw();
  }

  /** The owner has given their window another size, so the desktop follows that again. */
  stopFitting(): void {
    if (this.#fit.isOn) {
      this.#refused = this.#fit;
      this.#tell({ does: "fit everyone", isOn: false });
    }
  }

  /** Returns whether the desktop needs another size now. */
  setFit(fit: Fit): boolean {
    const hasChanged = this.#fit.isOn !== fit.isOn;
    this.#fit = fit;
    if (fit.width === 0) {
      this.#refused = undefined;
    }
    this.#draw();
    return hasChanged;
  }

  /** Returns what the owner has decided about this person, if anything. */
  show(people: Person[]): string | undefined {
    const news = this.#news(people);
    this.#people = people;
    const you = people.find((person) => person.isYou);
    this.you = you?.number ?? 0n;
    this.canControl = you?.access !== "watching";
    this.#draw();
    return news;
  }

  setCallers(callers: Caller[]): void {
    this.#callers = new Map(callers.map((caller) => [caller.person, caller]));
    this.#markCallers();
  }

  /** This often changes, so everything stays where it is, also what someone just clicks. */
  #markCallers(): void {
    for (const place of [this.#faces, this.#rows]) {
      for (const face of place.querySelectorAll<HTMLElement>("[data-person]")) {
        const caller = this.#callers.get(BigInt(face.dataset.person!));
        face.classList.toggle("talks", caller?.isTalking === true);
        const mark = face.closest("li")?.querySelector<HTMLElement>(".voice");
        if (mark) {
          mark.hidden = !caller;
          mark.classList.toggle("muted", caller?.isMuted === true);
          mark.title = caller?.isMuted ? "In the call, muted" : "In the call";
          mark.ariaLabel = mark.title;
        }
      }
    }
  }

  #news(people: Person[]): string | undefined {
    const [was, is] = [this.#people, people].map((all) => all.find((person) => person.isYou));
    if (!was || !is || was.number !== is.number) {
      return undefined;
    }
    if (was.access !== is.access) {
      return is.access === "control" ? "You now have control" : "You no longer have control";
    }
    return was.asksForControl && !is.asksForControl
      ? "Your request for control was declined"
      : undefined;
  }

  #draw(): void {
    const others = this.#people.filter((person) => !person.isYou);
    this.#faces.ariaLabel = summary(this.#people);
    const shown = others.length > MOST_FACES ? others.slice(0, MOST_FACES - 1) : others;
    this.#faces.replaceChildren(...shown.map((person) => this.#face(person)));
    if (shown.length < others.length) {
      const more = document.createElement("i");
      more.textContent = `+${others.length - shown.length}`;
      this.#faces.append(more);
    }

    const [asking] = whoAsks(this.#people);
    this.#question.replaceChildren(
      ...(asking ? this.#ask(asking) : this.#isTooLarge ? this.#askToFit() : []),
    );

    // The one that has the keyboard is a new one in a moment.
    const focused = document.activeElement?.closest<HTMLElement>("#list li [data-key]");
    const people = this.#people.filter(({ isAgent }) => !isAgent).length;
    this.#count.textContent = people === 1 ? "1 person" : `${people} people`;
    const mayAsk = ({ isYou, access, asksForControl }: Person): boolean =>
      isYou && access === "watching" && !asksForControl;
    this.#asking.hidden = !this.#people.some(mayAsk);
    this.#rows.replaceChildren(...this.#people.map((person) => this.#row(person)));
    if (focused) {
      const again = this.#rows.querySelector<HTMLElement>(`[data-key="${focused.dataset.key}"]`);
      (again ?? this.#rows.querySelector("button"))?.focus();
    }
    this.#markCallers();
  }

  /** Their picture, or their initials. */
  #face(person: Pick<Person, "number" | "name" | "picture" | "isAgent">): HTMLElement {
    const { number, name, picture, isAgent } = person;
    const face = document.createElement("i");
    face.classList.toggle("agent", isAgent);
    face.style.setProperty("--color", colorOf(number));
    face.ariaHidden = "true";
    face.dataset.person = String(number);
    if (picture.length === 0) {
      face.textContent = initials(name);
      return face;
    }
    const key = `${number} ${picture.length}`;
    let address = this.#pictures.get(key);
    if (!address) {
      address = URL.createObjectURL(new Blob([picture as BlobPart], { type: "image/jpeg" }));
      this.#pictures.set(key, address);
    }
    const image = document.createElement("img");
    image.src = address;
    image.alt = "";
    face.append(image);
    return face;
  }

  /** Of someone who may be gone. */
  faceOf(number: bigint, name: string, isAgent: boolean): HTMLElement {
    const person = this.#people.find((one) => one.number === number);
    return this.#face(person ?? { number, name, picture: new Uint8Array(), isAgent });
  }

  #ask(person: Person): HTMLElement[] {
    const text = document.createElement("p");
    // Names can be long, and can't be markup.
    const name = document.createElement("strong");
    name.textContent = person.name;
    text.append(name, " is requesting control");
    const answer = (words: string, control: boolean): HTMLElement =>
      button(words, () => this.#tell({ does: "allow", person: person.number, control }));
    const yes = answer("Allow", true);
    yes.className = "main";
    return [this.#face(person), text, answer("Decline", false), yes];
  }

  #askToFit(): HTMLElement[] {
    const text = document.createElement("p");
    const size = document.createElement("strong");
    size.textContent = `${this.#fit.width} × ${this.#fit.height}`;
    text.append("Resize to ", size, " to fit everyone’s screen?");
    const no = button("Not now", () => {
      this.#refused = this.#fit;
      this.#draw();
      this.onAnswer();
    });
    const yes = button("Resize", () => this.#tell({ does: "fit everyone", isOn: true }));
    yes.className = "main";
    return [text, no, yes];
  }

  #row(person: Person): HTMLElement {
    const { number, name, access, isYou, asksForControl, isAgent } = person;
    const row = document.createElement("li");
    const about = document.createElement("p");
    if (this.#leaving === number) {
      about.textContent = `Remove ${name}?`;
      const stay = button("Cancel", () => this.#leave(undefined));
      const leave = button("Remove", () => {
        this.#leaving = undefined;
        this.#tell({ does: "remove", person: number });
      });
      leave.className = "main";
      stay.dataset.key = `${number}`;
      const answers = document.createElement("menu");
      answers.append(stay, leave);
      row.append(this.#face(person), about, answers);
      return row;
    }
    const strong = document.createElement("strong");
    strong.textContent = name;
    const small = document.createElement("small");
    small.textContent = isAgent ? "Agent" : asksForControl ? "Requesting control" : MAY[access];
    if (isYou) {
      const you = document.createElement("span");
      you.textContent = " (you)";
      strong.append(you);
    }
    const voice = document.createElement("span");
    voice.className = "voice";
    voice.role = "img";
    voice.append(document.querySelector("#in-call .mute svg")!.cloneNode(true));
    strong.append(voice);
    about.append(strong, small);
    row.append(this.#face(person), about);
    if (isYou) {
      const gear = button("", () => this.onSettings());
      gear.className = "gear";
      gear.title = gear.ariaLabel = "Settings";
      gear.dataset.key = "gear";
      gear.append(document.querySelector("#alone svg")!.cloneNode(true));
      row.append(gear);
      return row;
    }
    if (!this.isOwner) {
      return row;
    }
    const remove = button("", () => this.#leave(number));
    remove.className = "remove";
    remove.title = remove.ariaLabel = `Remove ${name}`;
    remove.dataset.key = `${number}`;
    row.append(remove);
    if (access !== "owner" && !isAgent) {
      const has = access === "control";
      const control = button("", () => this.#tell({ does: "allow", person: number, control: !has }));
      control.className = "switch";
      control.role = "switch";
      control.ariaChecked = String(has);
      control.title = control.ariaLabel = `Allow ${name} to control the desktop`;
      control.dataset.key = `switch ${number}`;
      row.append(control);
    }
    return row;
  }

  #leave(person: bigint | undefined): void {
    this.#leaving = person;
    this.#draw();
  }
}

function button(text: string, done: () => void): HTMLButtonElement {
  const button = document.createElement("button");
  button.type = "button";
  button.textContent = text;
  button.onclick = done;
  return button;
}
