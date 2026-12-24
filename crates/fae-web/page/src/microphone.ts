// Lets apps in the desktop hear this person.

import type { ToWorker } from "./between.ts";
import { Device } from "./device.ts";
import { RATE } from "./playing.ts";
import { WORKLETS } from "./sound.ts";

export class Microphone extends Device {
  protected readonly isPossible =
    "AudioEncoder" in globalThis &&
    "AudioWorklet" in globalThis &&
    navigator.mediaDevices !== undefined;
  // The desktop's sound comes out of the speakers next to it.
  protected readonly wish = {
    audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true },
  };
  #tell: (message: ToWorker, transfer?: Transferable[]) => void;
  #context: AudioContext | undefined;

  constructor(tell: (message: ToWorker, transfer?: Transferable[]) => void) {
    super("microphone");
    this.#tell = tell;
  }

  protected async use(stream: MediaStream, isOver: () => boolean): Promise<void> {
    const context = new AudioContext({ sampleRate: RATE, latencyHint: "interactive" });
    this.#context = context;
    await context.audioWorklet.addModule(WORKLETS);
    if (isOver()) {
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
  }

  protected override stop(): void {
    void this.#context?.close();
    this.#context = undefined;
  }
}
