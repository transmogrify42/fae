// Text to and from the desktop's clipboard, as far as browsers allow. A page can't see that
// someone has copied something elsewhere, so it asks when they paste.

/** The largest text that the clipboard carries, in bytes. */
const LARGEST = 1 << 20;

/** Whether these keys paste in most programs. */
export function isPaste(event: KeyboardEvent): boolean {
  const letter = event.key.toLowerCase();
  return (
    ((event.ctrlKey || event.metaKey) && !event.altKey && letter === "v") ||
    (event.shiftKey && !event.ctrlKey && event.key === "Insert")
  );
}

export class Clipboard {
  /** What both sides have. */
  #known = "";
  /** What the browser hasn't taken yet. */
  #waiting: string | undefined;

  /** Text was copied in the desktop. */
  async copied(text: string): Promise<void> {
    this.#known = text;
    this.#waiting = text;
    await this.write();
  }

  /** Some browsers only take text right after a click or a key, so this is worth trying then. */
  async write(): Promise<void> {
    const text = this.#waiting;
    if (text === undefined) {
      return;
    }
    try {
      await navigator.clipboard.writeText(text);
      if (this.#waiting === text) {
        this.#waiting = undefined;
      }
    } catch {
      // It stays for the next time.
    }
  }

  /** Returns what the desktop needs to have before it pastes. */
  pasted(event: ClipboardEvent): string | undefined {
    const text = event.clipboardData?.getData("text/plain") ?? "";
    // While something waits, the desktop's text is newer.
    if (text === "" || text === this.#known || this.#waiting !== undefined) {
      return undefined;
    }
    this.#known = text;
    // The desktop says that it is too large. It doesn't need all of it for that.
    return text.slice(0, LARGEST + 1);
  }
}
