// What the cameras of the people in a call see. They are in a corner, and can go to another one.

import type { Caller } from "./between.ts";
import type { Filmed } from "./filming.ts";
import { colorOf } from "./overlay.ts";

/** Where the browser keeps which corner that is. */
const CORNER = "call-corner";

/** Without news for this long, the last picture says nothing any more. */
const OLD = 3000;

/** One person's, as it comes. */
class Face {
  readonly tile = document.createElement("li");
  #canvas = document.createElement("canvas");
  #decoder: VideoDecoder | undefined;
  #last = -1;
  #timer: number | undefined;

  constructor(person: bigint, name: string) {
    this.tile.style.setProperty("--color", colorOf(person));
    this.tile.append(this.#canvas, label(name));
    this.tile.classList.add("waits");
  }

  see({ number, isWhole, data }: Filmed): void {
    // Whatever builds on a picture that isn't there would only be damaged.
    if (!isWhole && (number !== this.#last + 1 || this.#decoder?.state !== "configured")) {
      return;
    }
    this.#last = number;
    if (this.#decoder?.state !== "configured") {
      this.#decoder = new VideoDecoder({
        output: (picture) => this.#draw(picture),
        error: (reason) => console.warn("Can't decode a camera:", reason),
      });
      this.#decoder.configure({ codec: "avc1.42e01f", optimizeForLatency: true });
    }
    const type = isWhole ? "key" : "delta";
    this.#decoder.decode(new EncodedVideoChunk({ type, timestamp: number, data }));
  }

  #draw(picture: VideoFrame): void {
    const { displayWidth: width, displayHeight: height } = picture;
    if (this.#canvas.width !== width || this.#canvas.height !== height) {
      Object.assign(this.#canvas, { width, height });
    }
    this.#canvas.getContext("2d")!.drawImage(picture, 0, 0);
    picture.close();
    this.tile.classList.remove("waits");
    clearTimeout(this.#timer);
    this.#timer = setTimeout(() => this.tile.classList.add("waits"), OLD);
  }

  close(): void {
    clearTimeout(this.#timer);
    if (this.#decoder && this.#decoder.state !== "closed") {
      this.#decoder.close();
    }
    this.tile.remove();
  }
}

function label(name: string): HTMLElement {
  const label = document.createElement("span");
  label.textContent = name;
  return label;
}

export class Faces {
  #list = document.querySelector<HTMLElement>("#callers")!;
  #faces = new Map<bigint, Face>();
  #nameOf: (person: bigint) => string | undefined;
  #own: HTMLElement | undefined;

  constructor(nameOf: (person: bigint) => string | undefined) {
    this.#nameOf = nameOf;
    this.#list.dataset.corner = localStorage.getItem(CORNER) ?? "top right";
    this.#followDrags();
  }

  /** Everyone in the call, also those without a camera. */
  show(callers: Caller[]): void {
    const cameras = callers.filter(({ hasCamera, isYou }) => hasCamera && !isYou);
    for (const [person, face] of this.#faces) {
      if (!cameras.some((caller) => caller.person === person)) {
        face.close();
        this.#faces.delete(person);
      }
    }
    for (const { person, isTalking } of cameras) {
      let face = this.#faces.get(person);
      if (!face) {
        face = new Face(person, this.#nameOf(person) ?? "");
        this.#faces.set(person, face);
        this.#list.prepend(face.tile);
      }
      face.tile.classList.toggle("talks", isTalking);
    }
    this.#own?.classList.toggle("talks", callers.some(({ isYou, isTalking }) => isYou && isTalking));
    this.#list.hidden = this.#list.childElementCount === 0;
  }

  see(person: bigint, filmed: Filmed): void {
    this.#faces.get(person)?.see(filmed);
  }

  /** What this person's camera sees, like in a mirror. */
  showOwn(stream: MediaStream | undefined): void {
    this.#own?.remove();
    this.#own = undefined;
    if (stream) {
      const video = document.createElement("video");
      video.muted = video.playsInline = video.autoplay = true;
      video.srcObject = stream;
      this.#own = document.createElement("li");
      this.#own.className = "own";
      this.#own.append(video, label("You"));
      this.#list.append(this.#own);
    }
    this.#list.hidden = this.#list.childElementCount === 0;
  }

  /** It follows the mouse or finger, and then goes to the nearest corner. */
  #followDrags(): void {
    const list = this.#list;
    let from: { x: number; y: number } | undefined;
    list.addEventListener("pointerdown", (event) => {
      if (event.button === 0) {
        from = { x: event.clientX, y: event.clientY };
        list.setPointerCapture(event.pointerId);
      }
    });
    list.addEventListener("pointermove", ({ clientX, clientY }) => {
      if (from) {
        list.style.translate = `${clientX - from.x}px ${clientY - from.y}px`;
      }
    });
    const drop = (): void => {
      if (from) {
        const { left, top, width, height } = list.getBoundingClientRect();
        const down = top + height / 2 > innerHeight / 2 ? "bottom" : "top";
        const across = left + width / 2 > innerWidth / 2 ? "right" : "left";
        list.dataset.corner = `${down} ${across}`;
        localStorage.setItem(CORNER, list.dataset.corner);
      }
      from = undefined;
      list.style.translate = "";
    };
    list.addEventListener("pointerup", drop);
    list.addEventListener("pointercancel", drop);
  }
}
