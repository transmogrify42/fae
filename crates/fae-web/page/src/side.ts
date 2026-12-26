// Where the chat is: beside the desktop, below it, or in a window of its own. The desktop gets the
// rest of the window.

const PLACES = ["right", "left", "bottom", "window"] as const;
type Where = (typeof PLACES)[number];

/** Where the browser keeps what this person has chosen. */
const KEPT = "chat-place";

/** Below this width it lies over the desktop, because there is no room beside it. */
const NARROW = matchMedia("(width < 48rem)");

/** How large a window of its own is at first, in pixels. */
const WINDOW = "popup,width=380,height=640";

const side = document.querySelector<HTMLElement>("#side")!;
const menu = side.querySelector<HTMLElement>("#where")!;
const button = side.querySelector<HTMLButtonElement>(".where")!;

let place: Where = PLACES.find((one) => one === localStorage.getItem(KEPT)) ?? "right";
let own: Window | undefined;

/** `onChange` says that the desktop has another part of the window now, and `onClose` that someone
 * has closed the window with the chat. */
export function setUp(onChange: () => void, onClose: () => void, say: (problem: string) => void): void {
  menu.addEventListener("click", ({ target }) => {
    const chosen = (target as Element).closest("button")?.value as Where | undefined;
    if (chosen) {
      menu.hidePopover();
      const old = place;
      place = chosen;
      open(onClose, say, old);
      onChange();
    }
  });
  menu.addEventListener("toggle", ({ newState }) => {
    if (newState === "open") {
      const { right, bottom } = button.getBoundingClientRect();
      menu.style.left = `${Math.max(8, right - menu.offsetWidth)}px`;
      menu.style.top = `${bottom + 4}px`;
      menu.querySelector<HTMLElement>("[aria-pressed=true]")?.focus();
    }
  });
  NARROW.addEventListener("change", () => {
    show();
    onChange();
  });
  // Without the desktop, nothing comes any more.
  addEventListener("pagehide", () => own?.close());
}

export function isOpen(): boolean {
  return !side.hidden;
}

/** Only a click or a key lets a page open a window. Without one, the chat goes to `otherwise`. */
export function open(
  onClose: () => void,
  say: (problem: string) => void,
  otherwise: Where = "right",
): void {
  side.hidden = false;
  if (place !== "window") {
    comeBack();
  } else if (own) {
    own.focus();
  } else if (!leave(onClose)) {
    place = otherwise;
    say("Your browser didn’t open a window for the chat. Allow pop-ups for this page, and try again");
  }
  localStorage.setItem(KEPT, place);
  show();
}

export function close(): void {
  side.hidden = true;
  comeBack();
  show();
}

/** Whether it covers the desktop, so that it has to go before someone can go on. */
export function isOver(): boolean {
  return isOpen() && !own && NARROW.matches;
}

export function has(target: EventTarget | null): boolean {
  return target instanceof Node && side.contains(target);
}

export function find<Kind extends HTMLElement>(what: string): Kind {
  return side.querySelector<Kind>(what)!;
}

/** The part of the window that the desktop gets. */
export function room(): { left: number; width: number; height: number } {
  if (!isOpen() || own || NARROW.matches) {
    return { left: 0, width: innerWidth, height: innerHeight };
  }
  const { offsetWidth, offsetHeight } = side;
  return {
    left: place === "left" ? offsetWidth : 0,
    width: innerWidth - (place === "bottom" ? 0 : offsetWidth),
    height: innerHeight - (place === "bottom" ? offsetHeight : 0),
  };
}

function show(): void {
  const now = own ? "window" : NARROW.matches ? "over" : place;
  side.dataset.place = now;
  for (const choice of menu.querySelectorAll("button")) {
    choice.ariaPressed = String(choice.value === now);
    if (choice.value === now) {
      button.replaceChildren(choice.querySelector("svg")!.cloneNode(true));
    }
  }
  // What hangs over the desktop stays over the desktop.
  const { left, width, height } = room();
  const { style } = document.documentElement;
  style.setProperty("--free-left", `${left}px`);
  style.setProperty("--free-right", `${innerWidth - left - width}px`);
  style.setProperty("--free-bottom", `${innerHeight - height}px`);
}

/** Moves it into a window of its own. Returns false if the browser says no. */
function leave(onClose: () => void): boolean {
  const opened = window.open("", "", WINDOW);
  if (!opened) {
    return false;
  }
  own = opened;
  const { document: there } = opened;
  there.title = "Chat";
  there.documentElement.lang = document.documentElement.lang;
  Object.assign(there.documentElement.dataset, document.documentElement.dataset);
  // The color of this person.
  const mine = document.body.style.getPropertyValue("--mine");
  there.body.style.setProperty("--mine", mine);
  // Without its address, this window wouldn't find the file.
  for (const { href } of document.querySelectorAll<HTMLLinkElement>('link[rel="stylesheet"]')) {
    const link = there.createElement("link");
    link.rel = "stylesheet";
    link.href = href;
    there.head.append(link);
  }
  there.body.append(side);
  opened.addEventListener("pagehide", () => {
    if (own === opened) {
      comeBack();
      onClose();
    }
  });
  return true;
}

function comeBack(): void {
  const old = own;
  own = undefined;
  if (side.ownerDocument !== document) {
    document.querySelector("#over")!.after(side);
  }
  old?.close();
}
