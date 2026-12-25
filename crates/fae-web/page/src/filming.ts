// Sends what a camera sees, for apps in the desktop or for the others in a call.

import { ON_THE_WAY, Rate } from "./rate.ts";

type Size = { width: number; height: number };

/** One picture, as H.264. */
export type Filmed = { number: number; isWhole: boolean; data: Uint8Array };

/** In browsers whose windows can't do this, the camera nearly stops while the page is hidden. */
declare const MediaStreamTrackProcessor:
  | (new (options: { track: MediaStreamTrack }) => { readable: ReadableStream<VideoFrame> })
  | undefined;

export const CAN_FILM = "VideoEncoder" in globalThis && navigator.mediaDevices !== undefined;

/** How often there is a picture that needs no other, in case the desktop has lost its place. In
 * milliseconds. */
const WHOLE = 4000;

export class Filming {
  /** Pictures are never larger than this. */
  largest: Size;
  #framesPerSecond: number;
  #send: (filmed: Filmed) => void;
  /** The numbers of the last pictures that went out, and that have arrived. */
  #sent = 0;
  #arrived = 0;
  /** Nobody has one that the next one could build on. */
  #starts = true;

  constructor(
    largest: Size,
    framesPerSecond: number,
    send: (filmed: Filmed) => void,
  ) {
    this.largest = largest;
    this.#framesPerSecond = framesPerSecond;
    this.#send = send;
  }

  /** Nobody waits any more for what was on its way. */
  startOver(): void {
    this.#arrived = this.#sent;
    this.#starts = true;
  }

  /** The next picture may not need any other. */
  sendWhole(): void {
    this.#starts = true;
  }

  /** The desktop has this picture. */
  hasArrived(number: number): void {
    this.#arrived = number;
  }

  async run(stream: MediaStream, isOver: () => boolean): Promise<void> {
    let problem: Error | undefined;
    const encoder = new VideoEncoder({
      output: (picture) => {
        const data = new Uint8Array(picture.byteLength);
        picture.copyTo(data);
        this.#send({ number: ++this.#sent, isWhole: picture.type === "key", data });
      },
      error: (reason) => (problem = reason),
    });
    this.startOver();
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
          const size = within(frame.displayWidth, frame.displayHeight, this.largest);
          const wanted = `${size.width} ${size.height} ${rate.share}`;
          const isNew = configured !== wanted;
          if (isNew) {
            configured = wanted;
            encoder.configure({
              codec: "avc1.42e01f",
              ...size,
              bitrate: rate.bits(size.width * size.height),
              framerate: this.#framesPerSecond,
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
function within(width: number, height: number, largest: Size): Size {
  const [long, short] = [largest.width, largest.height];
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
