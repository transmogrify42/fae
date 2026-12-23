// The list of who else is connected. It only shows while someone is, so that nobody is watched
// without knowing.

import type { Input, Person } from "./between.ts";
import { SVG, colorOf } from "./overlay.ts";

type Change = Extract<Input, { does: "allow" | "remove" | "ask for control" }>;

/** What the closed list says. */
export function summary(people: Person[]): string {
  const asks = whoAsks(people)[0];
  if (asks) {
    return `${asks.name} asks for control`;
  }
  const names = people.filter((person) => !person.isYou).map((person) => person.name);
  return names.length > 2 ? `With ${names.length} others` : `With ${names.join(" and ")}`;
}

/** Only the owner can answer them. */
export function whoAsks(people: Person[]): Person[] {
  const isOwner = people.some(({ isYou, access }) => isYou && access === "owner");
  return isOwner ? people.filter(({ asksForControl }) => asksForControl) : [];
}

/** How many bells fit in the closed list. */
const MOST_BELLS = 5;

/** Someone's sign, in the color of their pointer. */
function bell(person: Person): SVGSVGElement {
  const bell = document.createElementNS(SVG, "svg");
  bell.classList.add("bell");
  bell.setAttribute("viewBox", "-50 -14 100 160");
  bell.setAttribute("aria-hidden", "true");
  bell.style.setProperty("--color", colorOf(person.number));
  const use = document.createElementNS(SVG, "use");
  use.setAttribute("href", "#bell");
  bell.append(use);
  return bell;
}

const MAY = { watching: "Can watch", control: "Has control", owner: "Owner" };

export class People {
  #list = document.querySelector("details")!;
  #title = document.querySelector("summary")!;
  #items = document.querySelector("details ul")!;
  #people: Person[] = [];
  #onChange: (change: Change) => void;
  /** Otherwise this person can only watch. The desktop makes sure of it. */
  canControl = true;
  /** Your own number. */
  you = 0n;

  constructor(onChange: (change: Change) => void, onClose: () => void) {
    this.#onChange = onChange;
    this.#list.addEventListener("toggle", () => this.#list.open || onClose());
    this.#list.addEventListener("keydown", ({ key }) => key === "Escape" && this.close());
  }

  has(target: EventTarget | null): boolean {
    return target instanceof Node && this.#list.contains(target);
  }

  close(): void {
    this.#list.open = false;
  }

  get isOwner(): boolean {
    return this.#people.some(({ isYou, access }) => isYou && access === "owner");
  }

  /** Whether someone else is there. */
  get hasOthers(): boolean {
    return this.#people.length > 1;
  }

  /** Returns what the owner has decided about this person, if anything. */
  show(people: Person[]): string | undefined {
    const news = this.#news(people);
    this.#people = people;
    const you = people.find((person) => person.isYou);
    this.you = you?.number ?? 0n;
    this.canControl = you?.access !== "watching";
    this.#list.hidden = people.length < 2;
    if (this.#list.hidden) {
      this.close();
      return news;
    }
    const hadFocus = this.has(document.activeElement);
    const asking = whoAsks(people);
    const bells = document.createElement("span");
    bells.className = "bells";
    const shown = asking.length > 0 ? asking : people.filter((person) => !person.isYou);
    bells.append(...shown.slice(0, MOST_BELLS).map(bell));
    const text = document.createElement("span");
    text.textContent = summary(people);
    this.#title.classList.toggle("asks", asking.length > 0);
    this.#title.replaceChildren(bells, text);
    this.#items.replaceChildren(
      ...people.map((person) => this.#item(person, you?.access === "owner")),
    );
    // The button that had it is a new one now.
    if (hadFocus && !this.has(document.activeElement)) {
      this.#title.focus();
    }
    return news;
  }

  #news(people: Person[]): string | undefined {
    const before = this.#people;
    const [was, is] = [before, people].map((all) => all.find((person) => person.isYou));
    if (!was || !is || was.number !== is.number) {
      return undefined;
    }
    if (was.access !== is.access) {
      return is.access === "control" ? "You have control now" : "You can only watch now";
    }
    return was.asksForControl && !is.asksForControl
      ? "The owner didn't give you control"
      : undefined;
  }

  #item(person: Person, isOwner: boolean): HTMLElement {
    const item = document.createElement("li");
    const about = document.createElement("p");
    const name = document.createElement("strong");
    // Names can be long, and can't be markup.
    name.textContent = person.isYou ? `${person.name} (you)` : person.name;
    const access = document.createElement("small");
    access.textContent = person.asksForControl ? "Asks for control" : MAY[person.access];
    about.append(name, access);
    const actions = document.createElement("menu");
    actions.append(...this.#actions(person, isOwner));
    item.append(bell(person), about, actions);
    return item;
  }

  #actions(person: Person, isOwner: boolean): HTMLElement[] {
    const { number, access, isYou, asksForControl } = person;
    if (isYou) {
      return access === "watching" && !asksForControl
        ? [this.#button("Ask for control", "", { does: "ask for control" })]
        : [];
    }
    if (!isOwner) {
      return [];
    }
    const remove = this.#button("Remove", "plain", { does: "remove", person: number });
    const allow = (text: string, look: string, control: boolean): HTMLElement =>
      this.#button(text, look, { does: "allow", person: number, control });
    if (access === "owner") {
      return [remove];
    }
    if (asksForControl) {
      return [allow("Not now", "plain", false), allow("Give control", "main", true)];
    }
    const control = access !== "control";
    return [remove, allow(control ? "Give control" : "Take control back", "", control)];
  }

  #button(text: string, look: string, change: Change): HTMLElement {
    const button = document.createElement("button");
    button.type = "button";
    button.className = look;
    button.textContent = text;
    button.onclick = () => this.#onChange(change);
    return button;
  }
}
