// The windows with the recordings, and with one of them while someone watches it.

import type { Busy, Film, Input, Moment, Only, Person, Recorded, Recording, Shown, Stretch, ToWorker, Watched } from "./between.ts";
import { Asking, Talk } from "./asking.ts";
import * as dialog from "./dialog.ts";
import { size } from "./files.ts";
import { Overlay } from "./overlay.ts";
import { ALL, Timeline } from "./timeline.ts";

/** How far before now time travel starts, in milliseconds. */
const BACK = 10_000;

/** How far the arrow keys go. */
const STEP = 5000;

/** How long the controls stay while nobody moves the mouse. */
const REST = 3000;

/** Below this width there is only room for one thing, in pixels. */
const NARROW = 768;

/** How long to wait for the next letter before searching. */
const TYPING = 250;

/** How long it shows where the words are. */
const POINT_OUT = 2500;

/** What a click on something that a search has found does, with what is there to read. */
function found(moment: Moment, time: string, go: () => void, badge?: HTMLElement): HTMLElement {
  const row = document.createElement("li");
  row.innerHTML = '<button type="button"><strong></strong><small></small></button>';
  const button = row.querySelector("button")!;
  const window = [moment.app, moment.title].filter((name) => name !== "");
  button.querySelector("strong")!.textContent = moment.text || moment.title || moment.app;
  const where = moment.text ? window.at(-1) : moment.app;
  button.querySelector("small")!.textContent = where ? `${time}, ${where}` : time;
  badge && button.prepend(badge);
  button.addEventListener("click", go);
  return row;
}

/** How many searches to offer again. */
const LAST = 5;

/** Words that someone has looked for, to look for them again. */
function searched(words: string, go: () => void): HTMLElement {
  const row = document.createElement("li");
  row.innerHTML =
    '<button type="button" class="last"><svg viewBox="0 0 20 20" aria-hidden="true"><path d="M8.750 14a5.250 5.250 0 1 0 0-10.500a5.250 5.250 0 0 0 0 10.500M12.750 12.750l3.750 3.750"/></svg><span></span></button>';
  row.querySelector("span")!.textContent = words;
  row.firstElementChild!.addEventListener("click", go);
  return row;
}

/** Such as 1:02:09. */
export function length(milliseconds: number): string {
  const seconds = Math.floor(milliseconds / 1000);
  const two = (number: number): string => String(number).padStart(2, "0");
  const [hours, minutes] = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60];
  return hours > 0
    ? `${hours}:${two(minutes)}:${two(seconds % 60)}`
    : `${minutes}:${two(seconds % 60)}`;
}

/** It means that nothing expires. */
const FOREVER = 0xffff_ffff;

/** Such as "4 hours", after "the last". */
export function period(minutes: number): string {
  const names: [number, string][] = [[525600, "year"], [43200, "month"], [10080, "week"], [1440, "day"], [60, "hour"]];
  const name = names.find(([length]) => length === minutes)?.[1];
  if (name) {
    return name;
  }
  return minutes % 1440 === 0 ? `${minutes / 1440} days` : `${Math.round(minutes / 6) / 10} hours`;
}

/** Such as "1 hour 5 minutes". */
function lasted(milliseconds: number): string {
  const seconds = Math.max(1, Math.floor(milliseconds / 1000));
  const count = (number: number, name: string): string => `${number} ${name}${number === 1 ? "" : "s"}`;
  const [hours, minutes] = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60];
  if (hours === 0) {
    return minutes === 0 ? count(seconds, "second") : count(minutes, "minute");
  }
  return minutes === 0 ? count(hours, "hour") : `${count(hours, "hour")} ${count(minutes, "minute")}`;
}

