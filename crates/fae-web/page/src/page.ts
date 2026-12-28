// The page with the desktop. A worker does everything but this.

import {
  BOARD,
  type Finger,
  type Look,
  type Person,
  type Place,
  type Press,
  type Shown,
  type SignIn,
  type Stylus,
  type ToPage,
  type ToWorker,
} from "./between.ts";
import { Account } from "./account.ts";
import { Board } from "./board.ts";
import { Call } from "./call.ts";
import { Camera } from "./camera.ts";
import { Chat } from "./chat.ts";
import { Clipboard, isPaste } from "./clipboard.ts";
import { ClipboardSettings } from "./clipboard-settings.ts";
import { Desk, type Told } from "./clippings.ts";
import { Files } from "./files.ts";
import { Form, type Other } from "./form.ts";
import { Gamepads } from "./gamepads.ts";
import * as island from "./island.ts";
import * as side from "./side.ts";
import { BUTTONS, KEYS } from "./keys.ts";
import { Keeping } from "./keeping.ts";
import { KINDS, TYPES } from "./face.ts";
import { Layout } from "./layout.ts";
import { colorOf, Overlay } from "./overlay.ts";
import { type Paper, Pen } from "./pen.ts";
import { People } from "./people.ts";
import { print, save } from "./save.ts";
import { AnotherDevice } from "./another-device.ts";
import { Recordings } from "./recordings.ts";
import { Settings } from "./settings.ts";
import { Microphone } from "./microphone.ts";
import { Sound } from "./sound.ts";
import { Strip } from "./strip.ts";
import * as theme from "./theme.ts";
import { SoftKeys } from "./softkeys.ts";
import { Fingers, stylus } from "./touch.ts";
import { Pinch, View } from "./view.ts";
import { Writer } from "./writer.ts";

/** What the page's address ends with: what lets someone in, and then the hash of the desktop's
 * certificate, which only the browser can check. `fae tunnel` has none. */
const SECRET = 16;
const PROOF = SECRET + 32;

/** Where the page keeps what lets it come back. Only pages from the same desktop see it. */
const TOKEN = "token";

/** And how the others see this person's pointer. */
const LOOK = "pointer";

/** How long the window's size has to stay the same before the desktop gets it. */
const SETTLED = 150;

/** How often the desktop hears about keys and buttons that are still down. */
const STILL_DOWN = 200;

/** How long to show what isn't allowed. */
const NOTICE = 6000;

// Before the first picture of the page, so that nobody sees the other one flash.
theme.setUp();

const IS_MAC = navigator.platform.startsWith("Mac");

/** What only some browsers have. */
interface Extras {
  keyboard?: {
    lock?(): Promise<void>;
    getLayoutMap?(): Promise<ReadonlyMap<string, string>>;
  };
}

let canvas = document.querySelector("canvas")!;
/** Shows through where the canvas has holes. */
let moving: HTMLVideoElement | undefined;
/** Has the keyboard, because input methods only write into something like this. */
const writing = document.querySelector("textarea")!;
/** Covers the desktop while there is something to say. */
const cover = document.querySelector("main")!;
/** Nobody can reach the desktop while the cover is there. */
const screen = document.querySelector<HTMLElement>("#screen")!;
const status = document.querySelector("main [role=status]")!;
const notice = document.querySelector("aside")!;
const announcement = document.querySelector<HTMLElement>("#announcement")!;
announcement.querySelector("button")!.addEventListener("click", () => {
  announcement.hidden = true;
  writing.focus();
});
/** What the administrator wants people to read before they sign in. */
const banner = document.querySelector("article");
const form = new Form(document.querySelector<HTMLFormElement>("section > form")!);

/** Without encryption this is `fae tunnel`. */
const isTunnel = location.protocol === "http:";

/** Whether people can sign in here. Otherwise this is `fae tunnel`. */
const isService = "service" in document.documentElement.dataset;

/** Whether they do. A link needs that only once it doesn't work any more. */
let signsIn = false;

/** None while there is no connection, and none coming. */
let worker: Worker | undefined;

function tell(message: ToWorker, transfer: Transferable[] = []): void {
  worker?.postMessage(message, transfer);
}

/** Whether there is a desktop, and this event isn't for something over it. */
function isActive(event?: Event): boolean {
  // While a window is open, nothing may have the keyboard, such as after a button is gone.
  const isElsewhere =
    event &&
    (island.has(event.target) ||
      side.has(event.target) ||
      writer.has(event.target) ||
      softKeys.has(event.target) ||
      document.querySelector("dialog[open]"));
  return cover.hidden === true && !isElsewhere;
}

const clipboard = new Clipboard();
const account = new Account(form, (text) => (status.textContent = text), tell);
const overlay = new Overlay(document.querySelector("figure")!, false);
const board = new Board();
const writer = new Writer();
/** What someone can do about the others is there while there are any. */
const hanging = document.querySelector<HTMLElement>("#island")!;
const faces = island.find<HTMLButtonElement>("#faces");
/** What someone has opened there. */
let open: "list" | undefined;
/** What it shows for a moment, and until when. */
let news: { about: "chat" | "board"; timer: number } | undefined;
/** The part of the window that the desktop gets. */
let room = { left: 0, top: 0, width: innerWidth, height: innerHeight };

/** Gives it the shape that fits now. */
function shape(change = (): void => {}): void {
  island.reshape(() => {
    change();
    // Someone alone only sees it when they look for it.
    const isLookedFor = isActive() && island.isWanted();
    const asking = devices.find((device) => device.asks);
    chat.hasOthers = people.hasOthers;
    if (!people.hasOthers || pen.isUp) {
      open = undefined;
    }
    hanging.hidden = !people.hasOthers && !open && !news && !pen.isUp && !asking && !call.asks && !isLookedFor;
    faces.ariaExpanded = String(open === "list");
    if (call.asks) {
      island.setShape("call");
    } else if (pen.isUp) {
      island.setShape("pen");
    } else if (open) {
      island.setShape(open);
    } else if (asking) {
      island.setShape(asking.kind);
    } else if (people.hasQuestion) {
      island.setShape("question");
    } else if (news) {
      island.setShape("said");
    } else if (!people.hasOthers) {
      island.setShape("alone");
    } else {
      island.setShape(island.isAway() ? "line" : "faces");
    }
  });
  if (side.isOpen() && !chat.isUseful) {
    side.close();
  }
  side.isOpen() ? chat.open() : chat.close();
  // Its style shows the number.
  chat.unread > 0 ? (faces.dataset.unread = String(chat.unread)) : delete faces.dataset.unread;
  for (const button of toChat) {
    button.hidden = !chat.isUseful;
    button.querySelector("span")!.textContent = chat.unread > 0 ? `Chat (${chat.unread})` : "Chat";
  }
  if (isActive()) {
    showTitle();
  }
  offerKeys();
  const now = people.hasOthers ? island.strip() : 0;
  const { left, width, height } = side.room();
  const free = { left, top: now, width, height: height - now };
  if ((["left", "top", "width", "height"] as const).some((edge) => free[edge] !== room[edge])) {
    room = free;
    board.place();
    place();
    fitDesktop();
  }
}

