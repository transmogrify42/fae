// A field for the text that someone writes over the desktop or on the whiteboard.

import type { Place } from "./between.ts";
import { measure } from "./overlay.ts";
import { fold, LINE } from "./shapes.ts";

/** As in the desktop, which cuts off the rest. */
const LONGEST = 500;

/** How much room a text gets at least, in sizes of its letters. */
const LEAST = 8;

export class Writer {
  #field: HTMLTextAreaElement | undefined;
  /** Ends it with what is there. */
  #finish = (): void => {};
  /** The keyboard has nowhere to go. */
  onClose = (): void => {};

  /** Whether this is where someone writes. */
  has(target: EventTarget | null): boolean {
    return this.#field !== undefined && target === this.#field;
  }

  /** Returns whether there was something. */
  finish(): boolean {
    const hadText = (this.#field?.value.trim() ?? "") !== "";
    this.#finish();
    return hadText;
  }

  /** Asks for a text at a place on something that is this large and covers this area of the
   * window. */
  ask(
    { x, y }: Place,
    { width, height }: { width: number; height: number },
    area: DOMRect,
    size: number,
    done: (at: Place, text: string) => void,
  ): void {
    this.finish();
    const at = {
      x: Math.max(0, Math.min(x, width - LEAST * size)),
      // The mouse points at the middle of the first line.
      y: Math.max(0, Math.min(Math.round(y - (LINE * size) / 2), height - Math.ceil(LINE * size))),
    };
    const scale = area.width / width;
    const room = width - at.x;
    const field = document.createElement("textarea");
    field.className = "note";
    field.ariaLabel = "Text";
    field.title = "Enter to finish, Shift and Enter for a new line";
    field.maxLength = LONGEST;
    field.rows = 1;
    Object.assign(field.style, {
      left: `${area.left + at.x * scale}px`,
      top: `${area.top + at.y * scale}px`,
      maxWidth: `${room * scale}px`,
      fontSize: `${size * scale}px`,
      lineHeight: String(LINE),
    });
    this.#finish = () => {
      this.#finish = () => {};
      this.#field = undefined;
      const text = fold(field.value.trimEnd(), room, (line) => measure(line, size));
      field.remove();
      if (text.trim() !== "") {
        done(at, text);
      }
      this.onClose();
    };
    field.addEventListener("blur", () => this.#field === field && this.#finish());
    field.addEventListener("keydown", (event) => {
      // Once it is gone, these would count for what is behind it.
      event.stopPropagation();
      if (event.isComposing) {
        return;
      }
      if (event.key === "Enter" && !event.shiftKey) {
        event.preventDefault();
        this.#finish();
      } else if (event.key === "Escape") {
        field.value = "";
        this.#finish();
      }
    });
    this.#field = field;
    document.body.append(field);
    field.focus();
  }
}
