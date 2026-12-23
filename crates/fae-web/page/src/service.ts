// Signing in to the managed service. For the worker.

import type { Choice, SignIn, ToPage } from "./between.ts";
import { ToClient, type ToServer } from "./messages.ts";
import { VERSION } from "./version.ts";

type Send = (write: (message: ToServer) => void) => void;

export class Service {
  #signIn: SignIn;
  #tell: (message: ToPage) => void;
  #send: Send = () => {};

  constructor(signIn: SignIn, tell: (message: ToPage) => void) {
    this.#signIn = signIn;
    this.#tell = tell;
  }

  get usesCertificate(): boolean {
    return this.#signIn.usesCertificate ?? false;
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
      case ToClient.SIGNED_IN: {
        const token = message.signedIn.token.toUint8Array().slice();
        const desktops = message.signedIn.desktops.map(({ display, name, program }) => ({
          display,
          name,
          program,
        }));
        this.#signIn = { account: "", password: "", token, display: this.#signIn.display };
        const last = this.#signIn.display;
        if (desktops.some(({ display }) => display === last)) {
          this.#open(last!);
        } else {
          this.#signIn.display = undefined;
          this.#tell({ tells: "signed in", token, desktops, hasEnded: last !== undefined });
        }
        return true;
      }
      case ToClient.OPENED_DESKTOP:
        this.#signIn.display = message.openedDesktop;
        this.#tell({ tells: "opened", display: message.openedDesktop });
        return true;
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
        this.#open(input.display);
        break;
      case "begin":
        this.#send((message) => {
          const size = message._initStartDesktop()._initSize();
          size.width = input.width;
          size.height = input.height;
        });
    }
  }

  #open(display: number): void {
    this.#send((message) => (message.openDesktop = display));
  }
}
