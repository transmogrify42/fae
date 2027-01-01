// What the page and its worker say to each other.

import type { Filmed } from "./filming.ts";

/** What the person does. */
export type Press = { does: "key" | "button"; code: number; down: boolean };

/** Places are in pixels, and can be between two. */
export type Finger = { does: "finger"; number: number; x: number; y: number; down: boolean };

/** `near` is false once it has gone away. */
export type Stylus = {
  does: "stylus";
  x: number;
  y: number;
  /** From 0 to 1. */
  pressure: number;
  /** In degrees. */
  tiltX: number;
  tiltY: number;
  rotation: number;
  near: boolean;
  down: boolean;
  eraser: boolean;
  /** The lowest bit is the one that opens menus. */
  buttons: number;
};

/** The schema says what these mean. */
export type Pad = {
  does: "play";
  number: number;
  isThere: boolean;
  buttons: number;
  /** The left stick to the right and down, and then the right one. */
  axes: [number, number, number, number];
  triggers: [number, number];
};

export type Shake = { number: number; slow: number; fast: number; millis: number };

/** Someone in the call. */
export type Caller = {
  person: bigint;
  isYou: boolean;
  isMuted: boolean;
  hasCamera: boolean;
  isTalking: boolean;
};

export type Character = { code: number; level: number; character: number };

export type Input =
  | Press
  | Finger
  | Stylus
  | Pad
  | { does: "learn"; characters: Character[] }
  | { does: "write"; text: string }
  | { does: "point" | "scroll"; x: number; y: number }
  | { does: "resize"; width: number; height: number; percent: number }
  /** Only the owner can do these. */
  | { does: "allow"; person: bigint; control: boolean }
  | { does: "remove"; person: bigint }
  /** What was copied on the person's computer. */
  | { does: "offer"; things: Blob[]; number: number; pastes: boolean }
  /** About the clipboard history. */
  | { does: "clippings"; about: string; data: Uint8Array<ArrayBuffer> }
  | { does: "ask for control" }
  | { does: "draw"; on: Surface; line: Stroke }
  | { does: "erase"; on: Surface; mark: Mark }
  | { does: "undo" | "clear"; on: Surface }
  | { does: "point on the board"; place: Place }
  | { does: "light"; place: Place; radius: number }
  | { does: "point as"; look: Look }
  | { does: "fit everyone"; isOn: boolean }
  /** In kilobits per second. Zero for none. */
  | { does: "limit"; rate: number }
  | { does: "video"; ideal: number; most: number }
  | { does: "use less data"; isOn: boolean }
  | { does: "listen"; isOn: boolean }
  | { does: "call"; isIn: boolean; isMuted: boolean; hasCamera: boolean }
  | { does: "ask for quality" }
  | { does: "make a code"; reached: string }
  | {
      does: "say";
      text: string;
      /** Zero for none, like the next one. */
      replyTo: bigint;
      changes: bigint;
      image: Uint8Array;
    }
  | { does: "react"; message: bigint; emoji: string; isOn: boolean }
  /** Deletes it. */
  | { does: "unsay"; message: bigint }
  | { does: "type in the chat" }
  /** Of an agent. */
  | { does: "stop answer"; message: bigint }
  | { does: "decide"; message: bigint; choice: string }
  /** In the desktop. Empty for the home folder. */
  | { does: "list"; folder: string }
  /** An empty folder is the one for downloads. */
  | { does: "upload"; files: File[]; folder: string }
  /** Reading what is in it can take a while. The page chooses a key below zero. */
  | { does: "upload folder"; key: number; name: string; folder: string }
  | { does: "fill folder"; key: number; is: Item["is"] }
  | { does: "download"; path: string; size: number }
  | ({ does: "export video" } & Film)
  | { does: "stop copying" | "pause copying" | "resume copying"; key: number }
  | { does: "record"; isOn: boolean }
  /** How much of its past the desktop keeps. Zero stops that. */
  | { does: "remember"; minutes: number }
  | { does: "list recordings" }
  | { does: "delete recording"; id: string }
  /** Empty names mean all recordings and all apps. */
  | { does: "search recordings"; recording: string; words: string; only: Only }
  | ({ does: "ask about recording" } & Question)
  | { does: "stop asking" };

/** Whether the desktop is recorded now, and what this person may do about it. */
export type Recording = {
  /** Who started it. Empty if nobody has. */
  by: string;
  /** How many minutes of its past the desktop keeps. Zero for none. */
  remembers: number;
  mayRecord: boolean;
  mayWatch: boolean;
  /** The most that `remembers` can be. */
  mostRemembered: number;
};