function show(what: typeof open): void {
  if (what !== open) {
    shape(() => (open = what));
    if (!what) {
      takeKeyboard();
    }
  }
}

function openChat(): void {
  show(undefined);
  side.open(closeChat, say);
  shape();
}

function closeChat(): void {
  side.close();
  shape();
  takeKeyboard();
}

side.setUp(shape, closeChat, say);
side.find("#chat").addEventListener("keydown", (event) => {
  if (event.key === "Escape") {
    side.isOver() ? closeChat() : takeKeyboard();
  }
});

/** Gives the keyboard back to what is behind the panel. */
function takeKeyboard(): void {
  if (isActive()) {
    board.isOpen ? board.focus() : writing.focus();
  }
}

island.setUp((hasChosen) => {
  // Someone who hides it wants to see that.
  if (hasChosen && island.isHidden()) {
    show(undefined);
  }
  shape();
});
faces.addEventListener("click", () => show(open ? undefined : "list"));
hanging.addEventListener("keydown", (event) => {
  if (event.key === "Escape") {
    show(undefined);
    pen.putDown();
    takeKeyboard();
  }
  undoes(event);
});

/** Whether this is the shortcut that undoes, and there is something of this person's. */
function undoes(event: KeyboardEvent): boolean {
  const isUndo = event.code === "KeyZ" && (IS_MAC ? event.metaKey : event.ctrlKey);
  if (!isUndo || !pen.isUp || !surface().hasLines(people.you)) {
    return false;
  }
  event.preventDefault();
  paper.undo();
  return true;
}

const people = new People(island.find, tell);
const toChat = document.querySelectorAll<HTMLButtonElement>(".to-chat");
const chat = new Chat(
  <Kind extends HTMLElement>(what: string) => document.querySelector<Kind>(what)!,
  {
    face: (person, name, isAgent) => people.faceOf(person, name, isAgent),
    names: () => people.names,
    nameOf: (person) => people.nameOf(person),
    you: () => people.yourName,
    isOwner: () => people.isOwner,
  },
  tell,
  say,
  closeChat,
);
const said = island.find("#said");
for (const button of [...toChat, said]) {
  button.addEventListener("click", () => {
    // The desktop doesn't hear when these go up.
    letGo();
    button === said && news?.about === "board" ? openBoard() : openChat();
  });
}

/** Shows what someone has just done, for a moment. */
function showNews(about: "chat" | "board"): void {
  island.showNews(shape);
  stopNews();
  const timer = setTimeout(() => {
    stopNews();
    shape();
  }, NOTICE);
  news = { about, timer };
  shape();
}

function stopNews(): void {
  clearTimeout(news?.timer);
  news = undefined;
}

const settings = new Settings(IS_MAC ? "Control-Command-F" : "Ctrl+Alt+Enter", tell);
settings.onResize = () => {
  people.stopFitting();
  fitDesktop();
};
settings.onFullScreen = () => void switchFullScreen();
settings.onClose = takeKeyboard;
const anotherDevice = new AnotherDevice(
  // Through SSH, the address is only this computer.
  isTunnel ? "" : `fae://${location.hostname}:${location.port || 443}`,
  tell,
);
anotherDevice.onClose = takeKeyboard;
settings.onCode = () => anotherDevice.open();

const recordings = new Recordings(tell);
recordings.onClose = takeKeyboard;
recordings.onSettings = openSettings;
recordings.onProblem = say;
settings.onRecordings = () => recordings.open();

const sound = new Sound(tell);
settings.onSound = (isWanted) => (sound.isWanted = isWanted);

const microphone = new Microphone(tell);
const camera = new Camera(tell);
const devices = [microphone, camera];
for (const device of devices) {
  device.onChange = shape;
  device.onProblem = say;
}

function openSettings(): void {
  // The desktop doesn't hear when these go up.
  letGo();
  show(undefined);
  settings.open();
}
people.onSettings = openSettings;

const call = new Call(island.find, (person) => people.nameOf(person), tell);
call.onChange = () => {
  sound.isInCall = call.isIn;
  shape();
};
call.onProblem = say;
for (const button of document.querySelectorAll(".to-call")) {
  button.addEventListener("click", () => {
    // The desktop doesn't hear when these go up.
    letGo();
    // The panel goes from one shape to the next only once.
    call.press();
    show(undefined);
  });
}

const files = new Files(tell);
files.isReady = () => cover.hidden === true;
files.onClose = takeKeyboard;
const toFiles = document.querySelectorAll<HTMLElement>(".to-files");
for (const button of toFiles) {
  button.addEventListener("click", () => {
    // The desktop doesn't hear when these go up.
    letGo();
    show(undefined);
    files.open();
  });
}
const strip = new Strip();
strip.onClose = takeKeyboard;
strip.onProblem = say;
strip.onPaste = (card) => ask(() => keeping.paste(card, (things) => offer(things, true)));
const desk = new Desk((about, data) => tell({ does: "clippings", about: JSON.stringify(about), data }));
const keeping = new Keeping(desk);
const clipboardSettings = new ClipboardSettings(keeping);
clipboardSettings.onClose = takeKeyboard;
clipboardSettings.onClear = () => ask(() => keeping.clear());
keeping.onProblem = say;
keeping.onChange = () => {
  strip.show(keeping.history, keeping.state);
  clipboardSettings.show();
  shape(() => {
    for (const button of toClipboard) {
      button.hidden = !keeping.history;
    }
  });
};

/** Says why if it doesn't work. */
function ask(what: () => Promise<unknown> | undefined): void {
  what()?.catch((reason: Error) => say(reason.message));
}

/** How many things the desktop was offered. */
let offers = 0;

/** The desktop can have these if an app there pastes. */
function offer(things: Blob[], isFromHistory: boolean): void {
  const number = ++offers;
  tell({ does: "offer", things, number, pastes: isFromHistory });
  if (isFromHistory) {
    const kinds = things.map(({ type }) => KINDS.find((kind) => TYPES[kind] === type)!);
    desk.say({ does: "pasteOffer", number, kinds });
  } else {
    keeping.offered(number, things);
  }
}

