// The call between the people in the desktop. Nobody's microphone or camera is on before they
// choose that.

import type { Caller, ToWorker } from "./between.ts";
import { problemWith, stopAll } from "./device.ts";
import { Faces } from "./faces.ts";
import { CAN_FILM, Filming } from "./filming.ts";
import type { Filmed } from "./filming.ts";
import { record, VOICE } from "./microphone.ts";
import { together } from "./names.ts";
import { RATE } from "./playing.ts";

/** Faces are small. With many of them, they are even smaller. */
const LARGE = { width: 640, height: 360 };
const SMALL = { width: 320, height: 180 };
const FEW = 2;
const FRAMES_PER_SECOND = 20;

const CAN_TALK = "AudioEncoder" in globalThis && navigator.mediaDevices !== undefined;

/** What it uses until it stops. */
type Used = { stream: MediaStream; close: () => void };

export class Call {
  #tell: (message: ToWorker, transfer?: Transferable[]) => void;
  #nameOf: (person: bigint) => string | undefined;
  #question: HTMLElement;
  #bar = document.querySelector<HTMLElement>("#in-call")!;
  #mute = document.querySelector<HTMLButtonElement>("#in-call .mute")!;
  #show = document.querySelector<HTMLButtonElement>("#in-call .show")!;
  #tiles: NodeListOf<HTMLButtonElement>;
  #faces: Faces;
  #filming: Filming;
  #may = { joins: false, showsCamera: false };
  #callers: Caller[] = [];
  #isIn = false;
  /** Whether to ask this person, and whether they said no to the call that goes on. */
  #asks = false;
  #refused = false;
  #warning = "";
  #hasOthers = false;
  #microphone: Used | undefined;
  #camera: Used | undefined;
  /** Count what was turned on and off, because browsers take a while for that. */
  #turns = { microphone: 0, camera: 0 };
  /** Something about it looks different now. */
  onChange = (): void => {};
  onProblem = (_reason: string): void => {};

