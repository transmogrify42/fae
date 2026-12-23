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
  | { does: "paste"; text: string };

/** Someone who is connected. */
export type Person = {
  number: bigint;
  name: string;
  access: "watching" | "control" | "owner";
  isYou: boolean;
};

export type Proof = Uint8Array | string;

export type ToWorker =
  | {
      does: "start";
      canvas: OffscreenCanvas;
      address: string;
      /** What may let this page in, in the order to try. A text is a password. */
      proofs: Proof[];
      /** Whether to connect again by itself. */
      comesBack: boolean;
    }
  | Input;

export type ToPage =
  | { tells: "connected"; title: string; token: Uint8Array }
  | { tells: "size"; width: number; height: number }
  | { tells: "color"; isFull: boolean }
  | { tells: "people"; people: Person[] }
  /** In the desktop. */
  | { tells: "copied"; text: string }
  /** Something this person tried isn't allowed. */
  | { tells: "blocked"; reason: string }
  /** None hides it. */
  | { tells: "cursor"; image: Blob | undefined; x: number; y: number }
  /** It connects again by itself. */
  | { tells: "lost" }
  /** Another proof can help if the desktop refused these. */
  | { tells: "ended"; reason: string; isRefused: boolean };
