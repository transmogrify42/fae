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

/** How many answers the graph shows. */
const MINUTE = 60;

/** How many lines there are to try the scroll speed. */
const LINES = 60;

/** In minutes. */
const DAY = 1440;

/** Where the browser keeps what this person has chosen. */
const KEPT = {
  resolution: "resolution",
  sharp: "sharp",
  limit: "limit",
  ideal: "video bitrate",
  most: "highest video bitrate",
  less: "less data",
  muted: "muted",
  scrolling: "scroll speed",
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
  #tabs = [...this.#window.querySelectorAll<HTMLButtonElement>("[role=tab]")];
  /** In the order of `describe`. */
  #quality = [...this.#window.querySelectorAll("#quality dd")];
  /** In milliseconds, the oldest first. */
  #delays: number[] = [];
  #scrolling = this.#find<HTMLInputElement>("scrolling");
  #resolution = this.#find<HTMLSelectElement>("resolution");
  #sharp = this.#find<HTMLInputElement>("sharp");
  #limit = this.#find<HTMLSelectElement>("limit");
  /** For video, the usual bitrate and the highest. */
  #ideal = this.#find<HTMLSelectElement>("video-ideal");
  #most = this.#find<HTMLSelectElement>("video-most");
  #less = this.#find<HTMLInputElement>("less");
  #sound = this.#find<HTMLInputElement>("sound");
  #ways = [...this.#window.querySelectorAll<HTMLInputElement>("[name=way]")];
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
  onClose = (): void => {};

  constructor(fullScreenKeys: string, tell: (input: Input) => void) {
    this.#tell = tell;
    this.#resolution.append(
      ...SIZES.map(([width, height]) => new Option(`${width} × ${height}`, `${width} ${height}`)),
    );
    this.#window.querySelector("#full-keys")!.textContent = fullScreenKeys;
    // Not in Safari on an iPhone.
    this.#window.querySelector<HTMLElement>(".ways")!.hidden = !document.fullscreenEnabled;
    this.#setUpPages();
    this.#setUpScrolling();
    this.#resolution.value = localStorage.getItem(KEPT.resolution) ?? "";
    this.#limit.value = localStorage.getItem(KEPT.limit) ?? "0";
    this.#ideal.value = localStorage.getItem(KEPT.ideal) ?? "0";
    this.#most.value = localStorage.getItem(KEPT.most) ?? "0";
    // An older page can have kept something that isn't there anymore.
    for (const list of [this.#resolution, this.#limit, this.#ideal, this.#most]) {
      list.selectedIndex = Math.max(0, list.selectedIndex);
    }
    this.#fitMost();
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
    for (const list of [this.#ideal, this.#most]) {
      list.addEventListener("change", () => {
        this.#fitMost();
        localStorage.setItem(KEPT.ideal, this.#ideal.value);
        localStorage.setItem(KEPT.most, this.#most.value);
        this.#sayVideo();
      });
    }
    this.#less.addEventListener("change", () => {
      keep(KEPT.less, this.#less.checked);
      this.#sayLimits();
    });
    this.#sound.addEventListener("change", () => {
      keep(KEPT.muted, !this.#sound.checked);
      this.onSound(this.#sound.checked);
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
    this.#window.querySelector(".to-recordings button")!.addEventListener("click", () => {
      this.close();
      this.onRecordings();
    });
    for (const way of this.#ways) {
      way.addEventListener("change", () => this.onFullScreen());
    }
    document.addEventListener("fullscreenchange", () => this.#showFullScreen());
    dialog.setUp(this.#window, () => {
      clearInterval(this.#looking);
      this.onClose();
    });
  }

  #find<Kind extends HTMLElement>(name: string): Kind {
    return this.#window.querySelector<Kind>(`[name="${name}"]`)!;
  }

  #setUpPages(): void {
    for (const tab of this.#tabs) {
      tab.addEventListener("click", () => this.#turnTo(tab));
      tab.addEventListener("keydown", ({ key }) => {
        const by = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[key];
        if (by !== undefined) {
          const there = this.#tabs.filter(({ hidden }) => !hidden);
          const next = there.at((there.indexOf(tab) + by) % there.length)!;
          this.#turnTo(next);
          next.focus();
        }
      });
    }
  }

  #turnTo(chosen: HTMLButtonElement): void {
    for (const tab of this.#tabs) {
      const isChosen = tab === chosen;
      tab.ariaSelected = String(isChosen);
      tab.tabIndex = isChosen ? 0 : -1;
      this.#window.querySelector<HTMLElement>(`#page-${tab.value}`)!.hidden = !isChosen;
    }
    this.#window.querySelector("#settings-title")!.textContent = chosen.textContent;
    chosen.scrollIntoView({ block: "nearest", inline: "center" });
    if (chosen.value === "another") {
      this.onCode();
    }
  }

  /** Not every page is of use in every desktop. */
  #has(page: string, isThere: boolean): void {
    const tab = this.#tabs.find(({ value }) => value === page)!;
    tab.hidden = !isThere;
    if (!isThere && tab.ariaSelected === "true") {
      this.#turnTo(this.#tabs.find(({ hidden }) => !hidden)!);
    }
  }

  #setUpScrolling(): void {
    this.#scrolling.value = localStorage.getItem(KEPT.scrolling) ?? "0";
    const says = this.#window.querySelector("output")!;
    const say = (): void => {
      const speed = this.scrollSpeed;
      says.textContent = speed === 1 ? "Normal" : `${speed.toFixed(speed < 1 ? 2 : 1)} times normal`;
    };
    say();
    this.#scrolling.addEventListener("input", () => {
      localStorage.setItem(KEPT.scrolling, this.#scrolling.value);
      say();
    });
    const list = this.#window.querySelector<HTMLElement>(".try")!;
    for (let line = 1; line <= LINES; line++) {
      const row = document.createElement("div");
      row.textContent = `Line ${line}`;
      list.append(row);
    }
    // As fast as the desktop would.
    list.addEventListener(
      "wheel",
      (event) => {
        event.preventDefault();
        const { wheelDeltaY } = event as unknown as Record<string, number>;
        list.scrollTop -= ((wheelDeltaY ?? 0) / 3) * this.scrollSpeed;
      },
      { passive: false },
    );
  }

  /** From a quarter to four times as fast as this computer scrolls. */
  get scrollSpeed(): number {
    return 2 ** (Number(this.#scrolling.value) / 50);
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
    this.#has("display", can || document.fullscreenEnabled);
    this.#showSharp();
  }

  #showSharp(): void {
    const row = this.#window.querySelector<HTMLElement>("#sharp")!;
    row.hidden = !this.#canResize || this.size !== undefined || devicePixelRatio <= 1;
  }

  /** Whether the desktop is recorded now, and who may change that. */
  set recording({ by, remembers, mayRecord, mayWatch, mostRemembered }: Recording) {
    this.#has("recording", mayRecord || mayWatch);
    this.#window.querySelector("#tab-recording")!.classList.toggle("on", by !== "");
    for (const input of [this.#record, this.#remember]) {
      input.closest("label")!.hidden = !mayRecord;
    }
    this.#window.querySelector<HTMLElement>(".to-recordings")!.hidden = !mayWatch;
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
    this.#has("another", isOwner);
  }

  /** Whether there is a history of what this person copies. */
  set hasClipboard(has: boolean) {
    this.#has("clipboard", has);
  }

  /** Policies can say no, and old browsers can't do it. */
  set mayListen(may: boolean) {
    this.#has("sound", may && CAN_PLAY);
    this.onSound(may && CAN_PLAY && this.#sound.checked);
  }

  open(): void {
    this.#showFullScreen();
    // The window can be on another monitor now.
    this.#showSharp();
    this.#tell({ does: "ask for quality" });
    this.#looking = setInterval(() => this.#tell({ does: "ask for quality" }), LOOK);
    this.#delays = [];
    // Phones have none, but someone can connect one.
    const isTouched = matchMedia("(any-pointer: coarse)").matches;
    this.#has("mouse", !isTouched || matchMedia("(any-pointer: fine)").matches);
    this.#window.showModal();
    const there = this.#tabs.filter(({ hidden }) => !hidden);
    const last = there.find(({ ariaSelected, value }) => ariaSelected === "true" && value !== "another");
    this.#turnTo(last ?? there[0]!);
  }

  close(): void {
    this.#window.close();
  }

  /** The desktop knows nothing about this person yet. */
  sayAll(): void {
    if (this.#limit.value !== "0" || this.#less.checked) {
      this.#sayLimits();
    }
    if (this.#ideal.value !== "0" || this.#most.value !== "0") {
      this.#sayVideo();
    }
  }

  /** The highest bitrate can't be lower than the usual one. */
  #fitMost(): void {
    for (const option of this.#most.options) {
      option.hidden = option.value !== "0" && Number(option.value) < Number(this.#ideal.value);
    }
    if (this.#most.selectedOptions[0]?.hidden === true) {
      this.#most.value = "0";
    }
  }

  #sayVideo(): void {
    this.#tell({ does: "video", ideal: Number(this.#ideal.value), most: Number(this.#most.value) });
  }

  #sayLimits(): void {
    this.#tell({ does: "limit", rate: Number(this.#limit.value) });
    this.#tell({ does: "use less data", isOn: this.#less.checked });
  }

  #showFullScreen(): void {
    const now = document.fullscreenElement === null ? "window" : "full";
    for (const way of this.#ways) {
      way.checked = way.value === now;
    }
  }

  show(quality: Quality): void {
    const parts = describe(quality, this.#less.checked, this.isFullColor);
    this.#quality.forEach((part, index) => (part.textContent = parts[index]!));
    this.#delays = [...this.#delays, quality.delay].slice(-MINUTE);
    this.#window.querySelector("#quality strong")!.textContent = `${Math.round(quality.delay)} ms`;
    // The newest is on the right.
    const top = Math.max(50, ...this.#delays) * 1.08;
    const start = MINUTE - this.#delays.length;
    const points = this.#delays.map((delay, index) => `${start + index},${100 - (delay / top) * 100}`);
    this.#window.querySelector("polyline")!.setAttribute("points", points.join(" "));
  }
}