function hearClippings(told: Told, data: Uint8Array<ArrayBuffer>): void {
  switch (told.tells) {
    case "rules":
      keeping.follow(told.rules);
      break;
    case "changed":
      keeping.changed();
      break;
    case "copied":
      keeping.copied(told.number, told.source, data);
      break;
    case "pasted":
      keeping.pasted(told.number);
      break;
    default:
      desk.hear(told, data);
  }
}

function openStrip(): void {
  if (keeping.history && people.canControl) {
    // The desktop doesn't hear when these go up.
    letGo();
    show(undefined);
    pen.putDown();
    strip.open();
  }
}
settings.onClipboard = () => clipboardSettings.open();
document.querySelector("#clipboard-keys")!.textContent =
  `${IS_MAC ? "Control-Command-V" : "Ctrl+Alt+V"} shows what you copied`;
const toClipboard = document.querySelectorAll<HTMLElement>(".to-clipboard, #to-clipboard");
for (const button of document.querySelectorAll(".to-clipboard")) {
  button.addEventListener("click", openStrip);
}

document.querySelector("#alone .settings")!.addEventListener("click", openSettings);
people.onAnswer = () => shape();

/** Where people draw now. */
function surface(): Overlay {
  return board.isOpen ? board.overlay : overlay;
}

const where = (): "board" | "desktop" => (board.isOpen ? "board" : "desktop");

/** How high the letters are that people write, in pixels of the desktop and of the whiteboard. */
const LETTERS = { desktop: 24, board: 32 };

const paper: Paper = {
  draw(stroke) {
    tell({ does: "draw", on: where(), line: stroke });
    surface().draw({ person: people.you, ...stroke });
  },
  write(place) {
    // The click only ends the last one.
    if (writer.finish()) {
      return;
    }
    const [size, area] = board.isOpen
      ? [BOARD, board.area]
      : [desktop, canvas.getBoundingClientRect()];
    const letters = LETTERS[where()];
    writer.ask(place, size, area, letters, (at, text) => pen.write(at, text, letters));
  },
  erase(place) {
    // On the whiteboard, everyone may erase everything.
    const isAnyones = board.isOpen || people.isOwner;
    const mark = surface().find(place, isAnyones ? undefined : people.you);
    if (mark) {
      tell({ does: "erase", on: where(), mark });
      surface().erase(mark);
    }
  },
  light(light) {
    tell({ does: "light", ...light });
    overlay.light({ person: people.you, ...light });
  },
  undo() {
    tell({ does: "undo", on: where() });
    surface().undo(people.you);
  },
  clear() {
    tell({ does: "clear", on: where() });
    surface().clear(people.isOwner ? 0n : people.you);
  },
};
const pen = new Pen(paper);
pen.onChange = () => {
  writer.finish();
  if (!pen.isUp && board.isOpen) {
    board.isOpen = false;
    takeKeyboard();
  }
  shape(offerTools);
};
writer.onClose = takeKeyboard;

const clearing = {
  list: island.find("#list .clear"),
  pen: island.find<HTMLButtonElement>("#pen .clear"),
};
/** Clearing the whiteboard for everyone needs a second click, because nothing brings it back. */
let isSure: number | undefined;

/** Only offers what there is something for. */
function offerTools(): void {
  const { isOwner, you } = people;
  clearing.list.hidden = !overlay.canClear(isOwner, you);
  // It keeps its place, so that the tools don't move while someone draws.
  clearing.pen.disabled = !surface().canClear(isOwner, you);
  clearing.pen.textContent = isSure === undefined ? "Clear" : "Clear everything?";
  island.find<HTMLButtonElement>("#undo").disabled = !surface().hasLines(you);
  island.find("#save").hidden = !board.isOpen;
  document
    .querySelectorAll<HTMLElement>(".to-board")
    .forEach((button) => (button.hidden = !board.isAllowed));
}
overlay.onChange = board.overlay.onChange = () => shape(offerTools);

clearing.list.addEventListener("click", () => paper.clear());
clearing.pen.addEventListener("click", () => {
  const needsSure = board.isOpen && people.isOwner && isSure === undefined;
  clearTimeout(isSure);
  isSure = undefined;
  if (needsSure) {
    isSure = setTimeout(() => {
      isSure = undefined;
      shape(offerTools);
    }, NOTICE);
  } else {
    paper.clear();
    // It goes out with the drawings.
    pen.shine();
  }
  shape(offerTools);
});
island.find("#draw").addEventListener("click", () => pen.take(true));
document
  .querySelectorAll(".to-board")
  .forEach((button) => button.addEventListener("click", openBoard));

function openBoard(): void {
  letGo();
  stopNews();
  board.isOpen = true;
  pen.take(false);
  board.focus();
}

function showDrawings(on: "board" | "desktop", shown: Shown): void {
  if (on === "desktop") {
    overlay.show(shown);
    if (shown.light) {
      pen.loseLight();
    }
    return;
  }
  const isNews = board.show(shown);
  const [line] = shown.lines;
  const name = line && people.nameOf(line.person);
  if (isNews && name !== undefined) {
    chat.preview(people.faceOf(line!.person, name, false), name, "is using the whiteboard");
    showNews("board");
  }
}

function decode(text: string): Uint8Array | undefined {
  try {
    const plain = atob(text.replaceAll("-", "+").replaceAll("_", "/"));
    return Uint8Array.from(plain, (letter) => letter.charCodeAt(0));
  } catch {
    return undefined;
  }
}

function encode(bytes: Uint8Array): string {
  return btoa(String.fromCharCode(...bytes));
}

/** What may let this page in. The link goes first, so that nobody else can use it later. */
function secrets(): Uint8Array[] {
  const proof = decode(location.hash.slice(1));
  const link = proof && [SECRET, PROOF].includes(proof.length) ? proof.subarray(0, SECRET) : undefined;
  const token = decode(localStorage.getItem(TOKEN) ?? "");
  return [link, token].filter((secret) => secret !== undefined && secret.length > 0) as Uint8Array[];
}

// The window.

let title = "Fae";
/** The title of the app, if the desktop shows only one and that has a window. */
let app = "";
let isLost = false;
let isFullColor = true;
let desktop = { width: 0, height: 0 };

