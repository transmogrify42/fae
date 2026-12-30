// Text and images to and from the desktop's clipboard, as far as browsers allow. A page can't see
// that someone has copied something elsewhere, so it looks when they paste.

/** Whether these keys paste in most programs. */
export function isPaste(event: KeyboardEvent): boolean {
  const letter = event.key.toLowerCase();
  return (
    ((event.ctrlKey || event.metaKey) && !event.altKey && letter === "v") ||
    (event.shiftKey && !event.ctrlKey && event.key === "Insert")
  );
}

/** Enough of a picture to tell it from another one. Browsers write their own file for the same picture. */
async function sketch(picture: Blob): Promise<string> {
  const bitmap = await createImageBitmap(picture);
  const context = new OffscreenCanvas(64, 64).getContext("2d")!;
  context.drawImage(bitmap, 0, 0, 64, 64);
  return `${bitmap.width} ${bitmap.height} ${context.getImageData(0, 0, 64, 64).data}`;
}

async function isSame(one: Blob, other: Blob): Promise<boolean> {
  return (await sketch(one)) === (await sketch(other));
}

export class Clipboard {
  /** The text that both sides have. */
  #known = "";
  /** The picture that both sides have. */
  #picture: Blob | undefined;
  /** What the browser hasn't taken yet. */
  #waiting: Blob[] | undefined;

  /** Something was copied in the desktop. */
  async copied(things: Blob[]): Promise<void> {
    this.#waiting = things;
    this.#picture = things.find(({ type }) => type === "image/png");
    const text = things.find(({ type }) => type === "text/plain");
    this.#known = (await text?.text()) ?? "";
    await this.write();
  }

  /** Some browsers only take it right after a click or a key, so this is worth trying then. */
  async write(): Promise<void> {
    const things = this.#waiting;
    if (things === undefined) {
      return;
    }
    try {
      const byType = things.map((thing) => [thing.type, thing] as const);
      await navigator.clipboard.write([new ClipboardItem(Object.fromEntries(byType))]);
      if (this.#waiting === things) {
        this.#waiting = undefined;
      }
    } catch {
      // It stays for the next time.
    }
  }

  /**
   * What is on this computer's clipboard, for the history. Only browsers that ask for permission once can
   * say that. The others show a button each time, or nothing.
   */
  async look(): Promise<Blob[]> {
    // While something waits, what the desktop has is newer.
    if (this.#waiting !== undefined) {
      return [];
    }
    try {
      const { state } = await navigator.permissions.query({ name: "clipboard-read" as PermissionName });
      const items = state === "denied" ? [] : await navigator.clipboard.read();
      const types = ["text/plain", "text/html", "image/png"];
      const things = types.flatMap((type) => {
        const item = items.find((item) => item.types.includes(type));
        return item ? [item.getType(type)] : [];
      });
      const found = (await Promise.all(things)).filter(({ size }) => size > 0);
      const [first] = found;
      // The history has this one already, but can't tell.
      const isKnown = first?.type === "image/png" && this.#picture && (await isSame(first, this.#picture));
      return isKnown ? [] : found;
    } catch {
      return [];
    }
  }

  /** Returns what the desktop needs to hear of before it pastes. */
  pasted({ clipboardData: data }: ClipboardEvent): Blob[] {
    // While something waits, what the desktop has is newer.
    if (!data || this.#waiting !== undefined) {
      return [];
    }
    const text = data.getData("text/plain");
    if (text !== "") {
      const isNew = text !== this.#known;
      this.#known = text;
      const all = ["text/plain", "text/html"].map((type) => new Blob([data.getData(type)], { type }));
      return isNew ? all.filter(({ size }) => size > 0) : [];
    }
    const image = [...data.files].find(({ type }) => type === "image/png");
    this.#known = "";
    this.#picture = image;
    // Whether both sides have it already would take too long to find out.
    return image ? [image] : [];
  }
}
