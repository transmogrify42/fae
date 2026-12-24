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

export class Clipboard {
  /** The text that both sides have. */
  #known = "";
  /** What the browser hasn't taken yet. */
  #waiting: Blob[] | undefined;

  /** Something was copied in the desktop. */
  async copied(things: Blob[]): Promise<void> {
    this.#waiting = things;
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
    // Whether both sides have it already would take too long to find out.
    return image ? [image] : [];
  }
}