/** One that can be watched. */
export type Recorded = {
  id: string;
  /** Of the desktop. */
  title: string;
  by: string;
  /** In seconds since 1970. */
  started: number;
  /** How long it is. */
  milliseconds: number;
  bytes: number;
  /** It still goes on. */
  isOn: boolean;
  /** It is what a desktop remembers of its past. */
  isMemory: boolean;
};

/** Where someone is in a recording. All times are in milliseconds since it started. */
export type Watched = {
  /** What was before is forgotten. */
  start: number;
  at: number;
  end: number;
  isPlaying: boolean;
  isOn: boolean;
  /** It waits for the desktop. */
  isBusy: boolean;
};

/** For an agent, about a part of a recording, or about all of them if it has no name. */
export type Question = {
  number: number;
  agent: string;
  recording: string;
  /** Both in milliseconds since the recording started. */
  since: number;
  until: number;
  /** What this person's clock said when it started, or says now if it is about all of them. */
  clock: string;
  text: string;
};

/** Where a search has found something. */
export type Moment = {
  recording: string;
  /** In milliseconds since the recording started. */
  at: number;
  app: string;
  title: string;
  /** The line with the words. Empty if they are in the name or the title. */
  text: string;
  /** Of that line, in pixels of the desktop then. */
  place: { x: number; y: number; width: number; height: number };
};

/** Which app was in front since then. */
export type Stretch = {
  /** In milliseconds since the recording started. */
  at: number;
  /** Empty if none was. */
  app: string;
  title: string;
  /** What the app is for, in a word or two. Empty if it doesn't say. */
  kind: string;
};

/** In how many percent of the seconds people did something. In between, nobody did anything. */
export type Busy = { since: number; until: number; percent: number };

/** What someone wants to see: one app, or all that are for something. Empty means all of them. */
export type Only = { app: string; kind: string };

/** What the person does with the recording that they watch. */
export type Watching =
  | { does: "watch"; canvas: OffscreenCanvas; recording: string }
  /** A moment before the end if it is negative. */
  | { does: "seek"; at: number }
  | { does: "run"; isPlaying: boolean; speed: number }
  /** Shows a small picture of this time. */
  | { does: "peek"; at: number }
  | { does: "stop watching" };

/** Something in a folder that someone uploads: a file, another folder, or why it is left out. */
export type Item = { name: string; is: File | Item[] | string };

/** A part of a recording that someone wants as a video, in milliseconds since it started. */
export type Film = { recording: string; name: string; since: number; until: number };

/** A file on its way to the desktop or from there, or a folder with everything in it. */
export type Transfer = {
  key: number;
  name: string;
  isUpload: boolean;
  /** Something that was printed in the desktop. */
  isPrint: boolean;
  /** Both in bytes. */
  size: number;
  bytes: number;
  /** How much of the video is done while the desktop still makes it. */
  percent?: number;
  state: "waiting" | "going" | "paused" | "done" | "failed";
  /** Why it failed, or the folder in the desktop that it is in now. */
  text: string;
};

export type Folder = {
  path: string;
  /** Why it can't be shown, or empty. */
  problem: string;
  entries: Entry[];
};

export type Entry = {
  name: string;
  isFolder: boolean;
  /** In bytes. */
  size: number;
  /** In seconds since 1970. */
  changed: number;
};

/** Someone who is connected. */
export type Person = {
  number: bigint;
  name: string;
  access: "watching" | "control" | "owner";
  isYou: boolean;
  asksForControl: boolean;
  /** A program that people can talk to in the chat. */
  isAgent: boolean;
  /** A JPEG. Empty if there is none. */
  picture: Uint8Array;
};

/** What someone has written there. */
export type Said = {
  /** Later ones are higher. */
  number: bigint;
  person: bigint;
  name: string;
  text: string;
  /** In seconds since 1970. */
  time: number;
  isYou: boolean;
  /** Zero for none. */
  replyTo: bigint;
  hasChanged: boolean;
  /** Deleted. The rest is empty. */
  isGone: boolean;
  reactions: { emoji: string; names: string[]; isYours: boolean }[];
  /** Empty if the page has it already, or it is too old. */
  image: Uint8Array;
  hasImage: boolean;
  /** Not there if a person wrote it. */
  answer?: Answer;
};

/** In pixels of the desktop. */
export type Place = { x: number; y: number };

/** In the order that the schema has. */
export const TOOLS = ["pen", "marker", "arrow", "rectangle", "oval", "text"] as const;
export type Tool = (typeof TOOLS)[number];

