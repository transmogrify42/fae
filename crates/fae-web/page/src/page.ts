// The page with the desktop. A worker does everything but this.

import type { Look, Person, Place, Press, Proof, SignIn, ToPage, ToWorker } from "./between.ts";
import { Account } from "./account.ts";
import { Chat } from "./chat.ts";
import { Clipboard, isPaste } from "./clipboard.ts";
import { Form, type Other } from "./form.ts";
import * as island from "./island.ts";
import { BUTTONS, KEYS } from "./keys.ts";
import { Layout } from "./layout.ts";
import { colorOf, Overlay } from "./overlay.ts";
import { Pen } from "./pen.ts";
import { People } from "./people.ts";
import { Settings } from "./settings.ts";
import * as theme from "./theme.ts";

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
/** Has the keyboard, because input methods only write into something like this. */
const writing = document.querySelector("textarea")!;
/** Covers the desktop while there is something to say. */
const cover = document.querySelector("main")!;
const status = document.querySelector("main [role=status]")!;
const notice = document.querySelector("aside")!;
/** What the administrator wants people to read before they sign in. */
const banner = document.querySelector("article");
const form = new Form(document.querySelector("form")!);

/** Without encryption this is `fae tunnel`. */
const isTunnel = location.protocol === "http:";

/** Whether this is the managed service and not a single desktop. */
const isService = "service" in document.documentElement.dataset;

/** None while there is no connection, and none coming. */
let worker: Worker | undefined;

function tell(message: ToWorker, transfer: Transferable[] = []): void {
  worker?.postMessage(message, transfer);
}

/** Whether there is a desktop, and this event isn't for the list of people over it. */
function isActive(event?: Event): boolean {
  return cover.hidden === true && !(event && (island.has(event.target)));
}

const clipboard = new Clipboard();
const account = new Account(form, (text) => (status.textContent = text), tell);
const overlay = new Overlay();
/** What someone can do about the others is there while there are any. */
const hanging = document.querySelector<HTMLElement>("#island")!;
const faces = island.find<HTMLButtonElement>("#faces");
/** What someone has opened there. */
let open: "list" | "chat" | undefined;
/** Until when it shows what someone has just written. */
let preview: number | undefined;
/** The part of the window above the desktop that it doesn't get. */
let strip = 0;

/** Gives it the shape that fits now. */
function shape(change = (): void => {}): void {
  island.reshape(() => {
    change();
    // Someone alone only sees it when they look for it.
    hanging.hidden = !people.hasOthers && !(isActive() && island.isWanted());
    if (!people.hasOthers || pen.isUp || (open === "chat" && !chat.isAllowed)) {
      open = undefined;
    }
    faces.ariaExpanded = String(open === "list");
    if (!people.hasOthers) {
      island.setShape("alone");
    } else if (open) {
      island.setShape(open);
    } else if (people.hasQuestion) {
      island.setShape("question");
    } else if (preview !== undefined && !pen.isUp) {
      island.setShape("said");
    } else {
      island.setShape(pen.isUp ? "pen" : island.isAway() ? "line" : "faces");
    }
  });
  open === "chat" ? chat.open() : chat.close();
  // Its style shows the number.
  chat.unread > 0 ? (faces.dataset.unread = String(chat.unread)) : delete faces.dataset.unread;
  toChat.hidden = !chat.isAllowed;
  if (isActive()) {
    showTitle();
  }
  toChat.textContent = chat.unread > 0 ? `Chat (${chat.unread})` : "Chat";
  if (strip !== island.strip()) {
    strip = island.strip();
    place();
    fitDesktop();
  }
}

function show(what: typeof open): void {
  if (what !== open) {
    shape(() => (open = what));
    if (!what && isActive()) {
      writing.focus();
    }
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
  }
  undoes(event);
});

/** Whether this is the shortcut that undoes, and there is something of this person's. */
function undoes(event: KeyboardEvent): boolean {
  const isUndo = event.code === "KeyZ" && (IS_MAC ? event.metaKey : event.ctrlKey);
  if (!isUndo || !pen.isUp || !overlay.hasLines(people.you)) {
    return false;
  }
  event.preventDefault();
  pen.onUndo();
  return true;
}

