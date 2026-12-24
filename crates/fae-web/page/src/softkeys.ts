// The keyboard on the screen of a phone or a tablet, and above it the keys that it doesn't have.

import type { Character } from "./between.ts";
import { KEYS } from "./keys.ts";

/** What is in the field before someone writes. Without it, no browser says that they delete. */
const FILL = "\n".repeat(32);

/** The field starts over after this much. */
const LONG = 200;

/** Phones change the window's height by less for other reasons. */
const LEAST = 100;

/** Which keys have these, for shortcuts. The desktop hears what they type before it needs that. */
const PLACES = new Map(
  Object.entries({
    Minus: "-",
    Equal: "=",
    BracketLeft: "[",
    BracketRight: "]",
    Backslash: "\\",
    Semicolon: ";",
    Quote: "'",
    Backquote: "`",
    Comma: ",",
    Period: ".",
    Slash: "/",
    Space: " ",
  }).map(([name, character]) => [character, name]),
);

/** What has to be typed so that one text becomes the other: how much to delete, and what to add.
 * Phones correct words after they have written them. */
export function change(before: string, after: string): { deleted: number; added: string } {
  const [old, now] = [[...before], [...after]];
  let same = 0;
  while (same < old.length && old[same] === now[same]) {
    same += 1;
  }
  return { deleted: old.length - same, added: now.slice(same).join("") };
}

export interface Desktop {
  press(code: number, down: boolean): void;
  write(text: string): void;
  learn(character: Character): void;
}

export class SoftKeys {
  #field: HTMLTextAreaElement;
  #desktop: Desktop;
  #button = document.querySelector<HTMLButtonElement>("button.keyboard")!;
  #bar = document.querySelector<HTMLElement>("#keys")!;
  #written = FILL;
  /** Whether it has covered something since it was opened. */
  #hasCovered = false;
  /** It has come or gone, or covers another part of the window. */
  onChange = (): void => {};

