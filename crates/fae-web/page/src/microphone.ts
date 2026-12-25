// Lets apps in the desktop hear this person.

import type { ToWorker } from "./between.ts";
import { Device } from "./device.ts";
import { RATE } from "./playing.ts";
import { WORKLETS } from "./sound.ts";

/** The desktop's sound comes out of the speakers next to it. */
export const VOICE: MediaStreamConstraints = {
  audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true },
};

/** Gives what is heard there to a port, 10 ms at a time, until the context is closed. */
export async function record(stream: MediaStream, context: AudioContext): Promise<MessagePort> {
  await context.audioWorklet.addModule(WORKLETS);
  const recorder = new AudioWorkletNode(context, "recorder", {
    numberOfOutputs: 0,
    channelCount: 1,
    channelCountMode: "explicit",
  });
  context.createMediaStreamSource(stream).connect(recorder);
  const { port1, port2 } = new MessageChannel();
  recorder.port.postMessage(port1, [port1]);
  await context.resume();
  return port2;
}

export class Microphone extends Device {
  protected readonly isPossible =
    "AudioEncoder" in globalThis &&
    "AudioWorklet" in globalThis &&
    navigator.mediaDevices !== undefined;
  protected readonly wish = VOICE;
  #tell: (message: ToWorker, transfer?: Transferable[]) => void;
  #context: AudioContext | undefined;

  constructor(tell: (message: ToWorker, transfer?: Transferable[]) => void) {
    super("microphone");
    this.#tell = tell;
  }

  protected async use(stream: MediaStream, isOver: () => boolean): Promise<void> {
    const context = new AudioContext({ sampleRate: RATE, latencyHint: "interactive" });
    this.#context = context;
    const from = await record(stream, context);
    if (!isOver()) {
      this.#tell({ does: "speak", from }, [from]);
    }
  }

  protected override stop(): void {
    void this.#context?.close();
    this.#context = undefined;
  }
}