/** When something was, such as "Today at 14:05". */
function when(seconds: number): string {
  const date = new Date(seconds * 1000);
  const time = date.toLocaleTimeString(undefined, { timeStyle: "short" });
  const isToday = date.toDateString() === new Date().toDateString();
  return `${isToday ? "Today" : date.toLocaleDateString(undefined, { dateStyle: "medium" })} at ${time}`;
}

/** Such as "work 2026-12-26 09.12.mp4". Not every system allows more than that in a name. */
export function nameOf(title: string, date: Date): string {
  const [day, time] = clock(date).slice(0, 16).split("T") as [string, string];
  // Such as ":32", for one without a name.
  const safe = title.replace(/^:/, "Desktop ").replace(/[\p{Cc}\\/:*?"<>|]/gu, "_");
  return `${safe} ${day} ${time.replace(":", ".")}.mp4`;
}

/** Such as 2026-12-26T09:12:00+01:00. */
export function clock(date: Date): string {
  const minutes = -date.getTimezoneOffset();
  const local = new Date(date.getTime() + minutes * 60_000).toISOString().slice(0, 19);
  const two = (number: number): string => String(Math.floor(number)).padStart(2, "0");
  const ahead = Math.abs(minutes);
  return `${local}${minutes < 0 ? "-" : "+"}${two(ahead / 60)}:${two(ahead % 60)}`;
}

export class Recordings {
  #list = document.querySelector<HTMLDialogElement>("#recordings")!;
  #player: Player;
  #exporting: Exporting;
  #canExport = false;
  #tell: (input: Input) => void;
  #recorded = document.querySelector<HTMLButtonElement>(".device.recorded")!;
  #past = document.querySelector<HTMLButtonElement>(".device.past")!;
  #now: Recording | undefined;
  #search = this.#list.querySelector("input")!;
  #all: Recorded[] = [];
  #typing: number | undefined;
  /** Those that someone can ask, with a button for each. */
  #askers = this.#list.querySelector<HTMLElement>(".askers")!;
  #talk: Talk;
  /** Someone wants to see what the desktop remembers, once it is clear which one that is. */
  #goesBack = false;
  onClose = (): void => {};
  onSettings = (): void => {};
  onProblem = (_: string): void => {};

  constructor(tell: (message: ToWorker, transfer?: Transferable[]) => void) {
    this.#tell = tell;
    this.#exporting = new Exporting(tell);
    this.#player = new Player(tell, this.#exporting);
    this.#player.onClose = () => this.onClose();
    dialog.setUp(this.#list, () => {
      if (!this.#player.isOpen) {
        this.#talk.clear();
        this.onClose();
      }
    });
    this.#talk = new Talk(this.#list.querySelector(".talk")!, tell);
    this.#talk.time = (at, id) => {
      const recording = this.#all.find((one) => one.id === id);
      return recording ? when(recording.started + at / 1000) : "a deleted recording";
    };
    this.#talk.onSeek = (at, id) => {
      const recording = this.#all.find((one) => one.id === id);
      if (recording) {
        this.#player.open(recording, at);
        this.#list.close();
      }
    };
    this.#list.querySelector(".all")!.addEventListener("click", () => {
      this.#talk.clear();
      this.show(this.#all);
    });
    this.#search.addEventListener("keydown", ({ key }) => {
      key === "Enter" && this.#ask(this.#askers.querySelector("button")?.dataset.name);
    });
    this.#search.addEventListener("input", () => {
      this.#arrange();
      clearTimeout(this.#typing);
      this.#typing = setTimeout(() => this.#look(), TYPING);
    });
    this.#recorded.addEventListener("click", () => {
      this.#now?.mayRecord ? this.onSettings() : this.onProblem(`${this.#recorded.title}.`);
    });
    this.#past.addEventListener("click", () => {
      if (this.#now?.mayWatch) {
        this.#goesBack = true;
        this.#tell({ does: "list recordings" });
      } else {
        this.onProblem(`${this.#past.title}.`);
      }
    });
  }

  /** What people should know before they say something in a call. */
  get warning(): string {
    return this.#now?.by
      ? "This desktop is being recorded, and calls are too."
      : this.#now?.remembers
        ? "This desktop keeps what was heard lately, and calls are part of that."
        : "";
  }

  /** What everyone sees. */
  set now(now: Recording) {
    this.#now = now;
    this.#recorded.hidden = now.by === "";
    this.#recorded.title = this.#recorded.ariaLabel = `${now.by} is recording this desktop and what people say in it`;
    this.#past.hidden = now.remembers === 0;
    const last = now.remembers === FOREVER ? "" : ` the last ${period(now.remembers)}`;
    this.#past.title = this.#past.ariaLabel = now.mayWatch
      ? `Go back in time${last && `, up to${last}`}`
      : `This desktop keeps what was seen and heard${last && ` in${last}`}`;
    if (this.#list.open) {
      this.#tell({ does: "list recordings" });
    }
  }

  /** The connection is lost. */
  leave(): void {
    this.#player.close();
    this.#list.close();
    this.#talk.clear();
    this.#recorded.hidden = this.#past.hidden = true;
  }

  open(): void {
    this.#search.value = "";
    this.#arrange();
    this.#tell({ does: "list recordings" });
    this.#list.showModal();
  }

  /** Those that someone can ask. */
  set agents(names: string[]) {
    this.#player.agents = names;
    const buttons = names.map((name) => {
      const button = document.createElement("button");
      button.type = "button";
      button.textContent = `Ask ${name}`;
      button.dataset.name = name;
      button.addEventListener("click", () => this.#ask(name));
      return button;
    });
    this.#askers.replaceChildren(...buttons);
    this.#search.placeholder = names.length > 0 ? "Search, or ask a question" : "Search all recordings";
    this.#search.ariaLabel = this.#search.placeholder;
    this.#arrange();
  }

  /** The answers show until someone types again. */
  #arrange(): void {
    const isTyping = this.#search.value.trim() !== "";
    const isTalking = !isTyping && !this.#talk.isEmpty;
    this.#askers.hidden = !isTyping || this.#askers.childElementCount === 0;
    for (const [part, isShown] of [[".talk", isTalking], [".all", isTalking], ["ul", !isTalking], [".about", !isTalking]] as const) {
      this.#list.querySelector<HTMLElement>(part)!.hidden = !isShown;
    }
  }

  /** About everything that there is. */
  #ask(agent: string | undefined): void {
    const text = this.#search.value.trim();
    if (agent === undefined || text === "") {
      return;
    }
    clearTimeout(this.#typing);
    this.#search.value = "";
    this.#talk.ask({ agent, recording: "", since: 0, until: 0, clock: clock(new Date()), text });
    this.#arrange();
    this.#search.focus();
  }

  /** What an agent says. */
  hear(answer: Parameters<Talk["hear"]>[0]): void {
    this.#talk.hear(answer);
    this.#player.asking.talk.hear(answer);
  }

  show(recordings: Recorded[]): void {
    if (this.#goesBack) {
      this.#goesBack = false;
      const memory = recordings.find(({ isOn, isMemory }) => isOn && isMemory);
      memory && this.#player.open(memory);
      return;
    }
    this.#all = recordings;
    this.#search.hidden = recordings.length === 0;
    this.#arrange();
    if (this.#search.value.trim() !== "") {
      return;
    }
    this.#say(
      recordings.length > 0
        ? ""
        : "There are no recordings. To make one, turn on “Record this desktop” in the settings.",
    );
    // The newest is what most people look for.
    this.#list
      .querySelector("ul")!
      .replaceChildren(...recordings.toReversed().map((recording) => this.#row(recording)));
  }

  #look(): void {
    const words = this.#search.value.trim();
    if (words === "") {
      this.show(this.#all);
    } else {
      this.#tell({ does: "search recordings", recording: "", words, only: ALL });
    }
  }

  /** What the search for these words has found. */
  find(words: string, moments: Moment[]): void {
    if (this.#player.isOpen) {
      this.#player.find(words, moments);
      return;
    }
    if (words !== this.#search.value.trim()) {
      return;
    }
    this.#say(moments.length > 0 ? "" : `Nothing says “${words}”.`);
    const rows = moments.flatMap((moment) => {
      const recording = this.#all.find(({ id }) => id === moment.recording);
      const go = (): void => {
        this.#player.open(recording!, moment.at);
        this.#player.pointOut(moment);
        this.#list.close();
      };
      return recording ? [found(moment, when(recording.started + moment.at / 1000), go)] : [];
    });
    this.#list.querySelector("ul")!.replaceChildren(...rows);
  }

  #say(text: string): void {
    this.#list.querySelector(".about")!.textContent = text;
  }

  /** Something went wrong with what this person watches, or with the list. */
  complain(reason: string): void {
    this.#goesBack = false;
    if (this.#player.isOpen) {
      this.#player.complain(reason);
    } else if (this.#list.open) {
      this.#say(reason);
    } else {
      this.onProblem(reason);
    }
  }

  get window(): HTMLDialogElement {
    return this.#list;
  }

  set canExport(can: boolean) {
    this.#canExport = this.#player.canExport = can;
    this.#list.querySelectorAll<HTMLElement>("ul .export:not([data-on])").forEach((button) => (button.hidden = !can));
    can || this.#exporting.close();
  }

  get player(): Player {
    return this.#player;
  }

  #row(recording: Recorded): HTMLElement {
    const { id, title, started, milliseconds, bytes, isOn, isMemory } = recording;
    const row = document.createElement("li");
    row.innerHTML =
      '<button type="button"><strong></strong><small></small></button><button type="button" class="export">Export</button><button type="button" class="delete"></button>';
    const [watch, save, remove] = row.querySelectorAll("button") as unknown as [HTMLElement, HTMLElement, HTMLButtonElement];
    watch.querySelector("strong")!.textContent = isMemory ? `Time travel in ${title}` : title;
    watch.querySelector("small")!.textContent = isOn
      ? `${when(started)}, still on, ${size(bytes).replace(" ", "\u00a0")}`
      : `${when(started)} for ${lasted(milliseconds)}, ${size(bytes).replace(" ", "\u00a0")}`;
    watch.addEventListener("click", () => {
      this.#player.open(recording);
      this.#list.close();
    });
    save.hidden = isOn || !this.#canExport;
    save.toggleAttribute("data-on", isOn);
    save.ariaLabel = `Export ${when(started)}`;
    save.addEventListener("click", () => {
      this.#exporting.ask(recording, { from: 0, to: milliseconds }, ALL_OF_IT);
    });
    remove.hidden = isOn || !this.#now?.mayRecord;
    const say = (what: string) => {
      remove.textContent = what;
      remove.ariaLabel = `${what} ${when(started)}`;
    };
    say("Delete");
    remove.addEventListener("click", () => {
      // Nothing brings it back.
      if (remove.classList.contains("sure")) {
        this.#tell({ does: "delete recording", id });
      } else {
        remove.classList.add("sure");
        say("Delete for good?");
        remove.addEventListener("blur", () => {
          remove.classList.remove("sure");
          say("Delete");
        });
      }
    });
    return row;
  }
}

