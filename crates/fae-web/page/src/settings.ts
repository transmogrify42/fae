// The window with everything that this person can set. What they choose stays in the browser.

import type { Input, Quality, Recording } from "./between.ts";
import * as dialog from "./dialog.ts";
import { describe } from "./quality.ts";
import { period } from "./recordings.ts";
import { CAN_PLAY } from "./sound.ts";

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

/** In minutes. */
const DAY = 1440;

/** Where the browser keeps what this person has chosen. */
const KEPT = {
  resolution: "resolution",
  sharp: "sharp",
  limit: "limit",
  less: "less data",
  muted: "muted",
};

function keep(name: string, isTrue: boolean): void {
  if (isTrue) {
    localStorage.setItem(name, "yes");
  } else {
    localStorage.removeItem(name);
  }
}

export class Settings {
  #window = document.querySelector<HTMLDialogElement>("#settings")!;
  /** In the order of `describe`. */
  #quality = [...this.#window.querySelectorAll("#quality strong, #quality dd")];
  #resolution = this.#find<HTMLSelectElement>("resolution");
  #sharp = this.#find<HTMLInputElement>("sharp");
  #limit = this.#find<HTMLSelectElement>("limit");
  #less = this.#find<HTMLInputElement>("less");
  #sound = this.#find<HTMLInputElement>("sound");
  #full = this.#find<HTMLInputElement>("full");
  #record = this.#find<HTMLInputElement>("record");
  #remember = this.#find<HTMLSelectElement>("remember");
  /** For another time than those in the list. */
  #days = this.#find<HTMLInputElement>("days");
  #remembers = 0;
  #tell: (input: Input) => void;
  #looking: number | undefined;
  #canResize = false;
  isFullColor = true;
  /** The desktop needs another size. */
  onResize = (): void => {};
  onFullScreen = (): void => {};
  /** The person wants a code for another device. */
  onCode = (): void => {};
  /** Whether the person hears the desktop. */
  onSound = (_isWanted: boolean): void => {};
  /** The person wants to see the recordings. */
  onRecordings = (): void => {};
  /** The person wants to change what happens with what they copy. */
  onClipboard = (): void => {};
  onClose = (): void => {};

