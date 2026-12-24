// Lets apps in the desktop see this person.

import type { ToWorker } from "./between.ts";
import { Device } from "./device.ts";
import { ON_THE_WAY, Rate } from "./rate.ts";

/** Larger ones would take much of the connection. The desktop makes them as large as needed. */
const LARGEST = { width: 1280, height: 720 };
const FRAMES_PER_SECOND = 30;

/** How often there is a picture that needs no other, in case the desktop has lost its place. */
const WHOLE = 4000;

/** In browsers whose windows can't do this, the camera nearly stops while the page is hidden. */
declare const MediaStreamTrackProcessor:
  | (new (options: { track: MediaStreamTrack }) => { readable: ReadableStream<VideoFrame> })
  | undefined;

export class Camera extends Device {
  protected readonly isPossible =
    "VideoEncoder" in globalThis && navigator.mediaDevices !== undefined;
  #tell: (message: ToWorker, transfer?: Transferable[]) => void;
  /** What the app wants. */
  #size = LARGEST;
  /** The numbers of the last pictures that went out, and that have arrived. */
  #sent = 0;
  #arrived = 0;
  /** The desktop has none that the next one could build on. */
  #starts = true;

  constructor(tell: (message: ToWorker, transfer?: Transferable[]) => void) {
    super("camera");
    this.#tell = tell;
  }

  protected get wish(): MediaStreamConstraints {
    const { width, height } = this.#size;
    const frameRate = { ideal: FRAMES_PER_SECOND, max: FRAMES_PER_SECOND };
    return { video: { width: { ideal: width }, height: { ideal: height }, frameRate } };
  }

  /** What an app wants. That also comes again after the connection was lost. */
  want(app: string, size: { width: number; height: number }): void {
    this.#startOver();
    const width = Math.min(size.width, LARGEST.width);
    const height = Math.min(size.height, LARGEST.height);
    if (width > 0 && (width !== this.#size.width || height !== this.#size.height)) {
      this.#size = { width, height };
      this.restart();
    }
    this.app = app;
  }

  /** Nobody waits any more for what was on its way. */
  #startOver(): void {
    this.#arrived = this.#sent;
    this.#starts = true;
  }

  /** The desktop has this picture. */
  hasArrived(number: number): void {
    this.#arrived = number;
  }

  protected async use(stream: MediaStream, isOver: () => boolean): Promise<void> {
    let problem: Error | undefined;
    const encoder = new VideoEncoder({
      output: (picture) => {
        const data = new Uint8Array(picture.byteLength);
        picture.copyTo(data);
        const isWhole = picture.type === "key";
        this.#tell({ does: "film", number: ++this.#sent, isWhole, data }, [data.buffer]);
      },
      error: (reason) => (problem = reason),
    });
    this.#startOver();
    const rate = new Rate(performance.now());
    let configured = "";
    let lastWhole = 0;
    try {
      for await (const frame of pictures(stream)) {
        try {
          if (problem) {
            throw problem;
          }
          if (isOver()) {
            return;
          }
          const now = performance.now();
          const behind = this.#sent - this.#arrived + encoder.encodeQueueSize;
          rate.follow(behind, now);
          if (behind >= ON_THE_WAY) {
            continue;
          }
          const size = within(frame.displayWidth, frame.displayHeight);
          const wanted = `${size.width} ${size.height} ${rate.share}`;
          const isNew = configured !== wanted;
          if (isNew) {
            configured = wanted;
            encoder.configure({
              codec: "avc1.42e01f",
              ...size,
              bitrate: rate.bits(size.width * size.height),
              framerate: FRAMES_PER_SECOND,
              latencyMode: "realtime",
              avc: { format: "annexb" },
            });
          }
          const keyFrame = isNew || this.#starts || now - lastWhole > WHOLE;
          if (keyFrame) {
            lastWhole = now;
            this.#starts = false;
          }
          encoder.encode(frame, { keyFrame });
        } finally {
          frame.close();
        }
      }
    } finally {
      if (encoder.state !== "closed") {
        encoder.close();
      }
    }
  }
}

/** Not larger than the largest, in the same shape, with even sides. */
function within(width: number, height: number): { width: number; height: number } {
  const [long, short] = [LARGEST.width, LARGEST.height];
  const [across, down] = width < height ? [short, long] : [long, short];
  const scale = Math.min(1, across / width, down / height);
  const even = (side: number) => Math.max(2, Math.round((side * scale) / 2) * 2);
  return { width: even(width), height: even(height) };
}

async function* pictures(stream: MediaStream): AsyncGenerator<VideoFrame> {
  if (typeof MediaStreamTrackProcessor === "function") {
    const track = stream.getVideoTracks()[0]!;
    const reader = new MediaStreamTrackProcessor({ track }).readable.getReader();
    try {
      for (;;) {
        const { done, value } = await reader.read();
        if (done) {
          return;
        }
        yield value;
      }
    } finally {
      void reader.cancel();
    }
  }
  const video = document.createElement("video");
  video.muted = video.playsInline = true;
  video.srcObject = stream;
  await video.play();
  while (stream.active) {
    await new Promise<unknown>((resolve) => {
      video.requestVideoFrameCallback(resolve);
      // Hidden pages get no more than this.
      setTimeout(resolve, 1000);
    });
    yield new VideoFrame(video, { timestamp: Math.round(performance.now() * 1000) });
  }
}