const people = new People(island.find, tell);
const toChat = island.find("#to-chat");
const chat = new Chat(
  island.find,
  {
    face: (person, name, isAgent) => people.faceOf(person, name, isAgent),
    names: () => people.names,
    you: () => people.yourName,
    isOwner: () => people.isOwner,
  },
  tell,
  say,
  () => show(undefined),
);
for (const button of [toChat, island.find("#said")]) {
  button.addEventListener("click", () => {
    // The desktop doesn't hear when these go up.
    letGo();
    show("chat");
  });
}

/** Shows what someone has just written, for a moment. */
function showSaid(): void {
  island.showNews(shape);
  clearTimeout(preview);
  preview = setTimeout(() => {
    preview = undefined;
    shape();
  }, NOTICE);
  shape();
}

const settings = new Settings(IS_MAC ? "Control-Command-F" : "Ctrl+Alt+Enter", tell);
settings.onResize = () => {
  people.stopFitting();
  fitDesktop();
};
settings.onFullScreen = () => void switchFullScreen();
settings.onClose = () => {
  if (isActive()) {
    writing.focus();
  }
};

function openSettings(): void {
  // The desktop doesn't hear when these go up.
  letGo();
  show(undefined);
  settings.open();
}
people.onSettings = openSettings;
document.querySelector("#alone")!.addEventListener("click", openSettings);
people.onAnswer = () => shape();
const pen = new Pen(
  (starts, tool, points) => {
    tell({ does: "draw", starts, tool, points });
    overlay.draw({ person: people.you, starts, tool, points });
  },
  (light) => {
    tell({ does: "light", ...light });
    overlay.light({ person: people.you, ...light });
  },
);
pen.onUndo = () => {
  tell({ does: "undo drawing" });
  shape(() => overlay.undo(people.you));
};
pen.onChange = () => shape();
pen.onClear = () => {
  tell({ does: "clear drawings" });
  shape(() => overlay.clear(people.isOwner ? 0n : people.you));
};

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
function secrets(): Proof[] {
  const proof = decode(location.hash.slice(1));
  const link = proof && [SECRET, PROOF].includes(proof.length) ? proof.subarray(0, SECRET) : undefined;
  const token = decode(localStorage.getItem(TOKEN) ?? "");
  return [link, token].filter((secret) => secret !== undefined && secret.length > 0) as Uint8Array[];
}

// The window.

let title = "Fae";
let isLost = false;
let isFullColor = true;
let desktop = { width: 0, height: 0 };

function showTitle(): void {
  document.title =
    (chat.unread > 0 ? `(${chat.unread}) ` : "") +
    (isLost ? "Reconnecting - " : "") +
    title +
    (people.canControl ? "" : " (watching)") +
    (isFullColor ? "" : " (reduced color)");
}

/** Shows the desktop as large as the window allows, without changing its shape. */
function place(): void {
  const { width, height } = desktop;
  if (width === 0 || height === 0) {
    return;
  }
  const room = innerHeight - strip;
  let scale = Math.min(innerWidth / width, room / height);
  // Desktops have even sizes. Pixels stay sharp if one row or column of the window is empty.
  if (scale > 1 && innerWidth - width < 2 && room - height < 2) {
    scale = 1;
  }
  canvas.style.width = `${width * scale}px`;
  canvas.style.height = `${height * scale}px`;
  canvas.style.left = `${Math.floor((innerWidth - width * scale) / 2)}px`;
  canvas.style.top = `${strip + Math.floor((room - height * scale) / 2)}px`;
  overlay.place(canvas, desktop);
}

function fitDesktop(): void {
  const { width, height } = settings.size ?? { width: innerWidth, height: innerHeight - strip };
  if (width > 0 && height > 0) {
    tell({ does: "resize", width, height });
  }
}