function showTitle(): void {
  document.title =
    (chat.unread > 0 ? `(${chat.unread}) ` : "") +
    (isLost ? "Reconnecting - " : "") +
    (app || title) +
    (people.canControl ? "" : " (watching)") +
    (isFullColor ? "" : " (reduced color)");
}

const icon = document.querySelector<HTMLLinkElement>("link[rel=icon]")!;
const ownIcon = icon.href;

function showIcon(address: string): void {
  URL.revokeObjectURL(icon.href);
  icon.href = address;
}

const view = new View();

/** How far down in the window the last finger was. Someone who opens the keyboard writes there. */
let touched = 0;

function reveal(): void {
  touched -= view.reveal(touched, softKeys.edge);
  place();
}

/** Shows the desktop as large as the window allows, without changing its shape. */
function place(): void {
  const { width, height } = desktop;
  if (width === 0 || height === 0) {
    return;
  }
  let scale = Math.min(room.width / width, room.height / height);
  // Desktops have even sizes. Pixels stay sharp if one row or column of the window is empty.
  for (const own of [1, 1 / devicePixelRatio]) {
    const isClose = (side: number, room: number): boolean => Math.abs(room - side * own) < 2;
    if (isClose(width, room.width) && isClose(height, room.height) && scale > own) {
      scale = own;
    }
  }
  // The keyboard of a phone can cover some of it.
  const uncovered = Math.min(room.height, softKeys.edge - room.top);
  const area = view.place(desktop, scale, { ...room, height: uncovered });
  for (const { style } of moving ? [canvas, moving] : [canvas]) {
    style.width = `${area.width}px`;
    style.height = `${area.height}px`;
    style.left = `${area.left}px`;
    style.top = `${area.top}px`;
  }
  overlay.place(canvas.style, desktop);
}

function fitDesktop(): void {
  const { density } = settings;
  const { width, height } = settings.size ?? {
    width: Math.floor(room.width * density),
    height: Math.floor(room.height * density),
  };
  if (width > 0 && height > 0) {
    tell({ does: "resize", width, height });
  }
}

let fitting: number | undefined;
addEventListener("resize", () => {
  writer.finish();
  const { left, width, height } = side.room();
  room = { left, top: room.top, width, height: height - room.top };
  board.place();
  place();
  clearTimeout(fitting);
  fitting = setTimeout(() => {
    people.stopFitting();
    fitDesktop();
  }, SETTLED);
});

let cursor: string | undefined;

function showCursor(image: Blob | undefined, x: number, y: number): void {
  const old = cursor;
  cursor = image && URL.createObjectURL(image);
  // Otherwise it would be as large as one that has fewer pixels.
  const density = settings.size ? 1 : settings.density;
  const [left, top] = [x / density, y / density].map(Math.floor);
  // Older browsers only know the first way.
  const source = density === 1 ? `url(${cursor})` : `image-set(url(${cursor}) ${density}x)`;
  canvas.style.cursor = cursor ? `${source} ${left} ${top}, default` : "none";
  if (old) {
    URL.revokeObjectURL(old);
  }
}

function hear({ data }: MessageEvent<ToPage>): void {
  switch (data.tells) {
    case "connected":
      if (!signsIn) {
        localStorage.setItem(TOKEN, encode(data.token));
        // The link is used up.
        history.replaceState(null, "", location.pathname);
      }
      title = `${data.title} - Fae`;
      isLost = false;
      canvas.style.opacity = "";
      people.sizeStays = data.sizeStays;
      settings.canResize = people.canResize;
      // It comes again.
      overlay.clear(0n);
      showTitle();
      fitDesktop();
      void sayLayout();
      pointAs();
      settings.sayAll();
      desk.startOver();
      keeping.start();
      sound.sayAll();
      call.sayAll();
      gamepads.startOver();
      island.showNews(shape);
      break;
    case "canvas":
      // Browsers without a GPU would mix it with the video each time, though it has nothing. It still
      // takes the pointer.
      canvas.style.opacity = data.isEmpty ? "0" : "";
      break;
    case "size":
      desktop = data;
      pen.height = data.height;
      shape(() => people.setDesktop(data));
      if (!isActive()) {
        cover.hidden = true;
        screen.inert = false;
        writing.focus();
        // It can show itself now.
        shape();
      }
      place();
      break;
    case "color":
      isFullColor = settings.isFullColor = data.isFull;
      showTitle();
      break;
    case "people":
      showPeople(data.people);
      recordings.agents = data.people.filter(({ isAgent }) => isAgent).map(({ name }) => name);
      if (!people.canControl) {
        held.clear();
      }
      showTitle();
      break;
    case "fit": {
      let needsSize = false;
      shape(() => (needsSize = people.setFit(data.fit)));
      if (needsSize) {
        fitDesktop();
      }
      break;
    }
    case "quality":
      settings.show(data.quality);
      break;
    case "may chat":
      shape(() => (chat.isAllowed = data.isAllowed));
      break;
    case "app":
      app = data.title;
      if (data.icon.length > 0) {
        showIcon(URL.createObjectURL(new Blob([data.icon], { type: "image/png" })));
      }
      showTitle();
      break;
    case "code":
      anotherDevice.show(data.link, data.squares);
      break;
    case "may listen":
      settings.mayListen = data.isAllowed;
      break;
    case "wants the microphone":
      microphone.app = data.app;
      break;
    case "wants the camera":
      camera.want(data.app, data);
      break;
    case "shake":
      gamepads.shake(data);
      break;
    case "filmed":
      camera.hasArrived(data.number);
      break;
    case "may call":
      call.allow(data);
      break;
    case "callers": {
      const callers = data.callers.map((one) => ({ ...one, isYou: one.person === people.you }));
      shape(() => people.setCallers(callers));
      call.setCallers(callers);
      break;
    }
    case "face":
      call.see(data.person, data.filmed);
      break;
    case "face arrived":
      call.hasArrived(data.number);
      break;
    case "wants a face":
      call.sendWhole();
      break;
    case "sound":
      sound.isPlaying = data.isPlaying;
      break;
    case "may use the board":
      board.allow(data.isAllowed);
      if (!data.isAllowed && board.isOpen) {
        pen.putDown();
      }
      shape(offerTools);
      break;
    case "may copy files":
      files.allow(data.canSend, data.canGet, data.canPause);
      shape(() => toFiles.forEach((button) => (button.hidden = !files.isAllowed)));
      break;
    case "folder":
      files.show(data.folder);
      break;
    case "copying":
      files.follow(data.transfer);
      break;
    case "downloaded":
      save(data.name, data.file);
      break;
    case "printed":
      print(data.file);
      break;
    case "typing":
      chat.showTyping(data.people);
      break;
    case "said":
      chat.add(data.said) ? showNews("chat") : shape();
      break;
    case "shown":
      showDrawings(data.on, data.shown);
      break;
    case "copied":
      void clipboard.copied(data.things);
      keeping.arrived(data.number, data.things);
      break;
    case "clippings":
      hearClippings(JSON.parse(data.about) as Told, data.data);
      break;
    case "blocked":
      say(data.reason);
      break;
    case "recording":
      settings.recording = recordings.now = data.recording;
      call.warning = recordings.warning;
      break;
    case "recordings":
      recordings.show(data.recordings);
      break;
    case "recording problem":
      recordings.complain(data.reason);
      break;
    case "found moments":
      recordings.find(data.words, data.moments);
      break;
    case "answered":
      recordings.hear(data);
      break;
    case "watched apps":
      recordings.player.setApps(data.stretches, data.icons, data.busy);
      break;
    case "watched peek":
      recordings.player.showPicture(data.at, data.picture);
      break;
    case "watching":
      recordings.player.follow(data.now);
      break;
    case "watched over":
      recordings.player.startOver();
      break;
    case "watched size":
      recordings.player.setSize(data);
      break;
    case "watched shown":
      recordings.player.show(data.shown);
      break;
    case "watched people":
      recordings.player.setPeople(data.people);
      break;
    case "announcement":
      announcement.querySelector("p")!.textContent = data.text;
      announcement.hidden = false;
      break;
    case "question":
      showCover();
      showBanner(true);
      account.answer(data.text, data.isSecret);
      break;
    case "signed in":
      if (Account.returnsToConsole(data.token)) {
        break;
      }
      showCover();
      showBanner(false);
      account.choose(data.desktops, data.missing, data.pools, data.hasEnded);
      break;
    case "waiting":
      account.wait(data.text);
      break;
    case "sign in at":
      Account.leaveFor(data.address);
      break;
    case "go to":
      location.assign(`https://${location.hostname}:${data.port}/?open=${Number(location.port) - 8000}`);
      break;
    case "opened":
      account.opened(data.token, data.spot);
      break;
    case "cursor":
      showCursor(data.image, data.x, data.y);
      break;
    case "lost":
      isLost = true;
      recordings.leave();
      showTitle();
      break;
    case "ended":
      recordings.leave();
      end(data.reason, data.isRefused);
  }
}

