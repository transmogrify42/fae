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
  | { does: "resize"; width: number; height: number };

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
  /** None hides it. */
  | { tells: "cursor"; image: Blob | undefined; x: number; y: number }
  /** It connects again by itself. */
  | { tells: "lost" }
  /** Another proof can help if the desktop refused these. */
  | { tells: "ended"; reason: string; isRefused: boolean };