  constructor(
    find: <T extends HTMLElement>(name: string) => T,
    nameOf: (person: bigint) => string | undefined,
    tell: (message: ToWorker, transfer?: Transferable[]) => void,
  ) {
    this.#tell = tell;
    this.#nameOf = nameOf;
    this.#question = find("#call");
    this.#tiles = document.querySelectorAll<HTMLButtonElement>(".to-call");
    this.#faces = new Faces(nameOf);
    this.#filming = new Filming(LARGE, FRAMES_PER_SECOND, (filmed) =>
      tell({ does: "show face", ...filmed }, [filmed.data.buffer]),
    );
    const [no, listen, talk] = this.#question.querySelectorAll("button");
    no!.addEventListener("click", () => this.stopAsking());
    listen!.addEventListener("click", () => this.#join(false));
    talk!.addEventListener("click", () => this.#join(true));
    talk!.hidden = !CAN_TALK;
    this.#mute.hidden = !CAN_TALK;
    this.#mute.addEventListener("click", () => {
      this.#microphone ? this.#stop("microphone") : void this.#useMicrophone();
    });
    this.#show.addEventListener("click", () => {
      this.#camera ? this.#stop("camera") : void this.#useCamera();
    });
    this.#bar.querySelector(".leave")!.addEventListener("click", () => this.leave());
  }

  get isIn(): boolean {
    return this.#isIn;
  }

  /** Whether this person has to choose how to join. */
  get asks(): boolean {
    return this.#asks;
  }

  get callers(): Caller[] {
    return this.#callers;
  }

  /** The button in the panel. It starts a call, joins one or leaves it. */
  press(): void {
    if (this.#isIn) {
      this.leave();
    } else {
      this.#asks = true;
      this.#update();
    }
  }

  stopAsking(): void {
    this.#asks = false;
    this.#refused = true;
    this.#update();
  }

  allow(may: { joins: boolean; showsCamera: boolean }): void {
    this.#may = may;
    if (!may.joins) {
      this.#end();
    } else if (!may.showsCamera && this.#camera) {
      this.#stop("camera");
    }
    this.#update();
  }

  /** That it is recorded, if it is. People should know before they say something. */
  set warning(warning: string) {
    if (this.#isIn && warning !== "" && warning !== this.#warning) {
      this.onProblem(warning);
    }
    this.#warning = warning;
    this.#update();
  }

  /** Without others, there is nobody to call. */
  set hasOthers(hasOthers: boolean) {
    this.#hasOthers = hasOthers;
    if (!hasOthers && this.#isIn) {
      this.leave();
    }
    this.#update();
  }

  setCallers(callers: Caller[]): void {
    const wasOn = this.#callers.length > 0;
    this.#callers = callers;
    if (callers.length === 0) {
      this.#refused = false;
      // The call that this was about is over.
      this.#asks &&= !wasOn;
    } else if (!wasOn && !this.#isIn && !this.#refused) {
      this.#asks = true;
    }
    const cameras = callers.filter(({ hasCamera }) => hasCamera).length;
    this.#filming.largest = cameras > FEW ? SMALL : LARGE;
    this.#faces.show(this.#isIn ? callers : []);
    this.#update();
  }

  /** Someone else's camera. */
  see(person: bigint, filmed: Filmed): void {
    this.#faces.see(person, filmed);
  }

  hasArrived(number: number): void {
    this.#filming.hasArrived(number);
  }

  sendWhole(): void {
    this.#filming.sendWhole();
  }

  /** After the connection was lost, the desktop doesn't know about this person any more. */
  sayAll(): void {
    if (this.#isIn) {
      this.#filming.startOver();
      this.#say();
    }
  }

  leave(): void {
    if (this.#isIn) {
      this.#end();
      this.#refused = true;
      this.#say();
      this.#update();
    }
  }

  /** Without telling the desktop. */
  #end(): void {
    this.#isIn = this.#asks = false;
    this.#stop("microphone");
    this.#stop("camera");
    this.#faces.show([]);
  }

  #join(talks: boolean): void {
    this.#asks = false;
    this.#isIn = true;
    this.#say();
    this.#update();
    if (talks) {
      void this.#useMicrophone();
    }
  }

  #say(): void {
    const isMuted = !this.#microphone;
    this.#tell({ does: "call", isIn: this.#isIn, isMuted, hasCamera: this.#camera !== undefined });
  }

  #useMicrophone(): Promise<void> {
    return this.#use("microphone", VOICE, async (stream) => {
      const context = new AudioContext({ sampleRate: RATE, latencyHint: "interactive" });
      const from = await record(stream, context);
      this.#tell({ does: "talk", from }, [from]);
      return () => void context.close();
    });
  }

  #useCamera(): Promise<void> {
    const { width, height } = LARGE;
    const frameRate = { ideal: FRAMES_PER_SECOND, max: 30 };
    const video = { width: { ideal: width }, height: { ideal: height }, frameRate };
    return this.#use("camera", { video }, async (stream, isOver) => {
      this.#faces.showOwn(stream);
      this.#filming.run(stream, isOver).catch((reason: unknown) => {
        if (!isOver()) {
          this.#fail("camera", reason);
        }
      });
      return () => this.#faces.showOwn(undefined);
    });
  }

  async #use(
    kind: "microphone" | "camera",
    wish: MediaStreamConstraints,
    start: (stream: MediaStream, isOver: () => boolean) => Promise<() => void>,
  ): Promise<void> {
    const turn = ++this.#turns[kind];
    const isOver = () => turn !== this.#turns[kind];
    let stream: MediaStream | undefined;
    try {
      stream = await navigator.mediaDevices.getUserMedia(wish);
      if (isOver()) {
        stopAll(stream);
        return;
      }
      stream.getTracks()[0]!.addEventListener("ended", () => {
        this.#stop(kind);
        this.onProblem(`Your ${kind} was disconnected`);
      });
      const close = await start(stream, isOver);
      const used = { stream, close };
      if (isOver()) {
        stopAll(stream);
        close();
        return;
      }
      kind === "camera" ? (this.#camera = used) : (this.#microphone = used);
      this.#say();
      this.#update();
    } catch (reason) {
      stopAll(stream);
      if (!isOver()) {
        this.#fail(kind, reason);
      }
    }
  }

  #fail(kind: "microphone" | "camera", reason: unknown): void {
    console.warn(`Can't use the ${kind}:`, reason);
    this.#stop(kind);
    this.onProblem(problemWith(kind, reason));
  }

  #stop(kind: "microphone" | "camera"): void {
    this.#turns[kind]++;
    const used = kind === "camera" ? this.#camera : this.#microphone;
    if (!used) {
      return;
    }
    stopAll(used.stream);
    used.close();
    kind === "camera" ? (this.#camera = undefined) : (this.#microphone = undefined);
    if (this.#isIn) {
      this.#say();
    }
    this.#update();
  }

  #update(): void {
    this.#asks &&= this.#may.joins && this.#hasOthers;
    const isOn = this.#callers.length > 0;
    for (const tile of this.#tiles) {
      tile.hidden = !this.#may.joins;
      tile.querySelector("span")!.textContent = this.#isIn ? "Leave call" : isOn ? "Join call" : "Call";
    }
    const [, listen, talk] = this.#question.querySelectorAll("button");
    // There is nothing to listen to yet.
    listen!.hidden = CAN_TALK && !isOn;
    talk!.textContent = isOn ? "Join with microphone" : "Start with microphone";
    const names = this.#callers.map(({ person }) => this.#nameOf(person) ?? "Someone");
    const [text, about] = this.#question.querySelectorAll<HTMLElement>("strong, small");
    text!.textContent = isOn
      ? `${together(names)} ${names.length > 1 ? "are" : "is"} in a call`
      : "Start a call with everyone here?";
    about!.textContent = this.#warning;
    about!.hidden = this.#warning === "";
    this.#bar.hidden = !this.#isIn;
    const label = (button: HTMLButtonElement, isPressed: boolean, words: string): void => {
      button.ariaPressed = String(isPressed);
      button.title = button.ariaLabel = words;
    };
    const talks = this.#microphone !== undefined;
    label(this.#mute, talks, talks ? "Mute" : "Unmute");
    const shows = this.#camera !== undefined;
    label(this.#show, shows, shows ? "Stop showing your camera" : "Show your camera");
    this.#show.hidden = !CAN_FILM || !this.#may.showsCamera;
    this.onChange();
  }
}