function showPeople(all: Person[]): void {
  let news: string | undefined;
  const known = people.numbers;
  if (all.some(({ number, isYou }) => !isYou && !known.has(number))) {
    island.showNews(shape);
  }
  shape(() => {
    news = people.show(all);
    call.hasOthers = people.hasOthers;
    settings.canResize = people.canResize;
    settings.isOwner = people.isOwner;
    document.body.style.setProperty("--mine", colorOf(people.you));
    const [name] = all.find(({ isYou }) => isYou)?.name.split(" ") ?? [];
    document.querySelectorAll("#looks span").forEach((tag) => (tag.textContent = name ?? ""));
    overlay.setPeople(all);
    board.overlay.setPeople(all);
  });
  // There is nobody to see it. The whiteboard is also for later.
  if (!people.hasOthers && !board.isOpen) {
    pen.putDown();
  }
  if (news) {
    say(news);
  }
}

const looks = [...document.querySelectorAll<HTMLInputElement>("[name=look]")];
(looks.find(({ value }) => value === localStorage.getItem(LOOK)) ?? looks[0]!).checked = true;
for (const look of looks) {
  look.addEventListener("change", () => {
    localStorage.setItem(LOOK, look.value);
    pointAs();
  });
}

/** Tells the others how to show this person's pointer. */
function pointAs(): void {
  const { value } = looks.find(({ checked }) => checked)!;
  tell({ does: "point as", look: value as Look });
}

let hiding: number | undefined;

/** Shows this for a moment. */
function say(text: string): void {
  notice.textContent = text;
  notice.hidden = false;
  clearTimeout(hiding);
  hiding = setTimeout(() => (notice.hidden = true), NOTICE);
}

/** Hides the desktop, if there was one. */
function showCover(): void {
  held.clear();
  settings.close();
  strip.close();
  clipboardSettings.close();
  desk.startOver();
  anotherDevice.close();
  devices.forEach((device) => (device.app = ""));
  chat.clear();
  files.clear();
  board.allow(false);
  pen.putDown();
  showPeople([]);
  app = "";
  showIcon(ownIcon);
  document.title = "Fae";
  cover.classList.remove("quiet");
  cover.hidden = false;
  screen.inert = true;
}

/** Shows why there is no desktop, and lets people sign in. */
function end(reason: string, isRefused = false): void {
  worker?.terminate();
  worker = undefined;
  showCover();
  status.textContent = reason;
  form.hide();
  if (isRefused && !signsIn) {
    localStorage.removeItem(TOKEN);
  }
  if (isService) {
    signsIn = true;
    showBanner(true);
    askAccount();
  }
}

function showBanner(isShown: boolean): void {
  if (banner) {
    banner.hidden = !isShown;
  }
}

/** So that a wrong password doesn't mean writing this again. */
let lastAccount = "";

/** Only a server can ask the browser for a Kerberos ticket. Fae's gives it back. */
async function askTicket(): Promise<Uint8Array> {
  const answer = await fetch("/ticket", { cache: "no-store" });
  if (!answer.ok) {
    throw new Error(
      "Kerberos sign-in failed. Check that you have a valid ticket, or contact your administrator.",
    );
  }
  return Uint8Array.from(atob(await answer.text()), (letter) => letter.charCodeAt(0));
}

