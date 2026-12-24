// A code that the owner scans with another device, to go on there.

import type { Input } from "./between.ts";
import * as dialog from "./dialog.ts";

/** The light squares that cameras want around it. */
const MARGIN = 4;

export class AnotherDevice {
  #window = document.querySelector<HTMLDialogElement>("#another-device")!;
  #picture = this.#window.querySelector("img")!;
  #copy = this.#window.querySelector<HTMLButtonElement>(".copy")!;
  #tell: (input: Input) => void;
  /** Where this page has reached the desktop, or empty if that wasn't over the network. */
  #reached: string;
  #link = "";
  onClose = (): void => {};

  constructor(reached: string, tell: (input: Input) => void) {
    this.#reached = reached;
    this.#tell = tell;
    this.#copy.addEventListener("click", async () => {
      await navigator.clipboard.writeText(this.#link);
      this.#copy.textContent = "Copied";
    });
    dialog.setUp(this.#window, () => this.onClose());
  }

  /** A code works once and not for long, so this gets a new one each time. */
  open(): void {
    this.#window.dataset.state = "waiting";
    this.#copy.textContent = "Copy link";
    this.#tell({ does: "make a code", reached: this.#reached });
    this.#window.showModal();
  }

  close(): void {
    this.#window.close();
  }

  show(link: string, squares: Uint8Array): void {
    this.#link = link;
    // Without a secret, it leads to where people sign in.
    this.#window.dataset.state =
      link === "" ? "unreachable" : link.includes("#") ? "secret" : "open";
    this.#picture.src = draw(squares);
  }
}

/** Returns the address of a picture with one pixel for each square. */
function draw(squares: Uint8Array): string {
  const side = Math.sqrt(squares.length);
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = side + 2 * MARGIN;
  const context = canvas.getContext("2d")!;
  context.fillStyle = "#fff";
  context.fillRect(0, 0, canvas.width, canvas.height);
  context.fillStyle = "#000";
  squares.forEach((square, index) => {
    if (square !== 0) {
      context.fillRect(MARGIN + (index % side), MARGIN + Math.floor(index / side), 1, 1);
    }
  });
  return canvas.toDataURL();
}