const ALL_OF_IT = "The whole recording";

/** The question before a recording, or a part of it, becomes a video that anyone can watch. */
class Exporting {
  #window = document.querySelector<HTMLDialogElement>("#exporting")!;
  #film: Film | undefined;

  constructor(tell: (message: ToWorker) => void) {
    dialog.setUp(this.#window, () => {});
    this.#window.querySelector("form")!.addEventListener("submit", () => {
      tell({ does: "export video", ...this.#film! });
    });
  }

  ask({ id, title, started }: Recorded, { from, to }: { from: number; to: number }, part: string): void {
    const name = nameOf(title, new Date(started * 1000 + from));
    this.#film = { recording: id, name, since: Math.floor(from), until: Math.ceil(to) };
    // In whole seconds, like the times in `part`.
    const long = (Math.floor(to / 1000) - Math.floor(from / 1000)) * 1000;
    this.#window.querySelector(".about")!.textContent = `${part}, ${lasted(long)}.`;
    this.#window.showModal();
  }

  close(): void {
    this.#window.close();
  }
}

/** Shows one recording. */
class Player {
  #window = document.querySelector<HTMLDialogElement>("#player")!;
  #run = this.#window.querySelector<HTMLButtonElement>(".run")!;
  #timeline = new Timeline(this.#window.querySelector<HTMLElement>(".timeline")!);
  #panel = this.#window.querySelector<HTMLElement>("aside.search")!;
  #search = this.#panel.querySelector("input")!;
  #finder = this.#window.querySelector<HTMLButtonElement>(".find")!;
  #askers = this.#window.querySelectorAll<HTMLButtonElement>("button.ask");
  readonly asking: Asking;
  #apps = this.#panel.querySelector<HTMLElement>(".apps")!;
  /** What the search is about. */
  #only = ALL;
  /** The last searches that helped, latest first. Nothing stores them. */
  #last: string[] = [];
  #typing: number | undefined;
  #pointing: number | undefined;
  #speed = this.#window.querySelector<HTMLSelectElement>("footer select")!;
  #figure = this.#window.querySelector("figure")!;
  #canvas: HTMLCanvasElement | undefined;
  #overlay: Overlay | undefined;
  #tell: (message: ToWorker, transfer?: Transferable[]) => void;
  #recording: Recorded | undefined;
  #size = { width: 0, height: 0 };
  #now: Watched | undefined;
  #hiding: number | undefined;
  onClose = (): void => {};
  #exporting: Exporting;
  #exporter = this.#window.querySelector<HTMLButtonElement>("button.export")!;

