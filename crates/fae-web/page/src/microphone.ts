// Lets apps in the desktop hear this person: only while one records, and only after a yes.

import type { ToWorker } from "./between.ts";
import { RATE } from "./playing.ts";
import { WORKLETS } from "./sound.ts";

/** Whether this browser can do it. */
const CAN_RECORD =
  "AudioEncoder" in globalThis &&
  "AudioWorklet" in globalThis &&
  navigator.mediaDevices !== undefined;

const ON = "Turn off microphone";
const OFF = "Turn on microphone";

export class Microphone {
  #button = document.querySelector<HTMLButtonElement>("#microphone")!;
  #question = document.querySelector<HTMLElement>("#recorder")!;
  #tell: (message: ToWorker, transfer?: Transferable[]) => void;
  /** The app that records now, if any. */
  #app = "";
  /** What this person has said to each app. That is forgotten with the page. */
  #answers = new Map<string, boolean>();
  #stream: MediaStream | undefined;
  #context: AudioContext | undefined;
  /** Counts what was turned on and off, because browsers take a while for that. */
  #turn = 0;
  /** The question has come or gone. */
  onChange = (): void => {};
  onProblem = (_reason: string): void => {};

  constructor(tell: (message: ToWorker, transfer?: Transferable[]) => void) {
    this.#tell = tell;
    const [no, yes] = this.#question.querySelectorAll("button");
    no!.addEventListener("click", () => this.#answer(false));
    yes!.addEventListener("click", () => this.#answer(true));
    this.#button.addEventListener("click", () => this.#answer(!this.#answers.get(this.#app)));
  }

  /** Whether an app waits for an answer. */
  get asks(): boolean {
    return this.#app !== "" && !this.#answers.has(this.#app);
  }

  /** Empty once none records any more. */
  set app(app: string) {
    this.#app = CAN_RECORD ? app : "";
    // Names come from the desktop, and can't be markup.
    this.#question.querySelector("strong")!.textContent = app;
    this.#update();
  }

  #answer(isAllowed: boolean): void {
    this.#answers.set(this.#app, isAllowed);
    this.#update();
  }

  #update(): void {
    const isOn = this.#app !== "" && this.#answers.get(this.#app) === true;
    if (isOn !== (this.#context !== undefined)) {
      isOn ? void this.#start() : this.#stop();
    }
    this.#button.hidden = this.#app === "" || this.asks;
    this.#button.ariaPressed = String(isOn);
    this.#button.title = this.#button.ariaLabel = isOn ? ON : OFF;
    this.onChange();
  }

  async #start(): Promise<void> {
    const turn = ++this.#turn;
    const context = new AudioContext({ sampleRate: RATE, latencyHint: "interactive" });
    this.#context = context;
    try {
      // The desktop's sound comes out of the speakers next to it.
      const audio = { echoCancellation: true, noiseSuppression: true, autoGainControl: true };
      const stream = await navigator.mediaDevices.getUserMedia({ audio });
      if (turn !== this.#turn) {
        stopAll(stream);
        return;
      }
      this.#stream = stream;
      for (const track of stream.getTracks()) {
        track.addEventListener("ended", () => this.#fail("Your microphone was disconnected"));
      }
      await context.audioWorklet.addModule(WORKLETS);
      if (turn !== this.#turn) {
        return;
      }
      const recorder = new AudioWorkletNode(context, "recorder", {
        numberOfOutputs: 0,
        channelCount: 1,
        channelCountMode: "explicit",
      });
      context.createMediaStreamSource(stream).connect(recorder);
      const { port1, port2 } = new MessageChannel();
      recorder.port.postMessage(port1, [port1]);
      this.#tell({ does: "speak", from: port2 }, [port2]);
      await context.resume();
    } catch (reason) {
      if (turn === this.#turn) {
        const name = reason instanceof DOMException ? reason.name : "";
        this.#fail(
          name === "NotAllowedError"
            ? "Your browser blocks the microphone. Allow it in the settings for this site"
            : name === "NotFoundError"
              ? "No microphone was found"
              : "The microphone couldn’t be used",
        );
      }
    }
  }

  #stop(): void {
    this.#turn++;
    stopAll(this.#stream);
    void this.#context?.close();
    this.#stream = this.#context = undefined;
  }

  #fail(reason: string): void {
    this.onProblem(reason);
    this.#answer(false);
  }
}

function stopAll(stream: MediaStream | undefined): void {
  stream?.getTracks().forEach((track) => track.stop());
}