  constructor(fullScreenKeys: string, tell: (input: Input) => void) {
    this.#tell = tell;
    this.#resolution.append(
      ...SIZES.map(([width, height]) => new Option(`${width} × ${height}`, `${width} ${height}`)),
    );
    this.#window.querySelector("#full-keys")!.textContent = fullScreenKeys;
    // Not in Safari on an iPhone.
    this.#full.closest("label")!.hidden = !document.fullscreenEnabled;
    this.#resolution.value = localStorage.getItem(KEPT.resolution) ?? "";
    this.#limit.value = localStorage.getItem(KEPT.limit) ?? "0";
    // An older page can have kept something that isn't there anymore.
    for (const list of [this.#resolution, this.#limit]) {
      list.selectedIndex = Math.max(0, list.selectedIndex);
    }
    this.#sharp.checked = localStorage.getItem(KEPT.sharp) !== null;
    this.#less.checked = localStorage.getItem(KEPT.less) !== null;

    this.#sound.checked = localStorage.getItem(KEPT.muted) === null;

    this.#resolution.addEventListener("change", () => {
      localStorage.setItem(KEPT.resolution, this.#resolution.value);
      this.#showSharp();
      this.onResize();
    });
    this.#sharp.addEventListener("change", () => {
      keep(KEPT.sharp, this.#sharp.checked);
      this.onResize();
    });
    this.#limit.addEventListener("change", () => {
      localStorage.setItem(KEPT.limit, this.#limit.value);
      this.#sayLimits();
    });
    this.#less.addEventListener("change", () => {
      keep(KEPT.less, this.#less.checked);
      this.#sayLimits();
    });
    this.#sound.addEventListener("change", () => {
      keep(KEPT.muted, !this.#sound.checked);
      this.onSound(this.#sound.checked);
    });
    this.#window.querySelector("#other-devices button")!.addEventListener("click", () => {
      this.close();
      this.onCode();
    });
    this.#record.addEventListener("change", () => {
      this.#tell({ does: "record", isOn: this.#record.checked });
    });
    this.#remember.addEventListener("change", () => {
      const isOther = this.#remember.value === "other";
      this.#days.closest("label")!.hidden = !isOther;
      if (isOther) {
        this.#days.value = "";
        this.#days.focus();
      } else {
        this.#tell({ does: "remember", minutes: Number(this.#remember.value) });
      }
    });
    this.#days.addEventListener("change", () => {
      if (this.#days.value !== "" && this.#days.checkValidity()) {
        this.#days.closest("label")!.hidden = true;
        this.#tell({ does: "remember", minutes: Number(this.#days.value) * DAY });
      }
    });
    // Without a number, it stays as it was.
    this.#days.addEventListener("blur", () => {
      if (!this.#days.checkValidity() || this.#days.value === "") {
        this.#days.closest("label")!.hidden = true;
        this.#remember.value = String(this.#remembers);
      }
    });
    this.#window.querySelector("#to-clipboard button")!.addEventListener("click", () => {
      this.close();
      this.onClipboard();
    });
    this.#window.querySelector(".to-recordings button")!.addEventListener("click", () => {
      this.close();
      this.onRecordings();
    });
    this.#full.addEventListener("change", () => this.onFullScreen());
    document.addEventListener("fullscreenchange", () => this.#showFullScreen());
    dialog.setUp(this.#window, () => {
      clearInterval(this.#looking);
      this.onClose();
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

  /** How many pixels the desktop gets for one of the page. Everything in it is small with more than
   * one, until its own scaling makes it larger. */
  get density(): number {
    return this.#sharp.checked ? devicePixelRatio : 1;
  }

  /** Not everyone may change the desktop's size. */
  set canResize(can: boolean) {
    this.#canResize = can;
    this.#window.querySelector<HTMLElement>("#resolutions")!.hidden = !can;
    this.#showSharp();
  }

  #showSharp(): void {
    const row = this.#window.querySelector<HTMLElement>("#sharp")!;
    row.hidden = !this.#canResize || this.size !== undefined || devicePixelRatio <= 1;
    const percent = Math.round(devicePixelRatio * 100);
    row.querySelector("small")!.textContent =
      `Uses every pixel of your screen. Some desktops then need ${percent}% scaling`;
  }

  /** Whether the desktop is recorded now, and who may change that. */
  set recording({ by, remembers, mayRecord, mayWatch, mostRemembered }: Recording) {
    const section = this.#window.querySelector<HTMLElement>("#recording")!;
    section.hidden = !mayRecord && !mayWatch;
    for (const input of [this.#record, this.#remember]) {
      input.closest("label")!.hidden = !mayRecord;
    }
    section.querySelector<HTMLElement>(".to-recordings")!.hidden = !mayWatch;
    this.#record.checked = by !== "";
    this.#remembers = remembers;
    this.#remember.querySelector(".own")?.remove();
    for (const option of this.#remember.options) {
      option.hidden = Number(option.value) > mostRemembered;
    }
    this.#days.max = String(Math.floor(mostRemembered / DAY));
    if (![...this.#remember.options].some(({ value }) => value === String(remembers))) {
      const own = new Option(period(remembers), String(remembers));
      own.className = "own";
      this.#remember.add(own, this.#remember.options.length - 1);
    }
    // Someone may be typing another number.
    if (this.#days.closest("label")!.hidden) {
      this.#remember.value = String(remembers);
    }
  }

  /** Only the owner can go on with another device. */
  set isOwner(isOwner: boolean) {
    this.#window.querySelector<HTMLElement>("#other-devices")!.hidden = !isOwner;
  }

  /** Policies can say no, and old browsers can't do it. */
  set mayListen(may: boolean) {
    this.#window.querySelector<HTMLElement>("#sound")!.hidden = !(may && CAN_PLAY);
    this.onSound(may && CAN_PLAY && this.#sound.checked);
  }

  open(): void {
    this.#showFullScreen();
    // The window can be on another monitor now.
    this.#showSharp();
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