/** How the others see someone's pointer, also in the schema's order. */
export const LOOKS = ["name", "arrow", "dot"] as const;
export type Look = (typeof LOOKS)[number];

/** How far an agent is, in the schema's order. */
export const STATES = ["working", "done", "failed", "stopped"] as const;
export type State = (typeof STATES)[number];

/** More about a message from an agent. It changes while the agent works. */
export type Answer = {
  state: State;
  /** What it has done, or is doing. */
  steps: { title: string; state: State }[];
  /** What it wants to do, once someone allows it. */
  permission?: {
    title: string;
    /** Such as the whole command. Empty for those who can't decide. */
    detail: string;
    choices: { id: string; name: string; isYes: boolean }[];
  };
  /** Whether this person can stop it and answer it. */
  mayDecide: boolean;
};

/** Where people draw. */
export type Surface = "desktop" | "board";

/** The size of the whiteboard, as in the protocol. */
export const BOARD = { width: 1920, height: 1080 };

/** One drawing. */
export type Mark = { person: bigint; number: number };

/** A part of what someone draws. */
export type Line = Mark & {
  starts: boolean;
  tool: Tool;
  points: Place[];
  /** Only for that tool, and how high a line of it is. */
  text: string;
  size: number;
};

/** What this person draws. */
export type Stroke = Omit<Line, "person">;

/** The largest desktop that nobody has to shrink. All zero if nobody else is there. */
export type Fit = { width: number; height: number; isOn: boolean };

/** Everything but a circle is darker. Without a radius there is no light. */
export type Light = { person: bigint; place: Place; radius: number };

/** The schema says what these mean. */
export type Shown = {
  cleared: bigint[];
  lines: Line[];
  undone: bigint[];
  erased: Mark[];
  pointers: { person: bigint; place: Place; look: Look }[];
  light: Light | undefined;
};

/** In the schema's order. */
export const LIMITS = ["nothing", "connection", "person"] as const;

/** How the picture has arrived since the last time that the page asked. */
export type Quality = {
  /** How long the desktop took to answer, in milliseconds. */
  delay: number;
  framesPerSecond: number;
  /** How many of the desktop's pictures this person hasn't seen, from 0 to 1. */
  dropped: number;
  kilobitsPerSecond: number;
  /** What keeps it from being better. */
  limit: (typeof LIMITS)[number];
  isOnGpu: boolean;
  /** How busy the desktop's computer and its GPUs are. One is all, and less than zero unknown. */
  processor: number;
  graphics: number;
};

/** One that someone can open. */
export type OwnDesktop = Spot & { name: string; program: string };

/** Where a desktop is. The server is empty without a gateway. */
export type Spot = { server: string; display: number };

/** How someone signs in. */
export type SignIn = {
  account: string;
  password: string;
  /** Instead of those, from before. */
  token: Uint8Array;
  /** The page's address, to sign in with the organization's provider. */
  returnTo?: string;
  /** What the provider has added to it. */
  response?: string;
  /** They are who their certificate says. */
  usesCertificate?: boolean;
  /** From Kerberos. */
  ticket?: Uint8Array;
  /** The desktop to open without asking, if it is still there. */
  spot?: Spot;
};

/** An answer to a question, and the desktop to open or start. */
export type Choice =
  | { does: "answer"; text: string }
  | { does: "open"; spot: Spot }
  | { does: "begin"; width: number; height: number; pool: string };

export type ToWorker =
  | {
      does: "start";
      canvas: OffscreenCanvas;
      address: string;
      /** What may let this page in, in the order to try. */
      proofs: Uint8Array[];
      /** Instead of those, if the person signs in. */
      signIn?: SignIn;
      /** Whether the browser's certificate matters. It only sends one over a WebSocket. */
      showsCertificate: boolean;
      /** Whether to connect again by itself. */
      comesBack: boolean;
    }
  /** The video element has begun. */
  /** Where the desktop's sound goes. */
  | { does: "play to"; speaker: MessagePort }
  /** Where the microphone's comes from. */
  | { does: "speak"; from: MessagePort }
  /** A picture from the camera. */
  | ({ does: "film" } & Filmed)
  /** For the call: the same two things, for the others in it. */
  | { does: "talk"; from: MessagePort }
  | ({ does: "show face" } & Filmed)
  | Choice
  | Watching
  | Input;