function askAccount(): void {
  Account.forget();
  const { provider, certificate, kerberos, noPasswords, guests } = document.documentElement.dataset;
  const nothing = { account: "", password: "", token: new Uint8Array() };
  const returnTo = `${location.origin}/`;
  const others: Other[] = [];
  if (provider) {
    others.push({
      text: `Sign in with ${provider}`,
      done: () => start([], { ...nothing, returnTo }),
    });
  }
  if (kerberos !== undefined) {
    others.push({
      text: "Sign in with Kerberos",
      done: () => {
        status.textContent = "Signing in…";
        askTicket().then(
          (ticket) => start([], { ...nothing, ticket }),
          (reason: Error) => {
            status.textContent = reason.message;
            askAccount();
          },
        );
      },
    });
  }
  if (certificate === "here") {
    others.push({
      text: "Sign in with a certificate",
      done: () => start([], { ...nothing, usesCertificate: true }),
    });
  } else if (certificate && others.length === 0 && noPasswords !== undefined) {
    status.textContent ||=
      "A certificate is required. Insert your smart card or install your certificate, then restart " +
      "your browser.";
  } else if (others.length === 0 && noPasswords !== undefined && guests === undefined) {
    status.textContent ||= "Browsers can\u2019t use SSH keys. Sign in with the Fae app.";
  }
  if (guests !== undefined) {
    others.push({
      text: "Join as a guest",
      isMinor: true,
      done: () => start([], { ...nothing, account: "guest" }),
    });
  }
  form.ask(
    noPasswords === undefined
      ? [
          { label: "Username", value: lastAccount, kind: "username" },
          { label: "Password", isSecret: true, kind: "current-password" },
        ]
      : [],
    "Sign in",
    ([account, password]) => {
      lastAccount = account!.trim();
      start([], { ...nothing, account: lastAccount, password: password! });
    },
    others,
    "Or sign in with your password",
  );
}

// The keyboard and the mouse.

const held = new Map<string, Press | Finger | Stylus>();

function hold(name: string, input: Press | Finger | Stylus, isHeld: boolean): void {
  if (!people.canControl) {
    return;
  }
  isHeld ? held.set(name, input) : held.delete(name);
  tell(input);
}

function press(does: "key" | "button", code: number, down: boolean): void {
  const name = `${does} ${code}`;
  // The desktop repeats keys that are held by itself.
  if (held.has(name) !== down) {
    hold(name, { does, code, down }, down);
  }
}

/** The same thing once the person has let go of it. */
function released(input: Press | Finger | Stylus): Press | Finger | Stylus {
  return input.does === "stylus" ? { ...input, near: false } : { ...input, down: false };
}

/** Without the window's attention, the end of a key press would be missed. */
function letGo(): void {
  pasting = undefined;
  for (const input of held.values()) {
    tell(released(input));
  }
  held.clear();
}

/** Whether an input method has this key. Not all browsers say it in the same way. */
function isComposing(event: KeyboardEvent): boolean {
  return event.isComposing || event.keyCode === 229;
}

/** Gives the desktop what an input method has written. */
function write(): void {
  const text = writing.value;
  writing.value = "";
  writing.style.width = "";
  if (text !== "" && isActive() && people.canControl) {
    tell({ does: "write", text });
  }
}

const softKeys = new SoftKeys(writing, {
  press: (code, down) => press("key", code, down),
  write: (text) => people.canControl && tell({ does: "write", text }),
  learn: (character) => tell({ does: "learn", characters: [character] }),
});
softKeys.onChange = reveal;

/** Phones and tablets need a keyboard on the screen. Other computers only if someone uses their
 * touch screen, and until they go back to the mouse. */
let usesFingers = matchMedia("(pointer: coarse)").matches;

function offerKeys(): void {
  softKeys.isOffered = usesFingers && isActive() && people.canControl && !board.isOpen && !pen.isUp;
}

addEventListener(
  "pointerdown",
  ({ pointerType }) => {
    const now = pointerType !== "mouse";
    if (usesFingers !== now) {
      usesFingers = now;
      offerKeys();
    }
  },
  { capture: true },
);

writing.addEventListener("compositionstart", () => {
  // The input method may keep the end of a key press for itself.
  letGo();
});
writing.addEventListener("compositionend", () => (softKeys.isOpen ? softKeys.take(false) : write()));
writing.addEventListener("input", (event) => {
  if (softKeys.isOpen) {
    softKeys.take((event as InputEvent).isComposing);
  } else if ((event as InputEvent).isComposing) {
    writing.style.width = `${writing.scrollWidth}px`;
  } else {
    // For example from a list of emoji.
    write();
  }
});

const gamepads = new Gamepads(tell, () => cover.hidden && people.canControl && document.hasFocus());

setInterval(() => {
  held.forEach((input) => tell(input));
  gamepads.confirm();
}, STILL_DOWN);
addEventListener("blur", letGo);
// Someone may choose another layout while this window doesn't have the keyboard.
addEventListener("focus", () => {
  void sayLayout();
  takeKeyboard();
});

const layout = new Layout(IS_MAC);

/** Says what is known about the keyboard, which can be nothing before it is used. The desktop gets
 * ready for keys even then. */
async function sayLayout(): Promise<void> {
  layout.startOver();
  const { keyboard } = navigator as Extras;
  const plain = await keyboard?.getLayoutMap?.().catch(() => undefined);
  tell({ does: "learn", characters: plain ? layout.setPlain(plain) : [] });
}

/** Control, Command and F on a Mac, as in its own apps. Elsewhere Control, Alt and Enter,
 * because apps in the desktop use F11 themselves. */
function isFullScreenShortcut(event: KeyboardEvent): boolean {
  return IS_MAC
    ? event.ctrlKey && event.metaKey && event.code === "KeyF"
    : event.ctrlKey && event.altKey && ["Enter", "NumpadEnter"].includes(event.code);
}

/** Many programs open their settings with Control and a comma, so those in the desktop keep it. */
function isSettingsShortcut(event: KeyboardEvent): boolean {
  const { ctrlKey, metaKey, altKey, code } = event;
  return ctrlKey && (IS_MAC ? metaKey : altKey) && code === "Comma";
}

/** Many programs paste with Control and V, so those in the desktop keep that. */
function isClipboardShortcut(event: KeyboardEvent): boolean {
  const { ctrlKey, metaKey, altKey, code } = event;
  return ctrlKey && (IS_MAC ? metaKey : altKey) && code === "KeyV";
}

/** The key next to it opens the panel, and Tab goes on from there. */
function isPeopleShortcut(event: KeyboardEvent): boolean {
  const { ctrlKey, metaKey, altKey, code } = event;
  return ctrlKey && (IS_MAC ? metaKey : altKey) && code === "Period";
}

async function switchFullScreen(): Promise<void> {
  if (document.fullscreenElement) {
    await document.exitFullscreen();
    return;
  }
  await document.documentElement.requestFullscreen({ navigationUI: "hide" });
  // Only some browsers can give away their own shortcuts, and only in full screen.
  const { keyboard } = navigator as Extras;
  await keyboard?.lock?.();
}

/** The key that pastes, until the desktop has the text for it. */
let pasting: number | undefined;

function finishPaste(): void {
  if (pasting !== undefined) {
    press("key", pasting, true);
    pasting = undefined;
  }
}

