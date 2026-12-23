// The list of who else is connected. It only shows while someone is, so that nobody is watched
// without knowing.

import type { Input, Person } from "./between.ts";

type Change = Extract<Input, { does: "allow" | "remove" }>;

/** What the closed list says. */
export function summary(people: Person[]): string {
  const names = people.filter((person) => !person.isYou).map((person) => person.name);
  return names.length > 2 ? `With ${names.length} others` : `With ${names.join(" and ")}`;
}

const MAY = { watching: "Can watch", control: "Has control", owner: "Owner" };

export class People {
  #list = document.querySelector("details")!;
  #title = document.querySelector("summary")!;
  #items = document.querySelector("details ul")!;
  #onChange: (change: Change) => void;
  /** Otherwise this person can only watch. The desktop makes sure of it. */
  canControl = true;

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

  show(people: Person[]): void {
    const you = people.find((person) => person.isYou);
    this.canControl = you?.access !== "watching";
    this.#list.hidden = people.length < 2;
    if (this.#list.hidden) {
      this.close();
      return;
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
  }

  #item(person: Person, isOwner: boolean): HTMLElement {
    const item = document.createElement("li");
    const name = document.createElement("strong");
    // Names can be long, and can't be markup.
    name.textContent = person.isYou ? `${person.name} (you)` : person.name;
    const access = document.createElement("span");
    access.textContent = MAY[person.access];
    item.append(name, access);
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
