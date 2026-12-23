// What the page and its worker say to each other.

/** What the person does. */
export type Press = { does: "key" | "button"; code: number; down: boolean };

/** The schema says what these mean. */
export type Character = { code: number; level: number; character: number };

export type Input =
  | Press
  | { does: "learn"; characters: Character[] }
  | { does: "write"; text: string }
  | { does: "point" | "scroll"; x: number; y: number }
  | { does: "resize"; width: number; height: number }
  /** Only the owner can do these. */
  | { does: "allow"; person: bigint; control: boolean }
  | { does: "remove"; person: bigint }
  | { does: "paste"; text: string }
  | { does: "ask for control" }
  | { does: "clear drawings" }
  | { does: "draw"; starts: boolean; points: Place[] };

/** Someone who is connected. */
export type Person = {
  number: bigint;
  name: string;
  access: "watching" | "control" | "owner";
  isYou: boolean;
  asksForControl: boolean;
  /** A JPEG. Empty if there is none. */
  picture: Uint8Array;
};

/** In pixels of the desktop. */
export type Place = { x: number; y: number };

/** A part of what someone draws over the desktop. */
export type Line = { person: bigint; starts: boolean; points: Place[] };

/** The schema says what these mean. */
export type Shown = {
  cleared: bigint[];
  lines: Line[];
  pointers: { person: bigint; place: Place }[];
};

export type Proof = Uint8Array | string;

/** One that the managed service has. */
export type OwnDesktop = { display: number; name: string; program: string };

/** How someone signs in to the managed service. */
export type SignIn = {
  account: string;
  password: string;
  /** Instead of those, from before. */
  token: Uint8Array;
  /** The page's address, to sign in with the organization's provider. */
  returnTo?: string;
  /** What the provider has added to it. */
  response?: string;
  /** They are who their certificate says. Browsers only send one over a WebSocket. */
  usesCertificate?: boolean;
  /** From Kerberos. */
  ticket?: Uint8Array;
  /** The desktop to open without asking, if it is still there. */
  display?: number;
};

/** For the managed service: an answer to its question, and the desktop to open or start. */
export type Choice =
  | { does: "answer"; text: string }
  | { does: "open"; display: number }
  | { does: "begin"; width: number; height: number };

export type ToWorker =
  | {
      does: "start";
      canvas: OffscreenCanvas;
      address: string;
      /** What may let this page in, in the order to try. A text is a password. */
      proofs: Proof[];
      /** Instead of proofs, if this is the managed service. */
      signIn?: SignIn;
      /** Whether to connect again by itself. */
      comesBack: boolean;
    }
  | Choice
  | Input;

export type ToPage =
  | { tells: "connected"; title: string; token: Uint8Array }
  | { tells: "size"; width: number; height: number }
  | { tells: "color"; isFull: boolean }
  | { tells: "people"; people: Person[] }
  | { tells: "shown"; shown: Shown }
  /** In the desktop. */
  | { tells: "copied"; text: string }
  /** Something this person tried isn't allowed. */
  | { tells: "blocked"; reason: string }
  /** The next three are from the managed service. */
  | { tells: "question"; text: string; isSecret: boolean }
  | {
      tells: "signed in";
      token: Uint8Array;
      desktops: OwnDesktop[];
      /** The one that the person had isn't there anymore. */
      hasEnded: boolean;
    }
  | { tells: "opened"; display: number }
  | { tells: "sign in at"; address: string }
  /** None hides it. */
  | { tells: "cursor"; image: Blob | undefined; x: number; y: number }
  /** It connects again by itself. */
  | { tells: "lost" }
  /** Another proof can help if the desktop refused these. */
  | { tells: "ended"; reason: string; isRefused: boolean };
