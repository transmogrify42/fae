// The strip with the clipboard history, at the bottom of the desktop. The place to search always has the
// keyboard, so typing searches, and the arrow keys go from card to card.

import { about, draw, matches, wordsOf } from "./cards.ts";
import { type Card, fresh, type Group, type History, NOW, withNow } from "./clippings.ts";
import type { State } from "./keeping.ts";
import { faceOf, readText, type Thing } from "./face.ts";
import * as rich from "./rich.ts";

/** White dots and black text are both easy to tell from these. */
const COLORS = ["#ff9f1a", "#f0386b", "#24b35f", "#2f80ff", "#a259e6", "#12a5b5", "#c98a00", "#8a8f98"];

/** How many cards to draw at first, and more once someone gets there. */
const SOME = 40;

const DOWN = '<svg class="down" viewBox="0 0 20 20" aria-hidden="true"><path d="M5 8l5 5 5-5"/></svg>';

type Item = {
  text: string;
  /** Before it is a dot. */
  color?: string;
  /** Whether it is on, if it can be. */
  isOn?: boolean;
  does: () => void;
};

export class Strip {
  #window = document.querySelector<HTMLDialogElement>("#strip")!;
  #search = this.#find<HTMLInputElement>("input[type=search]");
  #tabs = this.#find("nav > div");
  #cards = this.#find(".cards");
  #empty = this.#find(".empty");
  #menu = this.#find(".menu");
  #editor = this.#find<HTMLFormElement>("form");
  #paper = this.#find(".paper");
  /** None while there is no history here. */
  #history: History | undefined;
  /** The id of a group. Empty for everything. */
  #group = "";
  #state: State | undefined;
  #shown: Card[] = [];
  /** The id of the card that Enter pastes. */
  #chosen = "";
  #hasChosen = false;
  #count = SOME;
  /** The group whose name is being written. */
  #naming: string | undefined;
  #editing: Card | undefined;
  /** What is on this computer's clipboard. */
  #now: Card | undefined;
  onOpen = (): void => {};
  onPaste = (_card: Card): void => {};
  onProblem = (_text: string): void => {};
  onClose = (): void => {};

