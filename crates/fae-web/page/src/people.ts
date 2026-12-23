// The list of who else is connected. It only shows while someone is, so that nobody is watched
// without knowing.

import type { Input, Person } from "./between.ts";
import { colorOf } from "./overlay.ts";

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

  /** Returns what has happened that this person should know about, if anything. */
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
    this.#title.textContent = summary(people);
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
    const asks = whoAsks(people).find(
      ({ number }) => !before.find((person) => person.number === number)?.asksForControl,
    );
    if (asks) {
      return `${asks.name} asks for control`;
    }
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
    const name = document.createElement("strong");
    // Names can be long, and can't be markup.
    name.textContent = person.isYou ? `${person.name} (you)` : person.name;
    name.style.setProperty("--color", colorOf(person.number));
    const access = document.createElement("span");
    access.textContent = person.asksForControl ? "Asks for control" : MAY[person.access];
    item.append(name, access);
    if (person.isYou && person.access === "watching" && !person.asksForControl) {
      item.append(this.#button("Ask for control", { does: "ask for control" }));
    }
    if (isOwner && !person.isYou) {
      if (person.access !== "owner") {
        const control = person.access !== "control";
        item.append(
          this.#button(control ? "Give control" : "Take control back", {
            does: "allow",
            person: person.number,
            control,
          }),
        );
      }
      if (person.asksForControl) {
        const no = { does: "allow", person: person.number, control: false } as const;
        item.append(this.#button("Not now", no));
        return item;
      }
      item.append(this.#button("Remove", { does: "remove", person: person.number }));
    }
    return item;
  }

  #button(text: string, change: Change): HTMLElement {
    const button = document.createElement("button");
    button.textContent = text;
    button.onclick = () => this.#onChange(change);
    return button;
  }
}