  constructor(tell: (message: ToWorker, transfer?: Transferable[]) => void, exporting: Exporting) {
    this.#tell = tell;
    this.#exporting = exporting;
    this.#exporter.addEventListener("click", () => {
      const { period, hasChosen } = this.#timeline;
      const name = hasChosen ? `${this.#time(period.from)} to ${this.#time(period.to)}` : ALL_OF_IT;
      this.#exporting.ask(this.#recording!, period, name);
    });
    dialog.setUp(this.#window, () => {
      this.asking.clear();
      this.#tell({ does: "stop watching" });
      this.#canvas?.remove();
      this.#canvas = undefined;
      clearTimeout(this.#hiding);
      this.onClose();
    });
    this.#run.addEventListener("click", () => this.#turn());
    this.#speed.addEventListener("change", () => this.#say(this.#now?.isPlaying ?? false));
    this.asking = new Asking(this.#window.querySelector<HTMLElement>("aside.ask")!, tell);
    this.asking.talk.time = (at) => this.#time(at);
    this.asking.talk.onSeek = (at) => {
      this.#say(false);
      this.#go(at);
    };
    this.asking.where = () => {
      const { id, started } = this.#recording!;
      const part = this.#timeline.period;
      const clock = new Date(started * 1000).toLocaleString(undefined, { dateStyle: "full", timeStyle: "medium" });
      return { recording: id, clock, part, name: `${this.#time(part.from)} to ${this.#time(part.to)}` };
    };
    for (const button of this.#askers) {
      const isSwitch = button.ariaExpanded !== null;
      button.addEventListener("click", () => this.#showAsking(!isSwitch || !this.asking.isOpen));
    }
    this.#timeline.onPeriod = () => this.asking.update();
    this.#timeline.time = (at) => this.#time(at);
    this.#timeline.onSeek = (at) => this.#go(at);
    this.#timeline.onPeek = (at) => this.#tell({ does: "peek", at });
    this.#finder.addEventListener("click", () => this.#showSearch(this.#panel.hidden !== false));
    this.#search.addEventListener("input", () => {
      clearTimeout(this.#typing);
      this.#typing = setTimeout(() => this.#look(), TYPING);
    });
    this.#window.addEventListener("keydown", (event) => this.#press(event));
    for (const event of ["pointermove", "keydown", "focusin"]) {
      this.#window.addEventListener(event, () => this.#wake());
    }
    addEventListener("resize", () => this.#place());
  }

  get window(): HTMLDialogElement {
    return this.#window;
  }

  get isOpen(): boolean {
    return this.#window.open;
  }

  /** Starts at this moment, if there is one. */
  open(recording: Recorded, moment?: number): void {
    this.#recording = recording;
    this.#now = undefined;
    this.#size = { width: 0, height: 0 };
    this.#only = ALL;
    this.#timeline.clear();
    delete this.#apps.dataset.known;
    this.#apps.replaceChildren();
    this.#search.value = "";
    this.#panel.querySelector("ul")!.replaceChildren();
    this.#showSearch(false);
    this.asking.clear();
    this.#showAsking(false);
    this.#window.querySelector("h2")!.textContent = recording.isMemory
      ? recording.title
      : `${recording.title}, ${when(recording.started)}`;
    this.complain("");
    this.#speed.value = "1";
    this.#canvas = document.createElement("canvas");
    this.#window.prepend(this.#canvas);
    this.#startOver();
    const canvas = this.#canvas.transferControlToOffscreen();
    this.#tell({ does: "watch", canvas, recording: recording.id }, [canvas]);
    // Whoever goes back looks around first.
    const looksAround = recording.isMemory || moment !== undefined;
    this.#tell({ does: "seek", at: moment ?? (recording.isMemory ? -BACK : 0) });
    this.#say(!looksAround);
    this.#window.showModal();
    this.#run.focus();
    this.#wake();
  }

  close(): void {
    this.#exporting.close();
    this.#window.close();
  }

  set canExport(can: boolean) {
    this.#exporter.hidden = !can;
  }

  complain(reason: string): void {
    this.#window.querySelector("[role=alert]")!.textContent = reason;
  }

  follow(now: Watched): void {
    this.#now = now;
    this.#window.dataset.state = now.isPlaying ? "playing" : "paused";
    this.#window.ariaBusy = String(now.isBusy);
    this.#run.ariaLabel = this.#run.title = now.isPlaying ? "Pause" : "Play";
    this.#timeline.follow(now);
    this.#window.querySelector(".at")!.textContent = this.#time(now.at);
    this.#window.querySelector(".end")!.textContent = now.isOn ? "Now" : this.#time(now.end);
  }

  setApps(
    stretches: Stretch[],
    icons: { app: string; picture: Uint8Array }[],
    busy: Busy[],
  ): void {
    this.#timeline.setApps(stretches, icons, busy);
    const { apps, kinds } = this.#timeline;
    const known = this.#apps.dataset.known;
    const now = [...kinds, "", ...apps].join("\n");
    if (now === known && icons.length === 0) {
      return;
    }
    this.#apps.dataset.known = now;
    this.#apps.replaceChildren();
    // One is no choice.
    if (kinds.length > 1) {
      this.#apps.append(...kinds.map((kind) => this.#choice({ app: "", kind }, [kind])));
    }
    if (apps.length > 1) {
      // What they are for comes first, in rows of its own.
      kinds.length > 1 && this.#apps.append(document.createElement("hr"));
      const choice = (app: string): HTMLElement =>
        this.#choice({ app, kind: "" }, [this.#timeline.badge(app), app]);
      this.#apps.append(...apps.map(choice));
    }
    this.#showOnly();
  }

  /** A button to see only this, or everything again. */
  #choice(only: Only, about: (string | Node)[]): HTMLElement {
    const button = document.createElement("button");
    button.type = "button";
    Object.assign(button.dataset, only);
    button.append(...about);
    button.addEventListener("click", () => {
      this.#only = button.ariaPressed === "true" ? ALL : only;
      this.#showOnly();
      this.#look();
    });
    return button;
  }

