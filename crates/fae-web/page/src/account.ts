// Signing in, at a service with several desktops or at a desktop's own port. For the page.

import type { OwnDesktop, Spot, ToWorker } from "./between.ts";
import type { Form } from "./form.ts";

/** What brings someone back after the page is loaded again. It is gone with the tab, because
 * others may use this browser too. */
const KEPT = "signed in";

/** Which sign-in at the provider this tab has started. */
const LEFT = "signing in";

/** The desktop that someone wanted before another page sent them here to sign in. */
const WANTED = "wanted";

/** Set while someone signs in for the console. */
export const TO_CONSOLE = "to console";

type Kept = { token: Uint8Array; spot?: Spot };

export class Account {
  #form: Form;
  #say: (status: string) => void;
  #tell: (message: ToWorker) => void;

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
    const { token, spot } = JSON.parse(kept) as { token: number[]; spot?: Spot };
    return { token: Uint8Array.from(token), spot };
  }

  /** Someone who came from the console to sign in goes back there. Returns whether they do. */
  static returnsToConsole(token: Uint8Array): boolean {
    if (sessionStorage.getItem(TO_CONSOLE) === null) {
      return false;
    }
    sessionStorage.removeItem(TO_CONSOLE);
    sessionStorage.setItem(KEPT, JSON.stringify({ token: [...token] }));
    location.assign("/console");
    return true;
  }

  /** Whether a desktop's own page has sent the person here, because the provider only knows this
   * address. Remembers which desktop that is. */
  static isSent(): boolean {
    const wanted = new URLSearchParams(location.search).get("open");
    if (wanted === null) {
      return false;
    }
    sessionStorage.setItem(WANTED, wanted);
    history.replaceState(null, "", location.pathname);
    return true;
  }

  static wanted(): Spot | undefined {
    const wanted = sessionStorage.getItem(WANTED);
    sessionStorage.removeItem(WANTED);
    return wanted === null ? undefined : { server: "", display: Number(wanted) };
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
  opened(token: Uint8Array, spot: Spot): void {
    sessionStorage.setItem(KEPT, JSON.stringify({ token: [...token], spot }));
  }

  /** Asks what the server wants to know. */
  answer(question: string, isSecret: boolean): void {
    this.#say("");
    // A second question is usually a code. Password managers leave it alone if it isn't.
    this.#form.ask([{ label: question.replace(/:\s*$/, ""), isSecret, kind: "one-time-code" }], "Continue", ([text]) => {
      this.#say("Signing in\u2026");
      this.#tell({ does: "answer", text: text! });
    });
  }

  /** Says why the person doesn't have their desktop yet. */
  wait(why: string): void {
    this.#say(why);
  }

  /** Opens the only desktop, or starts the first one. Asks if there are several of them or several
   * kinds, or if the one that the person had has ended. They may have wanted that. Also asks if it isn't sure that they
   * have none, because a server is missing. */
  choose(desktops: OwnDesktop[], missing: string[], pools: string[], hasEnded: boolean): void {
    const kinds = pools.length === 0 ? [""] : pools;
    const isClear = missing.length === 0 && kinds.length === 1 && !hasEnded;
    if (isClear && desktops.length === 0) {
      this.#start(kinds[0]!);
    } else if (isClear && desktops.length === 1 && !desktops[0]!.name.includes("/")) {
      this.#open(desktops[0]!);
    } else {
      const away = missing.join(", ");
      const what = [
        hasEnded && "Your desktop has closed.",
        away && `Can\u2019t reach ${away} right now. Your desktops there aren\u2019t in the list.`,
        desktops.length + kinds.length > 1 && "Choose a desktop.",
      ];
      this.#say(what.filter(Boolean).join(" "));
      this.#form.choose(
        [
          ...desktops.map(({ server, display, name, program }) => ({
            text: name || `Desktop ${display}`,
            about: server ? `${program} on ${server}` : program,
          })),
          ...kinds.map((kind) =>
            kinds.length === 1
              ? { text: "New desktop", about: "" }
              : { text: kind, about: "New desktop" },
          ),
        ],
        (index) => (desktops[index] ? this.#open(desktops[index]) : this.#start(kinds[index - desktops.length]!)),
      );
    }
  }

  #open({ server, display }: OwnDesktop): void {
    this.#say("Opening your desktop\u2026");
    this.#tell({ does: "open", spot: { server, display } });
  }

  #start(pool: string): void {
    this.#say("Starting your desktop\u2026");
    this.#tell({ does: "begin", width: innerWidth, height: innerHeight, pool });
  }
}