  constructor(field: HTMLTextAreaElement, desktop: Desktop) {
    this.#field = field;
    this.#desktop = desktop;
    this.#button.addEventListener("click", () => (this.isOpen ? this.close() : this.#open()));
    field.addEventListener("blur", () => this.#forget());
    visualViewport?.addEventListener("resize", () => this.#followSize());
    visualViewport?.addEventListener("scroll", () => this.isOpen && this.#followSize());
    // The field keeps the keyboard.
    for (const element of [this.#button, this.#bar]) {
      element.addEventListener("mousedown", (event) => event.preventDefault());
    }
    for (const key of this.#bar.querySelectorAll<HTMLButtonElement>("button")) {
      this.#setUp(key);
    }
  }

  get isOpen(): boolean {
    return !this.#bar.hidden;
  }

  /** Whether someone uses their fingers, and could need it. */
  set isOffered(isOffered: boolean) {
    this.#button.hidden = !isOffered;
    if (!isOffered && this.isOpen) {
      this.close();
    }
  }

  /** Whether something is one of its keys. */
  has(target: EventTarget | null): boolean {
    return target instanceof Node && this.#bar.contains(target);
  }

  /** The lowest part of the window that it leaves free. */
  get edge(): number {
    return this.isOpen ? this.#bar.getBoundingClientRect().top : innerHeight;
  }

  /** Whether the next finger is the right mouse button. */
  takeRightClick(): boolean {
    const [key] = this.#latched(".right");
    key?.setAttribute("aria-pressed", "false");
    return key !== undefined;
  }

  /** Someone has written into the field. */
  take(isComposing: boolean): void {
    const { deleted, added } = change(this.#written, this.#field.value);
    this.#written = this.#field.value;
    for (let i = 0; i < deleted; i++) {
      this.#tap(KEYS.Backspace!);
    }
    for (const line of added.split(/(\n)/)) {
      if (line === "\n") {
        this.#tap(KEYS.Enter!);
      } else if (line !== "") {
        this.#write(line);
      }
    }
    // An input method would lose what it is about to change.
    if (!isComposing && (this.#written.length < FILL.length || this.#written.length > LONG)) {
      this.#startOver();
    }
  }

  close(): void {
    // This also forgets everything.
    this.#field.blur();
    this.#field.focus();
  }

  #open(): void {
    // Browsers only look at this when the field gets the keyboard.
    this.#field.blur();
    this.#field.inputMode = "text";
    this.#hasCovered = false;
    this.#bar.hidden = false;
    this.#button.ariaPressed = "true";
    this.#startOver();
    this.#field.focus();
    this.#followSize();
  }

  #forget(): void {
    if (this.isOpen) {
      this.#bar.hidden = true;
      this.#button.ariaPressed = "false";
      this.#latched("").forEach((key) => (key.ariaPressed = "false"));
      this.#field.inputMode = "none";
      this.#field.value = "";
      this.onChange();
    }
  }

  #startOver(): void {
    this.#field.value = this.#written = FILL;
    this.#field.setSelectionRange(FILL.length, FILL.length);
  }

  /** The browser only says how much of the window is free. */
  #followSize(): void {
    if (!this.isOpen || !visualViewport) {
      return;
    }
    const { height, offsetTop } = visualViewport;
    const isCovered = innerHeight - height > LEAST;
    if (this.#hasCovered && !isCovered) {
      // Someone has closed it in another way.
      this.close();
      return;
    }
    this.#hasCovered ||= isCovered;
    this.#bar.style.top = `${offsetTop + height - this.#bar.offsetHeight}px`;
    this.onChange();
  }

  /** Those that count for whatever comes next. */
  #latched(which: string): HTMLButtonElement[] {
    return [...this.#bar.querySelectorAll<HTMLButtonElement>(`${which}[aria-pressed="true"]`)];
  }

  #setUp(key: HTMLButtonElement): void {
    if (key.ariaPressed !== null) {
      key.addEventListener("click", () => {
        key.ariaPressed = String(key.ariaPressed !== "true");
      });
      return;
    }
    const code = KEYS[key.value]!;
    let end: (() => void) | undefined;
    key.addEventListener("pointerdown", ({ pointerId }) => {
      key.setPointerCapture(pointerId);
      const letGo = this.#holdLatched();
      this.#desktop.press(code, true);
      end = () => {
        this.#desktop.press(code, false);
        letGo();
        end = undefined;
      };
    });
    for (const name of ["pointerup", "pointercancel"]) {
      key.addEventListener(name, () => end?.());
    }
  }

  /** Holds Control and Alt if they count now. Returns how to let go of them. */
  #holdLatched(): () => void {
    const keys = this.#latched("[value]");
    const codes = keys.map(({ value }) => KEYS[value]!);
    codes.forEach((code) => this.#desktop.press(code, true));
    return () => {
      codes.forEach((code) => this.#desktop.press(code, false));
      keys.forEach((key) => (key.ariaPressed = "false"));
    };
  }

  #tap(code: number): void {
    const letGo = this.#holdLatched();
    this.#desktop.press(code, true);
    this.#desktop.press(code, false);
    letGo();
  }

  #write(text: string): void {
    const [first, ...rest] = text.toLowerCase();
    const code = first === undefined ? undefined : place(first);
    // One with Control or Alt is a shortcut, and those go by keys.
    if (code !== undefined && rest.length === 0 && this.#latched("[value]").length > 0) {
      this.#desktop.learn({ code, level: 0, character: first!.codePointAt(0)! });
      this.#tap(code);
    } else {
      this.#desktop.write(text);
    }
  }
}

function place(character: string): number | undefined {
  const name = /[a-z]/.test(character)
    ? `Key${character.toUpperCase()}`
    : /[0-9]/.test(character)
      ? `Digit${character}`
      : PLACES.get(character);
  return name === undefined ? undefined : KEYS[name];
}
