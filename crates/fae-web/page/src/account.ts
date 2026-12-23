// Signing in to the managed service, which can give people several desktops. For the page.

import type { OwnDesktop, ToWorker } from "./between.ts";
import type { Form } from "./form.ts";

/** What brings someone back after the page is loaded again. It is gone with the tab, because
 * others may use this browser too. */
const KEPT = "signed in";

/** Which sign-in at the provider this tab has started. */
const LEFT = "signing in";

type Kept = { token: Uint8Array; display?: number };

export class Account {
  #form: Form;
  #say: (status: string) => void;
  #tell: (message: ToWorker) => void;
  #token = new Uint8Array();

  constructor(form: Form, say: (status: string) => void, tell: (message: ToWorker) => void) {
    this.#form = form;
    this.#say = say;
    this.#tell = tell;
  }

  /** What the person has from before. */
  static recall(): Kept | undefined {
    const kept = sessionStorage.getItem(KEPT);
    if (kept === null) {
      return undefined;
    }
    const { token, display } = JSON.parse(kept) as { token: number[]; display?: number };
    return { token: Uint8Array.from(token), display };
  }

  static forget(): void {
    sessionStorage.removeItem(KEPT);
  }

  /** Goes to the page of the organization's provider. */
  static leaveFor(address: string): void {
    const { protocol, searchParams } = new URL(address);
    if (protocol === "https:" || protocol === "http:") {
      // With SAML it has another name on the way there.
      const state = searchParams.get("state") ?? searchParams.get("RelayState");
      sessionStorage.setItem(LEFT, state ?? "");
      location.assign(address);
    }
  }

  /** Fae's own client on this computer, if it has started the sign-in that this page's address is
   * the answer to. */
  static findClient(): { number: string; address: string } | undefined {
    const { search, pathname } = location;
    const state = new URLSearchParams(search).get("state") ?? "";
    const [, port, number] = /^(\d{1,5})\.(\d{6})\./.exec(state) ?? [];
    if (!port || !number) {
      return undefined;
    }
    history.replaceState(null, "", pathname);
    return {
      number: `${number.slice(0, 3)} ${number.slice(3)}`,
      address: `http://localhost:${port}/${search}`,
    };
  }

  /** What the provider has sent the person back with. Undefined if they don't come from there, and
   * empty if this browser hasn't sent them. Then someone else could have made the link, to get
   * them into the wrong account. */
  static comeBack(): string | undefined {
    const { search } = location;
    const state = new URLSearchParams(search).get("state");
    if (state === null) {
      return undefined;
    }
    const isRight = state !== "" && state === sessionStorage.getItem(LEFT);
    sessionStorage.removeItem(LEFT);
    history.replaceState(null, "", location.pathname);
    return isRight ? search.slice(1) : "";
  }

  /** The person has this desktop now. */
  opened(display: number): void {
    sessionStorage.setItem(KEPT, JSON.stringify({ token: [...this.#token], display }));
  }

  /** Asks what the server wants to know. */
  answer(question: string, isSecret: boolean): void {
    this.#say("");
    // A second question is usually a code. Password managers leave it alone if it isn't.
    this.#form.ask([{ label: question, isSecret, kind: "one-time-code" }], "Continue", ([text]) => {
      this.#say("Signing in\u2026");
      this.#tell({ does: "answer", text: text! });
    });
  }

  /** Opens the only desktop, or starts the first one. Asks if there are several, or if the one
   * that the person had has ended. They may have wanted that. */
  choose(token: Uint8Array, desktops: OwnDesktop[], hasEnded: boolean): void {
    this.#token = new Uint8Array(token);
    if (desktops.length === 0 && !hasEnded) {
      this.#start();
    } else if (desktops.length === 1 && !hasEnded) {
      this.#open(desktops[0]!);
    } else {
      const what = desktops.length > 0 ? " Choose a desktop." : "";
      this.#say(hasEnded ? `Your desktop has closed.${what}` : what.trim());
      this.#form.choose(
        [
          ...desktops.map(({ display, name, program }) => ({
            text: name || `Desktop ${display}`,
            about: program,
          })),
          { text: "New desktop", about: "" },
        ],
        (index) => (desktops[index] ? this.#open(desktops[index]) : this.#start()),
      );
    }
  }

  #open({ display }: OwnDesktop): void {
    this.#say("Opening your desktop\u2026");
    this.#tell({ does: "open", display });
  }

  #start(): void {
    this.#say("Starting your desktop\u2026");
    this.#tell({ does: "begin", width: innerWidth, height: innerHeight });
  }
}
