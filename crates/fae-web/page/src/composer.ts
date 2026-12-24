// Where people write in the chat: the text, an image, and which message it answers or changes.

import type { Input, Said } from "./between.ts";
import { plain } from "./markdown.ts";

/** The desktop takes no larger images. */
const LARGEST = 1 << 20;

/** Larger ones than this only show smaller anyway. */
const WIDEST = 2560;

/** How often the others hear that this person is still writing. */
const TYPING = 3000;

/** What someone may be about to mention: everything after the last @ that begins a word. */
export function started(before: string): string | undefined {
  return /(?:^|[\s(])@([^@\n]{0,40})$/u.exec(before)?.[1];
}

/** What it sends. The chat knows where to. */
type Written =
  | Omit<Extract<Input, { does: "say" }>, "room">
  | Omit<Extract<Input, { does: "type in the chat" }>, "room">;

export class Composer {
  #field: HTMLTextAreaElement;
  #about: HTMLElement;
  #names: HTMLElement;
  #tell: (input: Written) => void;
  #image: Blob | undefined;
  #address: string | undefined;
  #replyTo: Said | undefined;
  #changes: Said | undefined;
  #toldAt = 0;
  /** Whom someone can mention. */
  names = (): string[] => [];
  /** The last message of this person, to change it. */
  last = (): Said | undefined => undefined;
  onProblem = (_text: string): void => {};

  constructor(footer: HTMLElement, tell: (input: Written) => void) {
    this.#field = footer.querySelector("textarea")!;
    this.#about = footer.querySelector("#about")!;
    this.#names = footer.querySelector("#names")!;
    this.#tell = tell;
    this.#field.addEventListener("keydown", (event) => this.#press(event));
    this.#field.addEventListener("input", () => {
      this.#offerNames();
      if (Date.now() - this.#toldAt > TYPING && this.#field.value.trim() !== "") {
        this.#toldAt = Date.now();
        tell({ does: "type in the chat" });
      }
    });
    this.#field.addEventListener("blur", () => this.#names.replaceChildren());
    footer.querySelector(".send")!.addEventListener("click", () => void this.#send());
    const file = footer.querySelector<HTMLInputElement>("[type=file]")!;
    footer.querySelector(".attach")!.addEventListener("click", () => file.click());
    file.addEventListener("change", () => {
      void this.#take(file.files?.[0]);
      file.value = "";
    });
    this.#field.addEventListener("paste", (event) => {
      const [image] = [...(event.clipboardData?.files ?? [])];
      if (image) {
        event.preventDefault();
        void this.#take(image);
      }
    });
  }

  focus(): void {
    this.#field.focus();
  }

  get draft(): string {
    return this.#changes ? "" : this.#field.value;
  }

  set draft(text: string) {
    this.#field.value = text;
  }

  /** From the chat, where someone has dropped it. */
  drop(event: DragEvent): void {
    void this.#take(event.dataTransfer?.files[0]);
  }

  reply(said: Said): void {
    this.#changes = undefined;
    this.#replyTo = said;
    this.#show();
  }

  change(said: Said): void {
    this.#replyTo = undefined;
    this.#changes = said;
    this.#field.value = said.text;
    this.#show();
  }

  clear(): void {
    this.#field.value = "";
    this.#stop();
  }

  #stop(): void {
    this.#replyTo = this.#changes = undefined;
    this.#setImage(undefined);
    this.#show();
  }

  #press(event: KeyboardEvent): void {
    if (event.isComposing) {
      return;
    }
    const { key } = event;
    const offered = [...this.#names.children];
    if (offered.length > 0) {
      const at = offered.findIndex((one) => one.ariaSelected === "true");
      if (key === "ArrowDown" || key === "ArrowUp") {
        const next = (at + (key === "ArrowDown" ? 1 : -1) + offered.length) % offered.length;
        offered.forEach((one, i) => (one.ariaSelected = String(i === next)));
        event.preventDefault();
        return;
      }
      if (key === "Enter" || key === "Tab") {
        this.#mention(offered[at]!.textContent!);
        event.preventDefault();
        return;
      }
      if (key === "Escape") {
        this.#names.replaceChildren();
        event.stopPropagation();
        return;
      }
    }
    if (key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      void this.#send();
    } else if (key === "Escape" && (this.#replyTo || this.#changes || this.#image)) {
      event.stopPropagation();
      if (this.#changes) {
        this.#field.value = "";
      }
      this.#stop();
    } else if (key === "ArrowUp" && this.#field.value === "") {
      const last = this.last();
      if (last) {
        event.preventDefault();
        this.change(last);
      }
    }
  }

  async #send(): Promise<void> {
    const text = this.#field.value.trim();
    const image = this.#image;
    if (text !== "" || image) {
      const replyTo = this.#replyTo?.number ?? 0n;
      const changes = this.#changes?.number ?? 0n;
      this.clear();
      const bytes = new Uint8Array((await image?.arrayBuffer()) ?? new ArrayBuffer());
      this.#tell({ does: "say", text, replyTo, changes, image: bytes });
    }
    this.#toldAt = 0;
    this.focus();
  }

  #offerNames(): void {
    const { value, selectionStart } = this.#field;
    const wanted = started(value.slice(0, selectionStart))?.toLocaleLowerCase();
    const fits = this.names().filter((name) => {
      return wanted !== undefined && name.toLocaleLowerCase().startsWith(wanted);
    });
    this.#names.replaceChildren(
      ...fits.slice(0, 5).map((name, i) => {
        const row = document.createElement("li");
        row.role = "option";
        row.ariaSelected = String(i === 0);
        row.textContent = name;
        // The field keeps the keyboard.
        row.addEventListener("pointerdown", (event) => {
          event.preventDefault();
          this.#mention(name);
        });
        return row;
      }),
    );
  }

  #mention(name: string): void {
    const { value, selectionStart } = this.#field;
    const start = selectionStart - started(value.slice(0, selectionStart))!.length;
    this.#field.setRangeText(`${name} `, start, selectionStart, "end");
    this.#names.replaceChildren();
  }

  /** Shows what the next message is about. */
  #show(): void {
    const about = this.#replyTo ?? this.#changes;
    const text = document.createElement("p");
    if (this.#replyTo) {
      const name = document.createElement("strong");
      name.textContent = this.#replyTo.isYou ? "You" : this.#replyTo.name;
      text.append(name, " ", plain(this.#replyTo.text) || "Image");
    } else if (this.#changes) {
      text.textContent = "Editing your message";
    } else if (this.#address) {
      const image = document.createElement("img");
      image.src = this.#address;
      image.alt = "Your image";
      text.append(image);
    }
    this.#about.hidden = !about && !this.#address;
    const stop = document.createElement("button");
    stop.type = "button";
    stop.className = "close";
    stop.title = stop.ariaLabel = about ? "Cancel" : "Remove image";
    stop.onclick = () => {
      if (this.#changes) {
        this.#field.value = "";
      }
      this.#stop();
      this.focus();
    };
    this.#about.replaceChildren(text, stop);
    if (about) {
      this.focus();
    }
  }

  async #take(file: File | undefined): Promise<void> {
    if (!file) {
      return;
    }
    const image = await shrink(file).catch(() => undefined);
    if (!image) {
      this.onProblem("Only images work in the chat so far");
      return;
    }
    this.#changes = undefined;
    this.#setImage(image);
    this.#show();
    this.focus();
  }

  #setImage(image: Blob | undefined): void {
    if (this.#address) {
      URL.revokeObjectURL(this.#address);
    }
    this.#image = image;
    this.#address = image && URL.createObjectURL(image);
  }
}

/** Makes an image as small as the desktop wants it. This also leaves out where it was taken. */
async function shrink(file: Blob): Promise<Blob> {
  const image = await createImageBitmap(file);
  let scale = Math.min(1, WIDEST / Math.max(image.width, image.height));
  while (true) {
    const canvas = new OffscreenCanvas(
      Math.max(1, Math.round(image.width * scale)),
      Math.max(1, Math.round(image.height * scale)),
    );
    canvas.getContext("2d")!.drawImage(image, 0, 0, canvas.width, canvas.height);
    // Screenshots stay exact if they are small enough.
    for (const type of ["image/png", "image/webp"]) {
      const result = await canvas.convertToBlob({ type, quality: 0.85 });
      if (result.size <= LARGEST) {
        return result;
      }
    }
    scale *= 0.7;
  }
}