export type ToPage =
  | { tells: "connected"; title: string; token: Uint8Array; sizeStays: boolean }
  | { tells: "size"; width: number; height: number }
  | { tells: "color"; isFull: boolean }
  | { tells: "people"; people: Person[] }
  | { tells: "shown"; on: Surface; shown: Shown }
  | { tells: "may use the board"; isAllowed: boolean }
  | { tells: "fit"; fit: Fit }
  | { tells: "quality"; quality: Quality }
  | { tells: "may chat"; isAllowed: boolean }
  | { tells: "may listen"; isAllowed: boolean }
  /** For another device. The link is empty if the network can't reach the desktop. */
  | { tells: "code"; link: string; squares: Uint8Array }
  /** The desktop shows only this app. `icon` is a PNG file, or empty if it is still the same. */
  | { tells: "app"; title: string; icon: Uint8Array<ArrayBuffer> }
  /** The app in the desktop that records. Empty if none does, or this person may not speak. */
  | { tells: "wants the microphone"; app: string }
  /** The same for the camera, with the size that the app wants. */
  | { tells: "wants the camera"; app: string; width: number; height: number }
  /** The desktop has this picture of the camera. */
  | { tells: "filmed"; number: number }
  | { tells: "may call"; joins: boolean; showsCamera: boolean }
  /** Everyone in the call. */
  | { tells: "callers"; callers: Omit<Caller, "isYou">[] }
  | { tells: "face"; person: bigint; filmed: Filmed }
  /** The desktop has this picture for the call. */
  | { tells: "face arrived"; number: number }
  /** Someone in the call needs a picture that needs no other. */
  | { tells: "wants a face" }
  | ({ tells: "shake" } & Shake)
  /** Whether the desktop makes any sound now. */
  | { tells: "sound"; isPlaying: boolean }
  | { tells: "typing"; people: bigint[] }
  | { tells: "said"; said: Said[] }
  /** In the desktop. */
  | { tells: "copied"; things: Blob[]; number: number }
  | { tells: "clippings"; about: string; data: Uint8Array<ArrayBuffer> }
  | { tells: "may copy files"; canSend: boolean; canGet: boolean; canPause: boolean; canExport: boolean }
  | { tells: "folder"; folder: Folder }
  | { tells: "copying"; transfer: Transfer }
  /** From the desktop, or something that was printed there. */
  | { tells: "downloaded" | "printed"; name: string; file: Blob }
  /** Something this person tried isn't allowed. */
  | { tells: "blocked"; reason: string }
  /** The next three are from the managed service. */
  | { tells: "question"; text: string; isSecret: boolean }
  | {
      tells: "signed in";
      token: Uint8Array;
      desktops: OwnDesktop[];
      /** The servers that can't be reached. The person could have desktops there too. */
      missing: string[];
      /** The kinds of desktops that the person can start. Empty if there is only one. */
      pools: string[];
      /** The one that the person had isn't there anymore. */
      hasEnded: boolean;
    }
  /** A new desktop takes longer than usual. */
  | { tells: "waiting"; text: string }
  | { tells: "recording"; recording: Recording }
  | { tells: "recordings"; recordings: Recorded[] }
  | { tells: "found moments"; words: string; moments: Moment[] }
  /** What an agent says to a question, all of it until now. */
  | { tells: "answered"; number: number; text: string; isDone: boolean; problem: string }
  /** All that are known by now, and the icons of new ones. */
  | {
      tells: "watched apps";
      stretches: Stretch[];
      icons: { app: string; picture: Uint8Array }[];
      busy: Busy[];
    }
  | { tells: "watched peek"; at: number; picture: ImageBitmap }
  /** With the recording that this person watches, or with all of them. */
  | { tells: "recording problem"; reason: string }
  | { tells: "watching"; now: Watched }
  /** What follows starts from nothing. */
  | { tells: "watched over" }
  | { tells: "watched size"; width: number; height: number }
  | { tells: "watched shown"; shown: Shown }
  | { tells: "watched people"; people: Pick<Person, "number" | "name">[] }
  /** From the administrator. */
  | { tells: "announcement"; text: string }
  /** With the server, for its owner. The title is empty once it is over. */
  | { tells: "problem"; title: string; text: string; command: string }
  | { tells: "opened"; token: Uint8Array; spot: Spot }
  | { tells: "sign in at"; address: string }
  /** The person signs in at this port of the same computer instead. */
  | { tells: "go to"; port: number }
  /** None hides it. */
  | { tells: "cursor"; image: Blob | undefined; x: number; y: number }
  /** It connects again by itself. */
  | { tells: "lost" }
  /** Another proof can help if the desktop refused these. */
  | { tells: "ended"; reason: string; isRefused: boolean };