  constructor() {
    this.#find(".find").addEventListener("click", () => {
      this.#window.classList.add("searches");
      this.#search.focus();
    });
    this.#find(".clear").addEventListener("click", () => this.#stopSearching());
    this.#find(".all").addEventListener("click", () => this.#open(""));
    this.#find(".new").addEventListener("click", () => void this.#newGroup());
    this.#search.addEventListener("input", () => {
      this.#window.classList.toggle("searches", this.#search.value !== "");
      this.#count = SOME;
      this.#show(true);
    });
    // The place to search keeps the keyboard.
    this.#find("section").addEventListener("mousedown", (event) => {
      if (!(event.target as Element).closest("button, input")) {
        event.preventDefault();
      }
    });
    this.#cards.addEventListener("click", (event) => {
      const card = this.#cardAt(event.target);
      if (!card) {
        return;
      }
      if ((event.target as Element).closest(".more")) {
        this.#pick(card.id);
        this.#openMenu(this.#itemsFor(card), event);
      } else {
        this.#paste(card);
      }
    });
    this.#cards.addEventListener("contextmenu", (event) => {
      const card = this.#cardAt(event.target);
      if (card) {
        event.preventDefault();
        this.#pick(card.id);
        this.#openMenu(this.#itemsFor(card), event);
      }
    });
    // Most mice only have a wheel that goes up and down.
    this.#cards.addEventListener(
      "wheel",
      (event) => {
        if (event.deltaX === 0) {
          this.#cards.scrollLeft += event.deltaY;
        }
      },
      { passive: true },
    );
    this.#cards.addEventListener("scroll", () => {
      const { scrollLeft, clientWidth, scrollWidth } = this.#cards;
      if (this.#count < this.#shown.length && scrollLeft + 2 * clientWidth > scrollWidth) {
        this.#count += SOME;
        this.#draw();
      }
    });
    this.#window.addEventListener("keydown", (event) => this.#press(event));
    // Everything but the strip is the window itself.
    this.#window.addEventListener("mousedown", (event) => {
      // What someone has changed shouldn't be gone after a click beside it.
      if (event.target === this.#window && !this.#editing) {
        event.preventDefault();
        this.close();
      }
    });
    this.#window.addEventListener("cancel", (event) => {
      if (this.#editing || this.#search.value !== "" || this.#naming !== undefined) {
        event.preventDefault();
        this.#goBack();
      }
    });
    this.#window.addEventListener("close", () => {
      this.#stopEditing();
      this.#naming = undefined;
      this.onClose();
    });
    this.#menu.addEventListener("toggle", (event) => {
      if ((event as ToggleEvent).newState === "closed" && this.isOpen && !this.#editing) {
        this.#search.focus();
      }
    });
    this.#menu.addEventListener("keydown", (event) => this.#moveInMenu(event));
    this.#editor.addEventListener("submit", (event) => {
      event.preventDefault();
      void this.#saveEdit();
    });
    this.#find(".cancel").addEventListener("click", () => this.#stopEditing());
    for (const button of this.#editor.querySelectorAll<HTMLButtonElement>("[value]")) {
      // The text keeps what is selected.
      button.addEventListener("mousedown", (event) => event.preventDefault());
      button.addEventListener("click", () => {
        this.#paper.focus();
        document.execCommand(button.value);
        this.#showStyles();
      });
    }
    document.addEventListener("selectionchange", () => this.#editing && this.#showStyles());
    // Only what someone can see comes along, and nothing that would load from somewhere.
    this.#paper.addEventListener("paste", (event) => {
      event.preventDefault();
      document.execCommand("insertText", false, event.clipboardData?.getData("text/plain") ?? "");
    });
    this.#paper.addEventListener("drop", (event) => event.preventDefault());
  }

  #find<Kind extends HTMLElement = HTMLElement>(what: string): Kind {
    return this.#window.querySelector<Kind>(what)!;
  }

  get isOpen(): boolean {
    return this.#window.open;
  }

  /** The history that is there now, and what is new about it. */
  show(history: History | undefined, state: State | undefined): void {
    this.#state = state;
    if (history !== this.#history) {
      this.#history = history;
      this.#drawn.clear();
      history ? (history.onChange = () => this.isOpen && this.#show(false)) : this.close();
    }
    if (this.isOpen) {
      this.#show(false);
      this.refresh();
    }
  }

  open(): void {
    if (!this.#history || this.isOpen) {
      return;
    }
    this.#search.value = "";
    this.#window.classList.remove("searches");
    this.#group = "";
    this.#count = SOME;
    this.#chosen = "";
    this.#now = undefined;
    this.#cards.scrollLeft = 0;
    this.#show(true);
    this.#window.showModal();
    this.#search.focus();
    this.refresh();
    this.onOpen();
  }

  /** What is on this computer's clipboard, once the browser has said that. */
  showNow(card: Card): void {
    this.#now = card;
    if (this.isOpen) {
      this.#show(false);
    }
  }

  close(): void {
    this.#window.close();
  }

  /** Something has changed. */
  refresh(): void {
    if (this.isOpen) {
      this.#try(this.#history?.refresh());
    }
  }

  #try(what: Promise<void> | undefined): void {
    what?.catch((reason: Error) => this.onProblem(reason.message));
  }

  #open(group: string): void {
    this.#stopSearching();
    this.#group = group;
    this.#show(true);
  }

  #stopSearching(): void {
    this.#search.value = "";
    this.#window.classList.remove("searches");
    this.#count = SOME;
    this.#cards.scrollLeft = 0;
    this.#show(true);
    this.#search.focus();
  }

  /** Escape goes one step back. */
  #goBack(): void {
    if (this.#editing) {
      this.#stopEditing();
    } else if (this.#naming !== undefined) {
      this.#naming = undefined;
      this.#showTabs();
      this.#search.focus();
    } else {
      this.#stopSearching();
    }
  }

  #press(event: KeyboardEvent): void {
    if (this.#editing || event.target !== this.#search || event.isComposing) {
      return;
    }
    const at = this.#shown.findIndex(({ id }) => id === this.#chosen);
    const card = this.#shown[at];
    const page = Math.max(1, Math.floor(this.#cards.clientWidth / (this.#cards.firstElementChild?.clientWidth || 1)) - 1);
    const steps: Record<string, number> = { ArrowRight: 1, ArrowLeft: -1, PageDown: page, PageUp: -page };
    const step = steps[event.key];
    if (step !== undefined && !event.shiftKey && !event.ctrlKey && !event.altKey && !event.metaKey) {
      event.preventDefault();
      this.#goTo(at + step);
    } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      // From group to group.
      event.preventDefault();
      const groups = ["", ...(this.#history?.groups.keys() ?? [])];
      const next = groups[groups.indexOf(this.#group) + (event.key === "ArrowDown" ? 1 : -1)];
      if (next !== undefined && this.#search.value === "") {
        this.#open(next);
      }
    } else if (event.key === "Enter" && card) {
      event.preventDefault();
      this.#paste(card);
    } else if (event.key === "Delete" && card && this.#search.selectionStart === this.#search.value.length) {
      event.preventDefault();
      this.#delete(card);
    } else if ((event.key === "ContextMenu" || (event.key === "F10" && event.shiftKey)) && card) {
      event.preventDefault();
      this.#openMenu(this.#itemsFor(card), undefined);
    }
  }

  #goTo(at: number): void {
    const place = Math.max(0, Math.min(at, this.#shown.length - 1));
    if (place >= this.#count) {
      this.#count = place + SOME;
      this.#draw();
    }
    const card = this.#shown[place];
    if (card) {
      this.#pick(card.id);
      this.#elementOf(card.id)?.scrollIntoView({ inline: place === 0 ? "end" : "nearest", block: "nearest" });
    }
  }

  #elementOf(id: string): HTMLElement | null {
    return this.#cards.querySelector(`#card-${CSS.escape(id)}`);
  }

  #cardAt(target: EventTarget | null): Card | undefined {
    const element = target instanceof Element ? target.closest("article") : undefined;
    return this.#shown.find(({ id }) => `card-${id}` === element?.id);
  }

  /** Someone goes to this one. */
  #pick(id: string): void {
    this.#hasChosen = true;
    this.#choose(id);
  }

  #choose(id: string): void {
    this.#chosen = id;
    for (const element of this.#cards.children) {
      element.ariaSelected = String(element.id === `card-${id}`);
    }
    id ? this.#search.setAttribute("aria-activedescendant", `card-${id}`) : this.#search.removeAttribute("aria-activedescendant");
  }

  #paste(card: Card): void {
    this.close();
    this.onPaste(card);
  }

  #delete(card: Card): void {
    if (card.id === NOW) {
      return;
    }
    const at = this.#shown.indexOf(card);
    this.#chosen = (this.#shown[at + 1] ?? this.#shown[at - 1])?.id ?? "";
    this.#try(this.#history?.delete(card));
  }

  /** Finds out what to show. `startsOver` chooses the first card again. */
  #show(startsOver: boolean): void {
    const words = wordsOf(this.#search.value);
    const all = withNow(this.#history?.cards ?? [], this.#now);
    if (this.#group !== "" && !this.#history?.groups.has(this.#group)) {
      this.#group = "";
    }
    this.#shown =
      words.length > 0
        ? all.filter((card) => matches(card, words))
        : all.filter(({ face }) => this.#group === "" || face.groups.includes(this.#group));
    this.#hasChosen &&= !startsOver;
    // What comes while they look goes first, unless they have gone to another one.
    if (!this.#hasChosen || !this.#shown.some(({ id }) => id === this.#chosen)) {
      this.#chosen = this.#shown[0]?.id ?? "";
    }
    this.#showTabs();
    this.#draw();
  }

  /** What was drawn before stays, so that nothing flickers. */
  #drawn = new Map<string, { card: Card; words: string; element: HTMLElement }>();

  #draw(): void {
    const words = wordsOf(this.#search.value);
    const known = this.#drawn;
    this.#drawn = new Map();
    for (const card of this.#shown.slice(0, this.#count)) {
      const before = known.get(card.id);
      const isSame = before?.card === card && before.words === words.join(" ");
      const element = isSame
        ? before.element
        : draw(card, words, card.icon ? this.#history?.icon(card.icon) : undefined);
      element.ariaLabel = about(card);
      this.#drawn.set(card.id, { card, words: words.join(" "), element });
    }
    this.#cards.replaceChildren(...[...this.#drawn.values()].map(({ element }) => element));
    this.#choose(this.#chosen);
    const isEmpty = this.#shown.length === 0;
    this.#cards.hidden = isEmpty;
    this.#empty.hidden = !isEmpty;
    const { code, problem, settings } = this.#state ?? {};
    this.#window.classList.toggle("closed", code !== undefined || problem !== undefined);
    if (code !== undefined) {
      const [how, shown] = [document.createElement("span"), document.createElement("code")];
      how.textContent = "To see your history here, allow this code in the clipboard settings of a device that shows it";
      shown.textContent = code;
      this.#empty.replaceChildren(how, shown);
    } else if (words.length > 0) {
      this.#empty.textContent = "Nothing found";
    } else if (this.#group !== "") {
      this.#empty.textContent = "No cards in this group yet";
    } else {
      const isOn = settings?.isOn ?? true;
      this.#empty.textContent =
        problem ?? (isOn ? "What you copy appears here" : "The history is off. You can turn it on in Settings");
    }
  }

  #showTabs(): void {
    const groups = [...(this.#history?.groups ?? [])];
    this.#find(".all").ariaPressed = String(this.#group === "" && this.#search.value === "");
    // Whoever writes a name goes on with that.
    if (this.#naming !== undefined && this.#tabs.contains(document.activeElement)) {
      return;
    }
    this.#tabs.replaceChildren(
      ...groups.map(([id, group]) => (id === this.#naming ? this.#nameOf(id, group) : this.#tabOf(id, group))),
    );
  }

  #tabOf(id: string, group: Group): HTMLElement {
    const button = document.createElement("button");
    button.type = "button";
    const isOn = id === this.#group && this.#search.value === "";
    button.ariaPressed = String(isOn);
    button.title = group.name;
    const name = document.createElement("span");
    name.textContent = group.name;
    button.append(dot(group.color), name);
    if (isOn) {
      button.insertAdjacentHTML("beforeend", DOWN);
      button.ariaHasPopup = "menu";
    }
    button.addEventListener("click", () => {
      isOn ? this.#openMenu(this.#itemsOf(id, group), undefined, button) : this.#open(id);
    });
    button.addEventListener("contextmenu", (event) => {
      event.preventDefault();
      this.#openMenu(this.#itemsOf(id, group), undefined, button);
    });
    return button;
  }

  #nameOf(id: string, group: Group): HTMLElement {
    const label = document.createElement("label");
    const input = document.createElement("input");
    input.value = group.name;
    input.maxLength = 40;
    input.ariaLabel = "Name of the group";
    label.append(dot(group.color), input);
    const finish = (): void => {
      if (this.#naming !== id) {
        return;
      }
      this.#naming = undefined;
      const name = input.value.trim() || group.name;
      this.#try(this.#history?.saveGroup(id, { ...group, name }));
      this.#search.focus();
      this.#showTabs();
    };
    input.addEventListener("keydown", (event) => {
      if (event.key === "Enter" && !event.isComposing) {
        event.preventDefault();
        finish();
      }
    });
    input.addEventListener("blur", finish);
    // Once it is there.
    queueMicrotask(() => input.select());
    return label;
  }

  async #newGroup(card?: Card): Promise<void> {
    const groups = this.#history?.groups;
    if (!groups) {
      return;
    }
    const used = [...groups.values()].map(({ color }) => color);
    const color = COLORS.find((color) => !used.includes(color)) ?? COLORS[groups.size % COLORS.length]!;
    const id = fresh();
    try {
      await this.#history!.saveGroup(id, { name: "New group", color, at: Date.now() });
      if (card) {
        await this.#history!.putInto(card, id, true);
      }
      this.#search.value = "";
      this.#window.classList.remove("searches");
      this.#group = id;
      this.#naming = id;
      this.#show(true);
    } catch (reason) {
      this.onProblem((reason as Error).message);
    }
  }

  // The menu.

  #itemsFor(card: Card): (Item | "line")[] {
    const { text } = card.face;
    if (card.id === NOW) {
      return [{ text: "Paste", does: () => this.#paste(card) }];
    }
    const groups = [...(this.#history?.groups ?? [])];
    return [
      { text: "Paste", does: () => this.#paste(card) },
      ...(text !== "" ? [{ text: "Edit", does: () => void this.#edit(card) }] : []),
      "line",
      ...groups.map(([id, { name, color }]) => {
        const isOn = card.face.groups.includes(id);
        const does = (): void => this.#try(this.#history?.putInto(card, id, !isOn));
        return { text: name, color, isOn, does };
      }),
      { text: "New group", does: () => void this.#newGroup(card) },
      "line",
      { text: "Delete", does: () => this.#delete(card) },
    ];
  }

  #itemsOf(id: string, group: Group): (Item | "line")[] {
    const rename = (): void => {
      this.#naming = id;
      this.#showTabs();
    };
    return [
      { text: "Rename", does: rename },
      "line",
      ...COLORS.map((color, at) => ({
        text: ["Orange", "Pink", "Green", "Blue", "Purple", "Teal", "Yellow", "Gray"][at]!,
        color,
        isOn: color === group.color,
        does: () => this.#try(this.#history?.saveGroup(id, { ...group, color })),
      })),
      "line",
      { text: "Delete group", does: () => this.#try(this.#history?.deleteGroup(id)) },
    ];
  }

  /** At the pointer, above a button, or above the chosen card. */
  #openMenu(items: (Item | "line")[], event: MouseEvent | undefined, button?: HTMLElement): void {
    this.#menu.replaceChildren(
      ...items.map((item) => {
        if (item === "line") {
          return document.createElement("hr");
        }
        const { text, color, isOn, does } = item;
        const element = document.createElement("button");
        element.type = "button";
        element.role = isOn === undefined ? "menuitem" : "menuitemcheckbox";
        if (isOn !== undefined) {
          element.ariaChecked = String(isOn);
        }
        element.append(...(color ? [dot(color)] : []), text);
        element.addEventListener("click", () => {
          this.#menu.hidePopover();
          does();
        });
        return element;
      }),
    );
    this.#menu.showPopover();
    const { offsetWidth: width, offsetHeight: height } = this.#menu;
    const box = (button ?? this.#elementOf(this.#chosen))?.getBoundingClientRect();
    const left = event ? event.clientX : (box?.left ?? 0);
    const bottom = event ? event.clientY : (box?.top ?? innerHeight) - 8;
    this.#menu.style.left = `${Math.max(8, Math.min(left, innerWidth - width - 8))}px`;
    this.#menu.style.top = `${Math.max(8, bottom - height)}px`;
    this.#menu.querySelector("button")!.focus();
  }

  #moveInMenu(event: KeyboardEvent): void {
    const items = [...this.#menu.querySelectorAll("button")];
    const at = items.indexOf(document.activeElement as HTMLButtonElement);
    const places: Record<string, number> = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: -1 };
    const place = places[event.key];
    if (place !== undefined) {
      event.preventDefault();
      items.at(place % items.length)!.focus();
    } else if (event.key === "Tab") {
      event.preventDefault();
      this.#menu.hidePopover();
    }
  }

  // The editor.

  async #edit(card: Card): Promise<void> {
    let things: Thing[];
    try {
      things = await this.#history!.things(card);
    } catch (reason) {
      this.onProblem((reason as Error).message);
      return;
    }
    const find = (kind: string): string | undefined => {
      const thing = things.find((one) => one.kind === kind);
      return thing && readText(thing.data);
    };
    const html = find("richText");
    const formatted = html === undefined ? undefined : rich.readAll(html);
    const text = find("text") ?? "";
    this.#editing = card;
    this.#pick(card.id);
    this.#paper.replaceChildren();
    if (formatted && !rich.isPlain(formatted)) {
      this.#paper.append(...rich.build(formatted.blocks));
    } else {
      // As parts of a page, because what gets a style goes through those.
      const lines = document.createElement(card.face.source.isTerminal ? "pre" : "p");
      lines.append(...text.split("\n").flatMap((line, at) => (at > 0 ? [document.createElement("br"), line] : [line])));
      this.#paper.append(lines);
    }
    this.#paper.className = `paper ${card.face.source.isTerminal || formatted?.isCode ? "code" : ""}`;
    this.#window.classList.add("edits");
    this.#editor.hidden = false;
    this.#elementOf(card.id)?.scrollIntoView({ inline: "nearest", block: "nearest" });
    const box = this.#elementOf(card.id)?.getBoundingClientRect();
    const middle = box ? box.left + box.width / 2 : innerWidth / 2;
    const width = this.#editor.offsetWidth;
    const left = Math.max(16, Math.min(middle - width / 2, innerWidth - width - 16));
    this.#editor.style.left = `${left}px`;
    this.#editor.style.setProperty("--arrow", `${Math.max(40, Math.min(middle - left, width - 40))}px`);
    this.#paper.focus();
    getSelection()?.selectAllChildren(this.#paper);
    getSelection()?.collapseToEnd();
    this.#paper.scrollTop = 0;
  }

  #showStyles(): void {
    // A heading is always bold, so that isn't something to turn off.
    const at = getSelection()?.focusNode;
    const isHeading = (at instanceof Element ? at : at?.parentElement)?.closest("h1, h2") != null;
    for (const button of this.#editor.querySelectorAll<HTMLButtonElement>("[value]")) {
      button.ariaPressed = String(document.queryCommandState(button.value) && !(isHeading && button.value === "bold"));
    }
  }

  #stopEditing(): void {
    if (this.#editing) {
      this.#editing = undefined;
      this.#editor.hidden = true;
      this.#window.classList.remove("edits");
      this.#search.focus();
    }
  }

  async #saveEdit(): Promise<void> {
    const card = this.#editing;
    if (!card || !this.#history) {
      return;
    }
    const written = this.#paper.innerText.replace(/\n$/, "");
    if (written.trim() === "") {
      this.#stopEditing();
      this.#delete(card);
      return;
    }
    const blocks = rich.readEditor(this.#paper);
    // Plain text can have empty lines, and what a terminal shows.
    const isPlain = !this.#paper.querySelector("[data-css], [data-block], [data-link], b, strong, i, em, u, s, strike, h1, h2, li, td");
    const text = isPlain ? written : rich.textOf(blocks);
    const things: Thing[] = [{ kind: "text", data: new TextEncoder().encode(text) }];
    if (!isPlain) {
      things.push({ kind: "richText", data: new TextEncoder().encode(rich.htmlOf(blocks)) });
    }
    this.#stopEditing();
    try {
      await this.#history.edit(card, things, await faceOf(things, card.face.source));
    } catch (reason) {
      this.onProblem((reason as Error).message);
    }
  }
}

function dot(color: string): HTMLElement {
  const dot = document.createElement("i");
  dot.style.background = color;
  return dot;
}
