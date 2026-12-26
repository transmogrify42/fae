// Signing in, at a service or at a desktop's own port. For the worker.

import type { Choice, SignIn, Spot, ToPage } from "./between.ts";
import { ToClient, type ToServer } from "./messages.ts";
import { VERSION } from "./version.ts";

type Send = (write: (message: ToServer) => void) => void;

export class Service {
  #signIn: SignIn;
  #tell: (message: ToPage) => void;
  #send: Send = () => {};
  #hasOpened = false;

  /** The server with the person's desktop can't be reached for now. */
  isAway = false;

  constructor(signIn: SignIn, tell: (message: ToPage) => void) {
    this.#signIn = signIn;
    this.#tell = tell;
  }

  /** What proves who this is, once they have signed in. */
  get token(): Uint8Array {
    return this.#signIn.token;
  }

  /** Starts on a new connection. */
  begin(send: Send): void {
    this.#send = send;
    const {
      account,
      token,
      returnTo = "",
      response = "",
      usesCertificate = false,
      ticket = new Uint8Array(),
    } = this.#signIn;
    send((message) => {
      const signIn = message._initSignIn();
      signIn.version = VERSION;
      signIn.account = account;
      signIn._initToken(token.length).copyBuffer(token);
      signIn.returnTo = returnTo;
      signIn.response = response;
      signIn.usesCertificate = usesCertificate;
      signIn._initTicket(ticket.length).copyBuffer(ticket);
    });
  }

  /** Whether this message was for signing in. */
  handle(message: ToClient): boolean {
    switch (message.which()) {
      case ToClient.QUESTION: {
        const { text, isSecret } = message.question;
        const { password } = this.#signIn;
        if (isSecret && password !== "") {
          // The page has asked for it already. It is only right once.
          this.#signIn = { ...this.#signIn, password: "" };
          this.#send((message) => (message.answer = password));
        } else {
          this.#tell({ tells: "question", text, isSecret });
        }
        return true;
      }
      case ToClient.SIGN_IN_AT:
        this.#tell({ tells: "sign in at", address: message.signInAt });
        return true;
      case ToClient.GO_TO:
        this.#tell({ tells: "go to", port: message.goTo });
        return true;
      case ToClient.SIGNED_IN: {
        const token = message.signedIn.token.toUint8Array().slice();
        const desktops = message.signedIn.desktops.map(({ server, display, name, program }) => ({
          server,
          display,
          name,
          program,
        }));
        const missing = message.signedIn.missing.map((name) => name);
        const pools = message.signedIn.pools.map((name) => name);
        const { spot } = this.#signIn;
        this.#signIn = { account: "", password: "", token, spot };
        const isIt = ({ server, display }: Spot) =>
          server === spot?.server && display === spot.display;
        this.isAway = this.#hasOpened && missing.includes(spot?.server ?? "");
        if (this.isAway) {
          return true;
        } else if (spot && desktops.some(isIt)) {
          this.#open(spot);
        } else {
          this.#signIn.spot = undefined;
          const hasEnded = spot !== undefined && !missing.includes(spot.server);
          this.#tell({ tells: "signed in", token, desktops, missing, pools, hasEnded });
        }
        return true;
      }
      case ToClient.WAITING:
        this.#tell({ tells: "waiting", text: message.waiting });
        return true;
      case ToClient.OPENED_DESKTOP:
        this.#opened({ server: "", display: message.openedDesktop });
        return true;
      case ToClient.OPENED_DESKTOP_ON: {
        const { server, display } = message.openedDesktopOn;
        this.#opened({ server, display });
        return true;
      }
      default:
        return false;
    }
  }

  /** What the person has decided in the page. */
  hear(input: Choice): void {
    switch (input.does) {
      case "answer":
        this.#send((message) => (message.answer = input.text));
        break;
      case "open":
        this.#open(input.spot);
        break;
      case "begin":
        this.#send((message) => {
          const desktop = message._initStartDesktop();
          desktop.pool = input.pool;
          const size = desktop._initSize();
          size.width = input.width;
          size.height = input.height;
        });
    }
  }

  #opened(spot: Spot): void {
    this.#hasOpened = true;
    this.#signIn.spot = spot;
    this.#tell({ tells: "opened", token: this.#signIn.token, spot });
  }

  #open({ server, display }: Spot): void {
    this.#send((message) => {
      if (server === "") {
        message.openDesktop = display;
      } else {
        const spot = message._initOpenDesktopOn();
        spot.server = server;
        spot.display = display;
      }
    });
  }
}
