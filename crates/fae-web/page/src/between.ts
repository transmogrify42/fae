// What the page and its worker say to each other.

/** What the person does. */
export type Press = { does: "key" | "button"; code: number; down: boolean };

/** The schema says what these mean. */
export type Character = { code: number; level: number; character: number };

export type Input =
  | Press
  | { does: "learn"; characters: Character[] }
  | { does: "point" | "scroll"; x: number; y: number }
  | { does: "resize"; width: number; height: number };

export type ToWorker =
  | {
      does: "start";
      canvas: OffscreenCanvas;
      address: string;
      secrets: Uint8Array[];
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
  | { tells: "ended"; reason: string };
