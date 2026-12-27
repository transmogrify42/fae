// The window where someone decides about the history of their clipboard.

import type { Holder } from "./clippings.ts";
import * as dialog from "./dialog.ts";
import type { Keeping } from "./keeping.ts";

/** How long the question stays whether someone is sure. */
const SURE = 6000;

export class ClipboardSettings {
  #window = document.querySelector<HTMLDialogElement>("#clipboard-settings")!;
  #isOn = this.#find<HTMLInputElement>("[name=on]");
  #days = this.#find<HTMLSelectElement>("[name=days]");
  #clear = this.#find<HTMLButtonElement>(".clear");
  #isSure: number | undefined;
  #places = [...this.#window.querySelectorAll<HTMLInputElement>("[name=where]")];
  #where = this.#find<HTMLElement>("fieldset");
  #unlocking = this.#find<HTMLElement>(".unlocking");
  #sealed = this.#find<HTMLElement>("[value=certificate]");
  #devices = this.#find<HTMLElement>(".devices");
  #keeping: Keeping;
  onClear = (): void => {};
  onClose = (): void => {};

  constructor(keeping: Keeping) {
    this.#keeping = keeping;
    dialog.setUp(this.#window, () => {
      this.#stopAsking();
      this.onClose();
    });
    const set = (): void => keeping.set({ isOn: this.#isOn.checked, days: Number(this.#days.value) });
    this.#isOn.addEventListener("change", set);
    this.#days.addEventListener("change", set);
    for (const place of this.#places) {
      place.addEventListener("change", () => keeping.keepHere(place.value === "here"));
    }
    this.#clear.addEventListener("click", () => {
      if (this.#isSure === undefined) {
        this.#clear.textContent = "Clear everything?";
        this.#isSure = setTimeout(() => this.#stopAsking(), SURE);
      } else {
        this.#stopAsking();
        this.onClear();
      }
    });
  }

  #find<Kind extends HTMLElement>(what: string): Kind {
    return this.#window.querySelector<Kind>(what)!;
  }

  #stopAsking(): void {
    clearTimeout(this.#isSure);
    this.#isSure = undefined;
    this.#clear.textContent = "Clear";
  }

  /** Shows how it is now. */
  show(): void {
    const { state } = this.#keeping;
    if (!state) {
      return;
    }
    const { rules, isHere, code, holders } = state;
    const { isOn, days } = state.settings;
    const { isSealed } = rules.settings;
    this.#isOn.checked = isOn;
    this.#where.hidden = !(rules.thisComputer && (rules.signIn || rules.certificate));
    for (const place of this.#places) {
      place.checked = (place.value === "here") === isHere;
    }
    this.#unlocking.hidden = isHere || !(rules.signIn && rules.certificate);
    if (isSealed) {
      const { hasCertificate } = state;
      this.#sealed.querySelector("strong")!.textContent = hasCertificate ? "Your certificate" : "Your devices";
      this.#sealed.querySelector("small")!.textContent = hasCertificate
        ? "Only you can open it. Nobody can recover it if you lose the certificate"
        : "Only devices that you allow can open it. Nobody can recover it if you lose them all";
    }
    for (const way of this.#unlocking.querySelectorAll<HTMLButtonElement>("[role=menuitemradio]")) {
      const isChosen = (way.value === "certificate") === isSealed;
      way.ariaChecked = String(isChosen);
      way.disabled = !isChosen;
      if (isChosen) {
        this.#unlocking.querySelector("button")!.textContent = way.querySelector("strong")!.textContent;
      }
    }
    this.#devices.hidden = holders.length === 0 || code !== undefined;
    this.#devices.replaceChildren(...holders.map((holder) => this.#device(holder)));
    // The nearest of those that are there.
    const all = [...this.#days.options].map(({ value }) => Number(value));
    this.#days.value = String(all.find((one) => one >= days) ?? all.at(-1));
  }

  /** Another device or certificate that opens a sealed history, or asks for that. */
  #device(holder: Holder & { code: string }): HTMLElement {
    const [row, about, name, small] = ["div", "span", "strong", "small"].map((tag) => document.createElement(tag));
    const button = (text: string, act: () => void): HTMLElement => {
      const button = document.createElement("button");
      button.type = "button";
      button.textContent = text;
      button.ariaLabel = `${text} ${holder.name}`;
      button.addEventListener("click", act);
      return button;
    };
    const asks = holder.wrapped === "";
    name!.textContent = holder.name;
    small!.textContent = asks
      ? `Allow it if it shows ${holder.code}`
      : `This ${holder.isCertificate ? "certificate" : "device"} opens your history`;
    about!.append(name!, small!);
    row!.append(about!);
    if (asks) {
      row!.append(button("Allow", () => this.#keeping.allow(holder)));
    }
    row!.append(button("Remove", () => this.#keeping.forbid(holder)));
    return row!;
  }

  open(): void {
    this.show();
    this.#window.showModal();
  }

  close(): void {
    this.#window.close();
  }
}