  #showOnly(): void {
    const { app, kind } = this.#only;
    for (const one of this.#apps.querySelectorAll("button")) {
      const { dataset } = one;
      one.ariaPressed = String(app + kind !== "" && dataset.app === app && dataset.kind === kind);
    }
    this.#timeline.only = this.#only;
  }

  showPicture(at: number, picture: ImageBitmap): void {
    this.#timeline.showPicture(at, picture);
  }

  /** Those that someone can ask. */
  set agents(names: string[]) {
    this.asking.agents = names;
    this.#askers.forEach((button) => (button.hidden = names.length === 0));
    names.length === 0 && this.#showAsking(false);
  }

  #showAsking(isShown: boolean): void {
    if (isShown) {
      this.#showSearch(false);
      this.asking.open();
    } else {
      this.asking.close();
    }
    this.#askers[0]!.ariaExpanded = String(isShown);
    this.#place();
  }

  #showSearch(isShown: boolean): void {
    isShown && this.asking.isOpen && this.#showAsking(false);
    this.#panel.hidden = !isShown;
    this.#finder.ariaExpanded = String(isShown);
    this.#place();
    if (isShown) {
      this.#look();
      this.#search.select();
      this.#search.focus();
    } else {
      this.#timeline.moments = [];
      this.#only = ALL;
      this.#showOnly();
    }
  }

  #look(): void {
    const words = this.#search.value.trim();
    if (words === "") {
      this.find("", []);
    } else {
      const recording = this.#recording!.id;
      this.#tell({ does: "search recordings", recording, words, only: this.#only });
    }
  }

  find(words: string, moments: Moment[]): void {
    if (words !== this.#search.value.trim()) {
      return;
    }
    this.#timeline.moments = moments;
    const status = this.#panel.querySelector("p")!;
    status.textContent = words === "" || moments.length > 0 ? "" : `Nothing says “${words}”.`;
    const last = words === "" ? this.#last : [];
    this.#panel.querySelector("ul")!.replaceChildren(
      ...last.map((words) =>
        searched(words, () => {
          this.#search.value = words;
          this.#search.focus();
          this.#look();
        }),
      ),
      ...moments.map((moment) => {
        const go = (): void => {
          this.#last = [words, ...this.#last.filter((one) => one !== words)].slice(0, LAST);
          this.#say(false);
          this.#go(moment.at);
          this.pointOut(moment);
        };
        return found(moment, this.#time(moment.at), go, this.#timeline.badge(moment.app));
      }),
    );
  }

  /** Shows where the words are, for a moment. */
  pointOut({ text, place }: Moment): void {
    this.#window.querySelector(".spot")?.remove();
    clearTimeout(this.#pointing);
    if (text === "") {
      return;
    }
    const spot = document.createElement("div");
    spot.className = "spot";
    spot.dataset.place = [place.x, place.y, place.width, place.height].join();
    this.#window.prepend(spot);
    this.#place();
    this.#pointing = setTimeout(() => spot.remove(), POINT_OUT);
  }

  /** Someone who goes back in time knows the time of day. */
  #time(at: number): string {
    const recording = this.#recording;
    return recording?.isMemory
      ? new Date(recording.started * 1000 + at).toLocaleTimeString(undefined, { timeStyle: "medium" })
      : length(at);
  }

  setSize(size: { width: number; height: number }): void {
    this.#size = size;
    this.#place();
  }

  setPeople(people: Pick<Person, "number" | "name">[]): void {
    this.#overlay!.setPeople(
      people.map((person) => ({
        ...person,
        access: "watching",
        isYou: false,
        asksForControl: false,
        isAgent: false,
        picture: new Uint8Array(),
      })),
    );
    // Then the pointer needs no name.
    this.#figure.classList.toggle("alone", people.length < 2);
  }

  show(shown: Shown): void {
    this.#overlay!.show(shown);
  }

  startOver(): void {
    this.#startOver();
  }

  #startOver(): void {
    this.#figure.replaceChildren();
    this.#overlay = new Overlay(this.#figure, true);
    this.#place();
  }

  #place(): void {
    const { width, height } = this.#size;
    if (!this.#canvas || width === 0) {
      return;
    }
    // The search is beside the picture if there is room, so that it doesn't hide what it finds.
    const beside = this.#window.querySelector("aside:not([hidden])");
    const taken = !beside || innerWidth < NARROW ? 0 : beside.getBoundingClientRect().right;
    const free = innerWidth - taken;
    const scale = Math.min(free / width, innerHeight / height, 1);
    const [across, down] = [Math.round(width * scale), Math.round(height * scale)];
    const style = {
      width: `${across}px`,
      height: `${down}px`,
      left: `${taken + Math.floor((free - across) / 2)}px`,
      top: `${Math.floor((innerHeight - down) / 2)}px`,
    };
    Object.assign(this.#canvas.style, style);
    this.#overlay!.place(style, this.#size);
    const spot = this.#window.querySelector<HTMLElement>(".spot");
    if (spot) {
      const [x, y, wide, high] = spot.dataset.place!.split(",").map((one) => Number(one) * scale) as [
        number, number, number, number,
      ];
      Object.assign(spot.style, {
        left: `${taken + (free - across) / 2 + x}px`,
        top: `${(innerHeight - down) / 2 + y}px`,
        width: `${wide}px`,
        height: `${high}px`,
      });
    }
  }

  #say(isPlaying: boolean): void {
    this.#tell({ does: "run", isPlaying, speed: Number(this.#speed.value) });
  }

  #turn(): void {
    this.#say(!this.#now?.isPlaying);
  }

  #go(at: number): void {
    if (this.#now) {
      const inside = Math.min(this.#now.end, Math.max(this.#now.start, at));
      this.#tell({ does: "seek", at: inside });
      this.follow({ ...this.#now, at: inside });
    }
  }

  #press(event: KeyboardEvent): void {
    if ((event.ctrlKey || event.metaKey) && event.key === "f") {
      event.preventDefault();
      this.#showSearch(true);
      return;
    }
    const target = event.target as HTMLElement;
    const isElsewhere = target === this.#speed || target.closest("aside") !== null;
    if (event.key === "Escape" && (!this.#panel.hidden || this.asking.isOpen)) {
      event.preventDefault();
      this.#showSearch(false);
      this.#showAsking(false);
      this.#run.focus();
    } else if ((event.key === "+" || event.key === "-") && !isElsewhere) {
      this.#timeline.zoom(event.key === "+" ? 0.5 : 2);
    }
    const step = { ArrowLeft: -STEP, ArrowRight: STEP }[event.key];
    if (step && this.#now && !isElsewhere) {
      event.preventDefault();
      this.#go(this.#now.at + step);
    } else if (event.key === " " && !(event.target instanceof HTMLButtonElement) && !isElsewhere) {
      event.preventDefault();
      this.#turn();
    }
  }

  /** The controls go away while nobody needs them, because they cover some of the picture. */
  #wake(): void {
    delete this.#window.dataset.rests;
    clearTimeout(this.#hiding);
    this.#hiding = setTimeout(() => {
      if (!this.#window.querySelector("footer:hover, aside:hover, aside:not([hidden]) :focus, :focus-visible")) {
        this.#window.dataset.rests = "";
      }
    }, REST);
  }
}