addEventListener("keydown", (event) => {
  finishPaste();
  // What a keyboard on the screen writes comes with the text.
  if (!isActive(event) || isComposing(event) || softKeys.isOpen) {
    return;
  }
  if (keeping.history && isClipboardShortcut(event) && !board.isOpen) {
    event.preventDefault();
    if (!event.repeat) {
      openStrip();
    }
    return;
  }
  const pastes = isPaste(event) && !event.repeat && people.canControl && !board.isOpen;
  // On the whiteboard, only Fae's own shortcuts do something, and Tab goes to the tools.
  if (!pastes && !board.isOpen) {
    event.preventDefault();
  }
  if (event.key === "Escape" && (pen.isUp || open)) {
    pen.putDown();
    show(undefined);
    return;
  }
  if (undoes(event)) {
    return;
  }
  void clipboard.write();
  if (board.isOpen && event.key === "Enter" && pen.hasText && !event.ctrlKey) {
    event.preventDefault();
    paper.write(board.overlay.free());
    return;
  }
  if (isFullScreenShortcut(event)) {
    if (!event.repeat) {
      void switchFullScreen();
    }
    return;
  }
  if (isSettingsShortcut(event)) {
    openSettings();
    return;
  }
  if (isPeopleShortcut(event)) {
    letGo();
    pen.putDown();
    island.callUp();
    people.hasOthers ? show("list") : shape();
    island.takeKeyboard();
    return;
  }
  if (board.isOpen) {
    return;
  }
  const code = KEYS[event.code];
  if (code !== undefined) {
    const learned = layout.pressed(event);
    if (learned) {
      tell({ does: "learn", characters: [learned] });
    }
    if (pastes) {
      // The browser hands over its text right after this, and that has to go first.
      writing.focus();
      pasting = code;
      setTimeout(finishPaste);
    } else {
      press("key", code, true);
    }
  }
});

addEventListener("paste", (event) => {
  if (isActive(event) && people.canControl && !board.isOpen) {
    event.preventDefault();
    const things = clipboard.pasted(event);
    if (things.length > 0) {
      offer(things, false);
    }
  }
});

addEventListener("keyup", (event) => {
  finishPaste();
  if (!isActive(event) || softKeys.isOpen) {
    return;
  }
  event.preventDefault();
  // While Command is down, browsers on a Mac don't say when other keys go up.
  if (IS_MAC && event.key === "Meta") {
    letGo();
    return;
  }
  const code = KEYS[event.code];
  if (code !== undefined) {
    press("key", code, false);
  }
});

/** Where that is in the desktop, which keeps it inside, or on the whiteboard. */
function find(event: MouseEvent): Place {
  const { x, y } = findExactly(event);
  return { x: Math.floor(x), y: Math.floor(y) };
}

function findExactly(event: MouseEvent): Place {
  const [size, area] = board.isOpen
    ? [BOARD, board.area]
    : [desktop, canvas.getBoundingClientRect()];
  return {
    x: ((event.clientX - area.left) / area.width) * size.width,
    y: ((event.clientY - area.top) / area.height) * size.height,
  };
}

function point(event: MouseEvent): void {
  if (!isActive(event) || desktop.width === 0) {
    return;
  }
  if (pen.isUp) {
    const place = find(event);
    pen.move(place);
    if (board.isOpen && board.has(place)) {
      tell({ does: "point on the board", place });
    }
  } else if (people.canControl || people.hasOthers) {
    tell({ does: "point", ...find(event) });
  }
}

/** Something goes down or up over the desktop. Returns whether it is for the desktop, and not
 * for the pen that draws over it. */
function touch(event: MouseEvent, down: boolean): boolean {
  event.preventDefault();
  void clipboard.write();
  // The chat stays, because people talk about what they do.
  show(undefined);
  if (pen.isUp) {
    const place = find(event);
    if (event.button === 0 && (!down || !board.isOpen || board.has(place))) {
      down ? pen.start(place) : pen.stop();
    }
    return false;
  }
  return true;
}

for (const [name, down] of [["mousedown", true], ["mouseup", false]] as const) {
  addEventListener(name, (event) => {
    const code = BUTTONS[event.button];
    if (!isActive(event)) {
      // A button that went down over the desktop can go up anywhere.
      if (!down && code !== undefined) {
        press("button", code, false);
      }
      return;
    }
    if (touch(event, down) && code !== undefined) {
      point(event);
      press("button", code, down);
      // Most people click where they want to write.
      writing.style.left = `${event.clientX}px`;
      writing.style.top = `${event.clientY}px`;
      writing.focus();
    }
  });
}

const fingers = new Fingers();
/** The finger that is the right mouse button. */
let clicker: number | undefined;

const pinch = new Pinch(
  (event) => reach(event, true),
  () => letGo(),
  (before, after) => {
    view.follow(before, after);
    place();
  },
);

/** What fingers and pens do. Someone who only watches can point with them. */
function reach(event: PointerEvent, starts: boolean): void {
  if (desktop.width === 0) {
    return;
  }
  if (!people.canControl) {
    point(event);
  } else if (event.pointerType === "touch") {
    if (starts && softKeys.takeRightClick()) {
      clicker = event.pointerId;
      point(event);
      press("button", BUTTONS[2]!, true);
      return;
    }
    if (event.pointerId === clicker) {
      point(event);
      return;
    }
    const finger = fingers.get(event, findExactly(event), starts);
    if (finger) {
      hold(`finger ${finger.number}`, finger, true);
    }
  } else {
    hold("stylus", stylus(event, findExactly(event)), true);
  }
}

/** Without the part of a pen that is still near. */
function lift(event: PointerEvent): void {
  if (event.pointerId === clicker) {
    clicker = undefined;
    press("button", BUTTONS[2]!, false);
  } else if (event.pointerType === "touch") {
    const finger = fingers.get(event, { x: 0, y: 0 }, false);
    fingers.forget(event);
    if (finger) {
      hold(`finger ${finger.number}`, { ...finger, down: false }, false);
    }
  } else {
    const near = held.get("stylus");
    if (near) {
      hold("stylus", released(near), false);
    }
  }
}

