// The windows with the recordings, and with one of them while someone watches it.

import type { Input, Person, Recorded, Recording, Shown, ToWorker, Watched } from "./between.ts";
import * as dialog from "./dialog.ts";
import { size } from "./files.ts";
import { Overlay } from "./overlay.ts";

/** How far before now time travel starts, in milliseconds. */
const BACK = 10_000;

/** How far the arrow keys go. */
const STEP = 5000;

/** How long the controls stay while nobody moves the mouse. */
const REST = 3000;

/** Such as 1:02:09. */
export function length(milliseconds: number): string {
  const seconds = Math.floor(milliseconds / 1000);
  const two = (number: number): string => String(number).padStart(2, "0");
  const [hours, minutes] = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60];
  return hours > 0
    ? `${hours}:${two(minutes)}:${two(seconds % 60)}`
    : `${minutes}:${two(seconds % 60)}`;
}

/** When something was, such as "Today, 14:05". */
function when(seconds: number): string {
  const date = new Date(seconds * 1000);
  const time = date.toLocaleTimeString(undefined, { timeStyle: "short" });
  const isToday = date.toDateString() === new Date().toDateString();
  return `${isToday ? "Today" : date.toLocaleDateString(undefined, { dateStyle: "medium" })}, ${time}`;
}

export class Recordings {
  #list = document.querySelector<HTMLDialogElement>("#recordings")!;
  #player: Player;
  #tell: (input: Input) => void;
  #recorded = document.querySelector<HTMLButtonElement>(".device.recorded")!;
  #past = document.querySelector<HTMLButtonElement>(".device.past")!;
  #now: Recording | undefined;
  /** Someone wants to see what the desktop remembers, once it is clear which one that is. */
  #goesBack = false;
  onClose = (): void => {};
  onSettings = (): void => {};
  onProblem = (_: string): void => {};

