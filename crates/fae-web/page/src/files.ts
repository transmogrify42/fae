// The window with the desktop's files, and what is on its way.

import type { Entry, Folder, Input, Item, Transfer } from "./between.ts";
import * as dialog from "./dialog.ts";
import * as menu from "./menu.ts";
import { foldersOf, read } from "./tree.ts";

/** How long to show that a file has arrived. The browser shows downloads itself. */
const DONE = { upload: 6000, download: 1500 };

const UNITS = ["byte", "kilobyte", "megabyte", "gigabyte", "terabyte"];

export function size(bytes: number): string {
  const step = Math.min(UNITS.length - 1, Math.floor(Math.log10(Math.max(1, bytes)) / 3));
  const isLong = step === 0;
  const style = {
    style: "unit",
    unit: UNITS[step]!,
    unitDisplay: isLong ? "long" : "short",
    maximumFractionDigits: 1,
  } as const;
  return new Intl.NumberFormat(undefined, style).format(bytes / 1000 ** step);
}

/** Today's have a time, and older ones a date. */
function when(seconds: number): string {
  const date = new Date(seconds * 1000);
  const isToday = date.toDateString() === new Date().toDateString();
  return isToday
    ? date.toLocaleTimeString(undefined, { timeStyle: "short" })
    : date.toLocaleDateString(undefined, { dateStyle: "medium" });
}

/** The folder that this one is in. */
export function above(path: string): string {
  return path && (path.slice(0, path.lastIndexOf("/")) || "/");
}

/** The folders on the way to this one, from the home folder if it is in there. */
export function steps(path: string, home: string | undefined): { name: string; path: string }[] {
  const isInside = home !== undefined && `${path}/`.startsWith(`${home}/`);
  const start = isInside ? home : "";
  const names = path.slice(start.length).split("/").filter((name) => name !== "");
  let way = start;
  return [
    isInside ? { name: "Home", path: home } : { name: "Computer", path: "/" },
    ...names.map((name) => ({ name, path: (way += `/${name}`) })),
  ];
}

const COLUMNS = {
  name: (a: Entry, b: Entry) => a.name.localeCompare(b.name, undefined, { numeric: true }),
  // The newest and the largest are what people look for.
  changed: (a: Entry, b: Entry) => b.changed - a.changed,
  size: (a: Entry, b: Entry) => b.size - a.size,
};
type Column = keyof typeof COLUMNS;

/** Folders go first. Programs hide what starts with a dot, and so does this. */
export function sorted(entries: Entry[], column: Column): Entry[] {
  return entries
    .filter(({ name }) => !name.startsWith("."))
    .sort(
      (a, b) =>
        Number(b.isFolder) - Number(a.isFolder) || COLUMNS[column](a, b) || COLUMNS.name(a, b),
    );
}

const ICONS = {
  folder: "M2.5 5.500a1.500 1.500 0 011.500-1.500h3.600l1.900 2H16a1.500 1.500 0 011.500 1.500v7a1.500 1.500 0 01-1.500 1.500H4a1.500 1.500 0 01-1.500-1.500z",
  file: "M11.500 2.500H6A1.500 1.500 0 004.500 4v12A1.500 1.500 0 006 17.500h8a1.500 1.500 0 001.500-1.500V6.500zM11.500 2.500v4h4",
  pause: "M6.500 4.500v11M13.500 4.500v11",
  play: "M6.500 4l9.500 6-9.500 6z",
  download: "M10 3.500v9M6.500 9.300l3.500 3.500 3.500-3.500M4 16.500h12",
};

function icon(kind: keyof typeof ICONS): string {
  return `<svg viewBox="0 0 20 20" class="${kind}" aria-hidden="true"><path d="${ICONS[kind]}"/></svg>`;
}

