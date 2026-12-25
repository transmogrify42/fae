// Lets apps in the desktop use this person's microphone or camera: only while one needs it, and
// only after a yes.

export type Kind = "microphone" | "camera";

export abstract class Device {
  readonly kind: Kind;
  #button: HTMLButtonElement;
  #question: HTMLElement;
  /** The app that needs it now, if any. */
  #app = "";
  /** What this person has said to each app. That is forgotten with the page. */
  #answers = new Map<string, boolean>();
  #isOn = false;
  /** Counts what was turned on and off, because browsers take a while for that. */
  #turn = 0;
  #stream: MediaStream | undefined;
  /** The question has come or gone. */
  onChange = (): void => {};
  onProblem = (_reason: string): void => {};

  constructor(kind: Kind) {
    this.kind = kind;
    this.#button = document.querySelector<HTMLButtonElement>(`button.${kind}`)!;
    this.#question = document.querySelector<HTMLElement>(`#${kind}`)!;
    const [no, yes] = this.#question.querySelectorAll("button");
    no!.addEventListener("click", () => this.#answer(false));
    yes!.addEventListener("click", () => this.#answer(true));
    this.#button.addEventListener("click", () => this.#answer(!this.#isOn));
  }

  /** Whether this browser can use it. */
  protected abstract readonly isPossible: boolean;
  protected abstract readonly wish: MediaStreamConstraints;

  /** Uses it. `isOver` says whether that has stopped meanwhile. */
  protected abstract use(stream: MediaStream, isOver: () => boolean): Promise<void>;

  protected stop(): void {}

  /** Whether an app waits for an answer. */
  get asks(): boolean {
    return this.#app !== "" && !this.#answers.has(this.#app);
  }

  /** Empty once none needs it any more. */
  set app(app: string) {
    this.#app = this.isPossible ? app : "";
    // Names come from the desktop, and can't be markup.
    this.#question.querySelector("strong")!.textContent = app;
    this.#update();
  }

  /** Something about how to use it has changed. */
  protected restart(): void {
    if (this.#isOn) {
      this.#end();
      void this.#start();
    }
  }

  #answer(isAllowed: boolean): void {
    this.#answers.set(this.#app, isAllowed);
    this.#update();
  }

  #update(): void {
    const isOn = this.#app !== "" && this.#answers.get(this.#app) === true;
    if (isOn !== this.#isOn) {
      this.#isOn = isOn;
      isOn ? void this.#start() : this.#end();
    }
    this.#button.hidden = this.#app === "" || this.asks;
    this.#button.ariaPressed = String(isOn);
    this.#button.title = this.#button.ariaLabel = `Turn ${isOn ? "off" : "on"} ${this.kind}`;
    this.onChange();
  }

  async #start(): Promise<void> {
    const turn = ++this.#turn;
    const isOver = () => turn !== this.#turn;
    try {
      const stream = await navigator.mediaDevices.getUserMedia(this.wish);
      if (isOver()) {
        stopAll(stream);
        return;
      }
      this.#stream = stream;
      for (const track of stream.getTracks()) {
        track.addEventListener("ended", () => this.#fail(`Your ${this.kind} was disconnected`));
      }
      await this.use(stream, isOver);
    } catch (reason) {
      if (!isOver()) {
        console.warn(`Can't use the ${this.kind}:`, reason);
        this.#fail(problemWith(this.kind, reason));
      }
    }
  }

  #end(): void {
    this.#turn++;
    stopAll(this.#stream);
    this.#stream = undefined;
    this.stop();
  }

  #fail(reason: string): void {
    this.onProblem(reason);
    this.#answer(false);
  }
}

/** Says why it doesn't work. */
export function problemWith(kind: Kind, reason: unknown): string {
  const name = reason instanceof DOMException ? reason.name : "";
  return name === "NotAllowedError"
    ? `Your browser blocks the ${kind}. Allow it in the settings for this site`
    : name === "NotFoundError"
      ? `No ${kind} was found`
      : `The ${kind} couldn’t be used`;
}

export function stopAll(stream: MediaStream | undefined): void {
  stream?.getTracks().forEach((track) => track.stop());
}