  constructor(tell: (message: ToWorker, transfer?: Transferable[]) => void) {
    this.#tell = tell;
    this.#player = new Player(tell);
    this.#player.onClose = () => this.onClose();
    dialog.setUp(this.#list, () => this.#player.isOpen || this.onClose());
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

  /** What everyone sees. */
  set now(now: Recording) {
    this.#now = now;
    this.#recorded.hidden = now.by === "";
    this.#recorded.title = this.#recorded.ariaLabel = `${now.by} is recording this desktop and what people say in it`;
    this.#past.hidden = now.remembers === 0;
    const hours = now.remembers / 60;
    const many = hours === 1 ? "hour" : `${Math.round(hours * 10) / 10} hours`;
    this.#past.title = this.#past.ariaLabel = now.mayWatch
      ? `Go back in time, up to the last ${many}`
      : `This desktop keeps what was seen and heard in the last ${many}`;
    if (this.#list.open) {
      this.#tell({ does: "list recordings" });
    }
  }

  /** The connection is lost. */
  leave(): void {
    this.#player.close();
    this.#list.close();
    this.#recorded.hidden = this.#past.hidden = true;
  }

  open(): void {
    this.#tell({ does: "list recordings" });
    this.#list.showModal();
  }

  show(recordings: Recorded[]): void {
    if (this.#goesBack) {
      this.#goesBack = false;
      const memory = recordings.find(({ isOn, isMemory }) => isOn && isMemory);
      memory && this.#player.open(memory);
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

  get player(): Player {
    return this.#player;
  }

  #row(recording: Recorded): HTMLElement {
    const { id, title, started, milliseconds, bytes, isOn, isMemory } = recording;
    const row = document.createElement("li");
    row.innerHTML =
      '<button type="button"><strong></strong><small></small></button><button type="button" class="delete">Delete</button>';
    const [watch, remove] = row.querySelectorAll("button") as unknown as [HTMLElement, HTMLButtonElement];
    watch.querySelector("strong")!.textContent = isMemory ? `Time travel in ${title}` : title;
    watch.querySelector("small")!.textContent = isOn
      ? `${when(started)}, still on, ${size(bytes)}`
      : `${when(started)}, ${length(milliseconds)}, ${size(bytes)}`;
    watch.addEventListener("click", () => {
      this.#player.open(recording);
      this.#list.close();
    });
    remove.hidden = isOn || !this.#now?.mayRecord;
    remove.ariaLabel = `Delete the recording from ${when(started)}`;
    remove.addEventListener("click", () => {
      // Nothing brings it back.
      if (remove.classList.contains("sure")) {
        this.#tell({ does: "delete recording", id });
      } else {
        remove.classList.add("sure");
        remove.textContent = "Delete for good?";
        remove.addEventListener("blur", () => {
          remove.classList.remove("sure");
          remove.textContent = "Delete";
        });
      }
    });
    return row;
  }
}

/** Shows one recording. */
class Player {
  #window = document.querySelector<HTMLDialogElement>("#player")!;
  #run = this.#window.querySelector<HTMLButtonElement>(".run")!;
  #bar = this.#window.querySelector<HTMLInputElement>("input")!;
  #speed = this.#window.querySelector("select")!;
  #there = this.#window.querySelector<HTMLElement>(".there")!;
  #figure = this.#window.querySelector("figure")!;
  #canvas: HTMLCanvasElement | undefined;
  #overlay: Overlay | undefined;
  #tell: (message: ToWorker, transfer?: Transferable[]) => void;
  #recording: Recorded | undefined;
  #size = { width: 0, height: 0 };
  #now: Watched | undefined;
  #hiding: number | undefined;
  onClose = (): void => {};

  constructor(tell: (message: ToWorker, transfer?: Transferable[]) => void) {
    this.#tell = tell;
    dialog.setUp(this.#window, () => {
      this.#tell({ does: "stop watching" });
      this.#canvas?.remove();
      this.#canvas = undefined;
      clearTimeout(this.#hiding);
      this.onClose();
    });
    this.#run.addEventListener("click", () => this.#turn());
    this.#speed.addEventListener("change", () => this.#say(this.#now?.isPlaying ?? false));
    this.#bar.addEventListener("input", () => this.#go(Number(this.#bar.value)));
    this.#bar.addEventListener("pointermove", (event) => this.#showThere(event));
    this.#window.addEventListener("keydown", (event) => this.#press(event));
    for (const event of ["pointermove", "keydown", "focusin"]) {
      this.#window.addEventListener(event, () => this.#wake());
    }
    addEventListener("resize", () => this.#place());
  }

  get isOpen(): boolean {
    return this.#window.open;
  }

  open(recording: Recorded): void {
    this.#recording = recording;
    this.#now = undefined;
    this.#size = { width: 0, height: 0 };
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
    this.#tell({ does: "seek", at: recording.isMemory ? -BACK : 0 });
    this.#say(!recording.isMemory);
    this.#window.showModal();
    this.#run.focus();
    this.#wake();
  }

  close(): void {
    this.#window.close();
  }

  complain(reason: string): void {
    this.#window.querySelector("[role=alert]")!.textContent = reason;
  }

  follow(now: Watched): void {
    this.#now = now;
    this.#window.dataset.state = now.isPlaying ? "playing" : "paused";
    this.#window.ariaBusy = String(now.isBusy);
    this.#run.ariaLabel = this.#run.title = now.isPlaying ? "Pause" : "Play";
    this.#bar.min = String(now.start);
    this.#bar.max = String(now.end);
    this.#bar.value = String(now.at);
    const share = (now.at - now.start) / Math.max(1, now.end - now.start);
    this.#bar.style.setProperty("--share", `${share * 100}%`);
    const at = this.#time(now.at);
    this.#bar.ariaValueText = at;
    this.#window.querySelector(".at")!.textContent = at;
    this.#window.querySelector(".end")!.textContent = now.isOn ? "Now" : this.#time(now.end);
  }

  /** Someone who goes back in time knows the time of day. */
  #time(at: number): string {
    const { isMemory, started } = this.#recording!;
    return isMemory
      ? new Date(started * 1000 + at).toLocaleTimeString(undefined, { timeStyle: "medium" })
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
    const scale = Math.min(innerWidth / width, innerHeight / height, 1);
    const [across, down] = [Math.round(width * scale), Math.round(height * scale)];
    const style = {
      width: `${across}px`,
      height: `${down}px`,
      left: `${Math.floor((innerWidth - across) / 2)}px`,
      top: `${Math.floor((innerHeight - down) / 2)}px`,
    };
    Object.assign(this.#canvas.style, style);
    this.#overlay!.place(style, this.#size);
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
    const isElsewhere = event.target === this.#speed;
    const step = { ArrowLeft: -STEP, ArrowRight: STEP }[event.key];
    if (step && this.#now && !isElsewhere) {
      event.preventDefault();
      this.#go(this.#now.at + step);
    } else if (event.key === " " && !(event.target instanceof HTMLButtonElement) && !isElsewhere) {
      event.preventDefault();
      this.#turn();
    }
  }

  /** What is where the mouse is. */
  #showThere({ offsetX }: PointerEvent): void {
    const { min, max, clientWidth } = this.#bar;
    const share = Math.min(1, Math.max(0, offsetX / clientWidth));
    this.#there.textContent = this.#time(Number(min) + share * (Number(max) - Number(min)));
    this.#there.style.left = `${share * 100}%`;
  }

  /** The controls go away while nobody needs them, because they cover some of the picture. */
  #wake(): void {
    delete this.#window.dataset.rests;
    clearTimeout(this.#hiding);
    this.#hiding = setTimeout(() => {
      if (!this.#window.querySelector("footer:hover, :focus-visible")) {
        this.#window.dataset.rests = "";
      }
    }, REST);
  }
}
