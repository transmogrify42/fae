// The window with everything that this person can set. What they choose stays in the browser.

import type { Input, Quality } from "./between.ts";
import { describe } from "./quality.ts";

type Size = { width: number; height: number };

/** What most monitors have. */
const SIZES = [
  [1280, 720],
  [1366, 768],
  [1440, 900],
  [1600, 900],
  [1920, 1080],
  [1920, 1200],
  [2560, 1440],
  [2560, 1600],
  [3840, 2160],
];

/** How often to look how the picture arrives, while someone sees it. */
const LOOK = 1000;

/** Where the browser keeps what this person has chosen. */
const KEPT = { resolution: "resolution", limit: "limit", less: "less data" };

export class Settings {
  #window = document.querySelector<HTMLDialogElement>("#settings")!;
  /** In the order of `describe`. */
  #quality = [...this.#window.querySelectorAll("#quality strong, #quality dd")];
  #resolution = this.#find<HTMLSelectElement>("resolution");
  #limit = this.#find<HTMLSelectElement>("limit");
  #less = this.#find<HTMLInputElement>("less");
  #full = this.#find<HTMLInputElement>("full");
  #tell: (input: Input) => void;
  #looking: number | undefined;
  isFullColor = true;
  /** The desktop needs another size. */
  onResize = (): void => {};
  onFullScreen = (): void => {};
  onClose = (): void => {};

  constructor(fullScreenKeys: string, tell: (input: Input) => void) {
    this.#tell = tell;
    this.#resolution.append(
      ...SIZES.map(([width, height]) => new Option(`${width} × ${height}`, `${width} ${height}`)),
    );
    this.#window.querySelector("#full-keys")!.textContent = fullScreenKeys;
    this.#resolution.value = localStorage.getItem(KEPT.resolution) ?? "";
    this.#limit.value = localStorage.getItem(KEPT.limit) ?? "0";
    // An older page can have kept something that isn't there anymore.
    for (const list of [this.#resolution, this.#limit]) {
      list.selectedIndex = Math.max(0, list.selectedIndex);
    }
    this.#less.checked = localStorage.getItem(KEPT.less) !== null;

    this.#resolution.addEventListener("change", () => {
      localStorage.setItem(KEPT.resolution, this.#resolution.value);
      this.onResize();
    });
    this.#limit.addEventListener("change", () => {
      localStorage.setItem(KEPT.limit, this.#limit.value);
      this.#sayLimits();
    });
    this.#less.addEventListener("change", () => {
      if (this.#less.checked) {
        localStorage.setItem(KEPT.less, "yes");
      } else {
        localStorage.removeItem(KEPT.less);
      }
      this.#sayLimits();
    });
    this.#window.querySelector(".close")!.addEventListener("click", () => this.close());
    this.#full.addEventListener("change", () => this.onFullScreen());
    document.addEventListener("fullscreenchange", () => this.#showFullScreen());
    this.#window.addEventListener("close", () => {
      clearInterval(this.#looking);
      this.onClose();
    });
    // Beside the window is the dialog itself, and in it are its parts.
    this.#window.addEventListener("mousedown", (event) => {
      if (event.target === this.#window) {
        this.#window.close();
      }
    });
  }

  #find<Kind extends HTMLElement>(name: string): Kind {
    return this.#window.querySelector<Kind>(`[name="${name}"]`)!;
  }

  get isOpen(): boolean {
    return this.#window.open;
  }

  /** What this person has chosen for the desktop. Without that, it follows the window. */
  get size(): Size | undefined {
    const [width, height] = this.#resolution.value.split(" ").map(Number);
    return width && height ? { width, height } : undefined;
  }

  /** Not everyone may change the desktop's size. */
  set canResize(can: boolean) {
    this.#window.querySelector<HTMLElement>("#resolutions")!.hidden = !can;
  }

  open(): void {
    this.#showFullScreen();
    this.#tell({ does: "ask for quality" });
    this.#looking = setInterval(() => this.#tell({ does: "ask for quality" }), LOOK);
    this.#window.showModal();
  }

  close(): void {
    this.#window.close();
  }

  /** The desktop knows nothing about this person yet. */
  sayAll(): void {
    if (this.#limit.value !== "0" || this.#less.checked) {
      this.#sayLimits();
    }
  }

  #sayLimits(): void {
    this.#tell({ does: "limit", rate: Number(this.#limit.value) });
    this.#tell({ does: "use less data", isOn: this.#less.checked });
  }

  #showFullScreen(): void {
    this.#full.checked = document.fullscreenElement !== null;
  }

  show(quality: Quality): void {
    const parts = describe(quality, this.#less.checked, this.isFullColor);
    this.#quality.forEach((part, index) => (part.textContent = parts[index]!));
  }
}