// The usual event waits for the next picture on the screen.
const moved = "onpointerrawupdate" in window ? "pointerrawupdate" : "pointermove";
addEventListener(moved, (event) => {
  const { pointerType } = event as PointerEvent;
  if (pointerType === "mouse" || pen.isUp) {
    point(event as PointerEvent);
  } else if (pointerType === "pen" && !isActive(event)) {
    // It is over a button or a list of Fae's.
    lift(event as PointerEvent);
  } else if (pointerType !== "touch" || pinch.move(event as PointerEvent)) {
    // Lines get smoother with all the places in between.
    const all = (event as PointerEvent).getCoalescedEvents?.() ?? [];
    (all.length > 0 ? all : [event as PointerEvent]).forEach((one) => reach(one, false));
  }
});
addEventListener("pointerdown", (event) => {
  // This also keeps the browser from making a mouse out of it.
  if (event.pointerType !== "mouse" && isActive(event) && touch(event, true)) {
    if (event.pointerType === "touch") {
      touched = event.clientY;
      if (view.canZoom) {
        pinch.down(event);
        return;
      }
    }
    reach(event, true);
  }
});
addEventListener("pointerup", (event) => {
  if (event.pointerType === "mouse") {
    return;
  }
  if (pen.isUp) {
    pen.stop();
  } else if (event.pointerType === "pen" && isActive(event)) {
    // It is still near.
    reach(event, false);
  } else if (pinch.up(event)) {
    lift(event);
    reveal();
  }
});
for (const name of ["pointercancel", "pointerout"] as const) {
  addEventListener(name, (event) => {
    const isGone = name === "pointercancel" || event.relatedTarget === null;
    if (event.pointerType !== "mouse" && isGone) {
      pinch.up(event);
      lift(event);
    }
  });
}
addEventListener("contextmenu", (event) => {
  if (isActive(event)) {
    event.preventDefault();
  }
});

const scrolled = { x: 0, y: 0 };
addEventListener(
  "wheel",
  (event) => {
    if (!isActive(event)) {
      return;
    }
    if (board.isOpen) {
      return;
    }
    if (pen.isUp && pen.turn(Math.sign(event.deltaY))) {
      event.preventDefault();
      return;
    }
    if (!people.canControl) {
      return;
    }
    event.preventDefault();
    // All browsers have these, although no standard does. They count like the protocol, with
    // 120 for a step of the wheel, but the other way around.
    const { wheelDeltaX, wheelDeltaY } = event as unknown as Record<string, number>;
    scrolled.x -= wheelDeltaX ?? 0;
    scrolled.y -= wheelDeltaY ?? 0;
    const [x, y] = [Math.trunc(scrolled.x), Math.trunc(scrolled.y)];
    if (x !== 0 || y !== 0) {
      scrolled.x -= x;
      scrolled.y -= y;
      tell({ does: "scroll", x, y });
    }
  },
  { passive: false },
);

function start(proofs: Uint8Array[], signIn?: SignIn): void {
  // Someone who signs in sees the picture already.
  cover.classList.toggle("quiet", !form.isShown && !signIn?.password);
  status.textContent = signIn?.password ? "Signing in…" : "Connecting…";
  form.hide();
  worker = new Worker("/worker.js", { type: "module" });
  worker.onmessage = hear;
  worker.onerror = ({ message }) => end(`Something went wrong. Reload the page to try again. (${message})`);
  // Each worker needs its own.
  const fresh = document.createElement("canvas");
  canvas.replaceWith(fresh);
  canvas = fresh;
  const surface = canvas.transferControlToOffscreen();
  const below = showBelow();
  // When the tunnel has ended, someone else on this computer could take its port and pretend
  // to be the desktop.
  const comesBack = !isTunnel;
  const address = location.origin;
  // It can say who they are, or that their computer is managed.
  const showsCertificate =
    signIn?.usesCertificate === true || document.documentElement.dataset.device !== undefined;
  tell(
    { does: "start", canvas: surface, below, address, proofs, signIn, showsCertificate, comesBack },
    below ? [surface, below] : [surface],
  );
}

/** Not in the usual types, because only some browsers have it. */
declare const MediaStreamTrackGenerator: new (options: { kind: "video" }) => MediaStreamTrack & {
  writable: WritableStream<VideoFrame>;
};

/** Puts a video element below the canvas, where the browser can show moving pictures with much less
 * work. Returns where they go in, or nothing if this browser can't do that. */
function showBelow(): WritableStream<VideoFrame> | undefined {
  moving?.remove();
  moving = undefined;
  if (!("MediaStreamTrackGenerator" in window)) {
    return undefined;
  }
  const track = new MediaStreamTrackGenerator({ kind: "video" });
  moving = document.createElement("video");
  moving.muted = true;
  moving.ariaHidden = "true";
  moving.srcObject = new MediaStream([track]);
  const shown = moving;
  const follow = () => {
    shown.requestVideoFrameCallback((_, { mediaTime }) => {
      tell({ does: "show below", time: Math.round(mediaTime * 1e6) });
      follow();
    });
  };
  follow();
  canvas.before(moving);
  moving.play().catch(() => {});
  return track.writable;
}

// Through SSH, the address is only this computer. A long name goes on in the next line at a dot.
document
  .querySelector("h1")!
  .append(
    ...(isTunnel ? "Fae" : location.hostname)
      .split(/(?=\.)/)
      .flatMap((part) => [document.createElement("wbr"), part]),
  );

const proofs = secrets();
signsIn = isService && proofs.length === 0;
const kept = signsIn ? Account.recall() : undefined;
/** From the organization's provider, where the person has just signed in. */
const client = signsIn ? Account.findClient() : undefined;
const response = signsIn ? Account.comeBack() : undefined;
const isSent = signsIn && Account.isSent();
if (!("VideoDecoder" in window)) {
  end("This browser isn't supported. Update it, or try another one.");
} else if (client) {
  // Someone else could have started it, and would then be signed in as this person.
  showBanner(false);
  document.querySelector("h1")!.textContent = client.number;
  status.textContent =
    `Go back to the window where you started Fae for ${location.hostname}. If it shows this ` +
    "number too, press the button. If it doesn't, close this page, because someone else may be " +
    "trying to sign in as you.";
  const go = { text: "The numbers match", done: () => location.assign(client.address) };
  form.ask([], "", () => {}, [go]);
} else if (response !== undefined) {
  showBanner(false);
  if (response) {
    start([], { account: "", password: "", token: new Uint8Array(), response, spot: Account.wanted() });
  } else {
    end("Your sign-in expired. Please try again.");
  }
} else if (kept) {
  showBanner(false);
  start([], { account: "", password: "", ...kept });
} else if (isSent) {
  showBanner(false);
  start([], { account: "", password: "", token: new Uint8Array(), returnTo: `${location.origin}/` });
} else if (proofs.length > 0) {
  start(proofs);
} else {
  end(isService ? "" : "This link is incomplete. Copy the full link from `fae tunnel`.");
}