export class Files {
  #window = document.querySelector<HTMLDialogElement>("#files")!;
  #rows = this.#window.querySelector("tbody")!;
  #way = this.#window.querySelector("ol")!;
  #up = this.#window.querySelector<HTMLButtonElement>(".up")!;
  #note = this.#window.querySelector<HTMLElement>(".about")!;
  /** Files on their way. */
  #going = document.querySelector<HTMLElement>("#going")!;
  /** Shows where files would go while someone drags them. */
  #target = document.querySelector<HTMLElement>("#target")!;
  #tell: (input: Input) => void;
  /** Those that the page chooses are below zero, and the others above. */
  #keys = 0;
  #home: string | undefined;
  #folder: Folder | undefined;
  #column: Column = "name";
  #canSend = false;
  #canGet = false;
  #canPause = false;
  /** Other windows that show what is on its way. */
  #others: HTMLDialogElement[] = [];
  /** Whether there is a desktop to drop something on. */
  isReady = (): boolean => false;
  onClose = (): void => {};

  constructor(tell: (input: Input) => void) {
    this.#tell = tell;
    dialog.setUp(this.#window, () => {
      this.#attach();
      this.onClose();
    });
    const upload = this.#window.querySelector<HTMLButtonElement>(".upload")!;
    const uploads = this.#window.querySelector<HTMLElement>("#uploads")!;
    // Browsers can't offer files and folders in one dialog, and some can't choose folders at all.
    const canChooseFolders = "webkitdirectory" in HTMLInputElement.prototype;
    if (canChooseFolders) {
      menu.setUp(upload, uploads);
    }
    const files = canChooseFolders ? uploads.querySelector<HTMLElement>(".files")! : upload;
    this.#offer(files, "[multiple]", (files) => this.#upload(files));
    this.#offer(uploads.querySelector<HTMLElement>(".folder")!, "[webkitdirectory]", (files) => {
      foldersOf(files).forEach(({ name, is }) => void this.#uploadFolder(name, is));
    });
    this.#up.addEventListener("click", () => this.#list(above(this.#folder?.path ?? "")));
    const heads = this.#window.querySelectorAll<HTMLElement>("th[data-column]");
    for (const head of heads) {
      head.addEventListener("click", () => {
        this.#column = head.dataset.column as Column;
        heads.forEach((other) => (other.ariaSort = other === head ? sortOf(this.#column) : "none"));
        this.#showRows();
      });
    }
    this.#followDrags();
    // Leaving the page ends them.
    addEventListener("beforeunload", (event) => {
      if (this.#going.querySelector("[data-state=going], [data-state=waiting], [data-state=paused]")) {
        event.preventDefault();
      }
    });
  }

  allow(canSend: boolean, canGet: boolean, canPause = false): void {
    this.#canSend = canSend;
    this.#canGet = canGet;
    this.#canPause = canPause;
    this.#window.querySelector<HTMLElement>(".upload")!.hidden = !canSend;
    if (!canSend && !canGet) {
      this.close();
    }
  }

  get isAllowed(): boolean {
    return this.#canSend || this.#canGet;
  }

  /** What is on its way shows in these windows while they are open. */
  goWith(...windows: HTMLDialogElement[]): void {
    this.#others = windows;
    windows.forEach((window) => window.addEventListener("toggle", () => this.#attach()));
  }

  open(): void {
    this.#window.dataset.can = this.#canGet ? "browse" : "send";
    if (this.#canGet) {
      // What is there may have changed.
      this.#list(this.#folder?.path ?? "");
    } else {
      this.#folder = undefined;
      this.#note.textContent = "Choose files to upload to the Downloads folder.";
    }
    this.#window.showModal();
    this.#attach();
  }

  close(): void {
    this.#window.close();
  }

  /** There is no desktop any more. */
  clear(): void {
    this.allow(false, false);
    this.#home = this.#folder = undefined;
    this.#rows.replaceChildren();
    this.#way.replaceChildren();
    this.#going.replaceChildren();
  }

  /** While the window is open, nothing outside of it can be seen or clicked. */
  #attach(): void {
    const open = [this.#window, ...this.#others].find((window) => window.open);
    const around = open ?? document.querySelector("#over")!;
    around.append(this.#going, this.#target);
  }

  #list(folder: string): void {
    this.#tell({ does: "list", folder });
  }

  show(folder: Folder): void {
    const isNew = folder.path !== this.#folder?.path;
    if (folder.problem === "") {
      this.#home ??= folder.path;
    }
    this.#folder = folder;
    this.#way.replaceChildren(
      ...(folder.path === "" ? [] : steps(folder.path, this.#home)).map(({ name, path }, i, all) => {
        const step = document.createElement("li");
        const button = document.createElement("button");
        button.type = "button";
        button.textContent = name;
        if (i === all.length - 1) {
          button.ariaCurrent = "true";
        }
        button.addEventListener("click", () => this.#list(path));
        step.append(button);
        return step;
      }),
    );
    // A long way shows its end.
    this.#way.scrollLeft = this.#way.scrollWidth;
    this.#up.disabled = folder.path === "/";
    this.#showRows();
    if (isNew) {
      this.#rows.closest("div")!.scrollTop = 0;
    }
  }

  #showRows(): void {
    const { path = "", problem = "", entries = [] } = this.#folder ?? {};
    const shown = sorted(entries, this.#column);
    this.#note.textContent = problem || (shown.length === 0 ? "This folder is empty." : "");
    this.#rows.replaceChildren(
      ...shown.map((entry) => this.#row(entry, `${path === "/" ? "" : path}/${entry.name}`)),
    );
  }

  #row(entry: Entry, path: string): HTMLElement {
    const { name, isFolder, changed } = entry;
    const row = document.createElement("tr");
    row.innerHTML = `<td><button type="button">${icon(isFolder ? "folder" : "file")}<span></span></button><td><td>`;
    const button = row.querySelector("button")!;
    button.querySelector("span")!.textContent = button.title = name;
    row.cells[1]!.textContent = when(changed);
    row.cells[2]!.textContent = isFolder ? "" : size(entry.size);
    if (isFolder) {
      row.className = "folder";
      row.addEventListener("click", () => this.#list(path));
    } else {
      button.ariaLabel = `Download ${name}`;
      button.insertAdjacentHTML("beforeend", icon("download"));
      button.addEventListener("click", () => {
        this.#tell({ does: "download", path, size: entry.size });
      });
    }
    return row;
  }

  /** This button lets someone choose what to upload. */
  #offer(button: HTMLElement, chooser: string, upload: (files: File[]) => void): void {
    const input = this.#window.querySelector<HTMLInputElement>(chooser)!;
    button.addEventListener("click", () => input.click());
    input.addEventListener("change", () => {
      upload([...input.files!]);
      input.value = "";
    });
  }

  /** To the folder that the window shows, or else to the one for downloads. */
  #upload(files: File[]): void {
    if (files.length > 0) {
      this.#tell({ does: "upload", files, folder: this.#shown?.path ?? "" });
    }
  }

  async #uploadFolder(name: string, inside: Item["is"] | Promise<Item["is"]>): Promise<void> {
    const key = --this.#keys;
    this.#tell({ does: "upload folder", key, name, folder: this.#shown?.path ?? "" });
    this.#tell({ does: "fill folder", key, is: await inside });
  }

  /** The folder that someone sees now, if they can. */
  get #shown(): Folder | undefined {
    return this.#window.open && this.#folder?.problem === "" ? this.#folder : undefined;
  }

  #followDrags(): void {
    const hide = (): void => void (this.#target.hidden = true);
    const hasFiles = (event: DragEvent): boolean => !!event.dataTransfer?.types.includes("Files");
    addEventListener("dragover", (event) => {
      // The chat has taken it already.
      if (!hasFiles(event) || event.defaultPrevented) {
        hide();
        return;
      }
      // Otherwise the browser would leave this page and open the file.
      event.preventDefault();
      if (!this.#canSend || !this.isReady()) {
        event.dataTransfer!.dropEffect = "none";
        return;
      }
      event.dataTransfer!.dropEffect = "copy";
      const folder = this.#shown ? this.#nameOf(this.#shown.path) : "Downloads";
      this.#target.textContent = `Drop to upload to ${folder}`;
      this.#target.hidden = false;
    });
    addEventListener("dragleave", (event) => {
      // Not only from one element to the next.
      if (!event.relatedTarget) {
        hide();
      }
    });
    addEventListener("drop", (event) => {
      hide();
      if (!hasFiles(event) || event.defaultPrevented) {
        return;
      }
      event.preventDefault();
      if (!this.#canSend || !this.isReady()) {
        return;
      }
      const files: File[] = [];
      // They are all gone once this has returned.
      for (const item of event.dataTransfer!.items) {
        const entry = item.webkitGetAsEntry();
        const file = item.getAsFile();
        if (entry?.isDirectory) {
          void this.#uploadFolder(entry.name, read(entry as FileSystemDirectoryEntry));
        } else if (file) {
          files.push(file);
        }
      }
      this.#upload(files);
    });
  }

  #nameOf(folder: string): string {
    return steps(folder, this.#home).at(-1)!.name;
  }

  /** Shows how far a file is. */
  follow(transfer: Transfer): void {
    const { key, state } = transfer;
    let row = this.#going.querySelector<HTMLElement>(`[data-key="${key}"]`);
    if (!row) {
      // Someone has stopped it already.
      if (state === "going" || state === "paused") {
        return;
      }
      row = document.createElement("li");
      row.dataset.key = String(key);
      row.innerHTML =
        `<strong></strong><small></small><progress></progress><button type="button" class="pause">${icon("pause")}${icon("play")}</button><button type="button" class="close"></button>`;
      row.querySelector("button.pause")!.addEventListener("click", () => {
        const isPaused = row!.dataset.state === "paused";
        this.#tell({ does: isPaused ? "resume copying" : "pause copying", key });
      });
      row.querySelector(".close")!.addEventListener("click", () => {
        this.#tell({ does: "stop copying", key });
        row!.remove();
      });
      this.#going.append(row);
    }
    row.dataset.state = state;
    const name = row.querySelector("strong")!;
    name.textContent = name.title = transfer.name;
    row.querySelector("small")!.textContent = this.#describe(transfer);
    const bar = row.querySelector("progress")!;
    const isMaking = transfer.percent !== undefined;
    bar.max = isMaking ? 100 : Math.max(1, transfer.size);
    bar.value = transfer.percent ?? transfer.bytes;
    bar.ariaLabel = transfer.name;
    const pause = row.querySelector<HTMLButtonElement>("button.pause")!;
    pause.hidden = state !== "paused" && !(state === "going" && this.#canPause && !transfer.isPrint && !isMaking);
    pause.title = pause.ariaLabel = state === "paused" ? "Resume" : "Pause";
    const close = row.querySelector<HTMLButtonElement>(".close")!;
    close.title = close.ariaLabel = state === "done" || state === "failed" ? "Dismiss" : "Cancel";
    if (state === "done") {
      setTimeout(() => row.remove(), transfer.isUpload ? DONE.upload : DONE.download);
      if (transfer.isUpload && this.#shown?.path === transfer.text) {
        this.#list(transfer.text);
      }
    }
  }

  #describe({ state, isUpload, isPrint, bytes, size: all, percent, text }: Transfer): string {
    switch (state) {
      case "waiting":
        return "Waiting";
      case "going":
        if (percent !== undefined) {
          return `Exporting, ${percent}%`;
        }
        return `${isUpload ? "Uploading" : "Downloading"}, ${size(bytes)} of ${size(all)}`;
      case "paused":
        return `Paused, ${size(bytes)} of ${size(all)}`;
      case "done":
        if (isPrint) {
          return "Ready to print";
        }
        return isUpload ? `Uploaded to ${this.#nameOf(text)}` : "Downloaded";
      case "failed":
        return text;
    }
  }
}

/** For names, `ascending` is from A to Z. */
function sortOf(column: Column): string {
  return column === "name" ? "ascending" : "descending";
}