let fitting: number | undefined;
addEventListener("resize", () => {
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
  canvas.style.cursor = cursor ? `url(${cursor}) ${x} ${y}, default` : "none";
  if (old) {
    URL.revokeObjectURL(old);
  }
}

function hear({ data }: MessageEvent<ToPage>): void {
  switch (data.tells) {
    case "connected":
      if (!isService) {
        localStorage.setItem(TOKEN, encode(data.token));
        // The link is used up.
        history.replaceState(null, "", location.pathname);
      }
      title = `${data.title} - Fae`;
      isLost = false;
      showTitle();
      fitDesktop();
      void sayLayout();
      pointAs();
      settings.sayAll();
      island.showNews(shape);
      break;
    case "size":
      desktop = data;
      pen.height = data.height;
      shape(() => people.setDesktop(data));
      if (!isActive()) {
        cover.hidden = true;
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
    case "typing":
      chat.showTyping(data.people.map((one) => people.nameOf(one)).filter((name) => name !== undefined));
      break;
    case "said":
      chat.add(data.said) ? showSaid() : shape();
      break;
    case "shown":
      shape(() => overlay.show(data.shown));
      if (data.shown.light) {
        pen.loseLight();
      }
      break;
    case "copied":
      void clipboard.copied(data.text);
      break;
    case "blocked":
      say(data.reason);
      break;
    case "question":
      showCover();
      showBanner(true);
      account.answer(data.text, data.isSecret);
      break;
    case "signed in":
      showCover();
      showBanner(false);
      account.choose(data.token, data.desktops, data.hasEnded);
      break;
    case "sign in at":
      Account.leaveFor(data.address);
      break;
    case "opened":
      account.opened(data.display);
      break;
    case "cursor":
      showCursor(data.image, data.x, data.y);
      break;
    case "lost":
      isLost = true;
      showTitle();
      break;
    case "ended":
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
    settings.canResize = people.canResize;
    hanging.style.setProperty("--mine", colorOf(people.you));
    const [name] = all.find(({ isYou }) => isYou)?.name.split(" ") ?? [];
    document.querySelectorAll("#looks span").forEach((tag) => (tag.textContent = name ?? ""));
    overlay.setPeople(all);
  });
  if (!people.hasOthers) {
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
  chat.clear();
  showPeople([]);
  document.title = "Fae";
  cover.classList.remove("quiet");
  cover.hidden = false;
}

/** Shows why there is no desktop, and asks for a password if that can help. */
function end(reason: string, asks = false): void {
  worker?.terminate();
  worker = undefined;
  showCover();
  status.textContent = reason;
  form.hide();
  if (isService) {
    showBanner(true);
    askAccount();
  } else if (asks && !isTunnel) {
    const field = {
      label: "Desktop password",
      isSecret: true,
      kind: "current-password",
    } as const;
    form.ask([field], "Connect", ([password]) => start([password!]));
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
  const { provider, certificate, kerberos, noPasswords } = document.documentElement.dataset;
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

const held = new Map<string, Press>();

function press(does: "key" | "button", code: number, down: boolean): void {
  const name = `${does} ${code}`;
  if (!people.canControl) {
    return;
  }
  // The desktop repeats keys that are held by itself.
  if (held.has(name) === down) {
    return;
  }
  const input = { does, code, down };
  down ? held.set(name, input) : held.delete(name);
  tell(input);
}

/** Without the window's attention, the end of a key press would be missed. */
function letGo(): void {
  pasting = undefined;
  for (const input of held.values()) {
    tell({ ...input, down: false });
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

writing.addEventListener("compositionstart", () => {
  // The input method may keep the end of a key press for itself.
  letGo();
});
writing.addEventListener("compositionend", write);
writing.addEventListener("input", (event) => {
  if ((event as InputEvent).isComposing) {
    writing.style.width = `${writing.scrollWidth}px`;
  } else {
    // For example from a list of emoji.
    write();
  }
});

setInterval(() => held.forEach((input) => tell(input)), STILL_DOWN);
addEventListener("blur", letGo);
// Someone may choose another layout while this window doesn't have the keyboard.
addEventListener("focus", () => {
  void sayLayout();
  if (isActive()) {
    writing.focus();
  }
});

const layout = new Layout(IS_MAC);

/** Says what is known about the keyboard, which can be nothing before it is used. */
async function sayLayout(): Promise<void> {
  layout.startOver();
  const { keyboard } = navigator as Extras;
  const plain = await keyboard?.getLayoutMap?.().catch(() => undefined);
  const characters = plain ? layout.setPlain(plain) : [];
  if (characters.length > 0) {
    tell({ does: "learn", characters });
  }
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

/** The key next to it opens the list of people, and Tab goes on from there. */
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
  if (!isActive(event) || isComposing(event)) {
    return;
  }
  const pastes = isPaste(event) && !event.repeat && people.canControl;
  if (!pastes) {
    event.preventDefault();
  }
  if (event.key === "Escape" && pen.isUp) {
    pen.putDown();
    return;
  }
  if (undoes(event)) {
    return;
  }
  void clipboard.write();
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
  if (isPeopleShortcut(event) && people.hasOthers) {
    letGo();
    pen.putDown();
    show("list");
    faces.closest("div")!.querySelector<HTMLElement>("#list button")?.focus();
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
  if (isActive(event) && people.canControl) {
    event.preventDefault();
    const text = clipboard.pasted(event);
    if (text !== undefined) {
      tell({ does: "paste", text });
    }
  }
});

addEventListener("keyup", (event) => {
  finishPaste();
  if (!isActive(event)) {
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

/** Where that is in the desktop, which keeps it inside. */
function find(event: MouseEvent): Place {
  const area = canvas.getBoundingClientRect();
  return {
    x: Math.floor(((event.clientX - area.left) / area.width) * desktop.width),
    y: Math.floor(((event.clientY - area.top) / area.height) * desktop.height),
  };
}

function point(event: MouseEvent): void {
  if (!isActive(event) || desktop.width === 0) {
    return;
  }
  if (pen.isUp) {
    pen.move(find(event));
  } else if (people.canControl || people.hasOthers) {
    tell({ does: "point", ...find(event) });
  }
}

// The usual event waits for the next picture on the screen.
const moved = "onpointerrawupdate" in window ? "pointerrawupdate" : "pointermove";
addEventListener(moved, (event) => point(event as PointerEvent));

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
    event.preventDefault();
    void clipboard.write();
    // The chat stays, because people talk about what they do.
    if (open === "list") {
      show(undefined);
    }
    if (pen.isUp) {
      if (event.button === 0) {
        down ? pen.start(find(event)) : pen.stop();
      }
      return;
    }
    if (code !== undefined) {
      point(event);
      press("button", code, down);
      // Most people click where they want to write.
      writing.style.left = `${event.clientX}px`;
      writing.style.top = `${event.clientY}px`;
      writing.focus();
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

function start(proofs: Proof[], signIn?: SignIn): void {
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
  // When the tunnel has ended, someone else on this computer could take its port and pretend
  // to be the desktop.
  const comesBack = !isTunnel;
  const address = location.origin;
  // It can say who they are, or that their computer is managed.
  const showsCertificate =
    signIn?.usesCertificate === true || document.documentElement.dataset.device !== undefined;
  tell({ does: "start", canvas: surface, address, proofs, signIn, showsCertificate, comesBack }, [
    surface,
  ]);
}

// Through SSH, the address is only this computer. A long name goes on in the next line at a dot.
document
  .querySelector("h1")!
  .append(
    ...(isTunnel ? "Fae" : location.hostname)
      .split(/(?=\.)/)
      .flatMap((part) => [document.createElement("wbr"), part]),
  );

const kept = isService ? Account.recall() : undefined;
/** From the organization's provider, where the person has just signed in. */
const client = isService ? Account.findClient() : undefined;
const response = isService ? Account.comeBack() : undefined;
const proofs = isService ? [] : secrets();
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
    start([], { account: "", password: "", token: new Uint8Array(), response });
  } else {
    end("Your sign-in expired. Please try again.");
  }
} else if (kept) {
  showBanner(false);
  start([], { account: "", password: "", ...kept });
} else if (proofs.length > 0) {
  start(proofs);
} else {
  let how = "Enter the desktop password, or open your invitation link.";
  if (isService) {
    how = "";
  } else if (isTunnel) {
    how = "This link is incomplete. Copy the full link from `fae tunnel`.";
  }
  end(how, true);
}
