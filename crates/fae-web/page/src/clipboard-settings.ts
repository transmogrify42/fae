// The window where someone decides about the history of their clipboard.

import type { Rules, Wanted } from "./clippings.ts";
import * as dialog from "./dialog.ts";

/** How long the question stays whether someone is sure. */
const SURE = 6000;

export class ClipboardSettings {
  #window = document.querySelector<HTMLDialogElement>("#clipboard-settings")!;
  #isOn = this.#find<HTMLInputElement>("[name=on]");
  #days = this.#find<HTMLSelectElement>("[name=days]");
  #clear = this.#find<HTMLButtonElement>(".clear");
  #isSure: number | undefined;
  #rules: Rules | undefined;
  onClear = (): void => {};
  onClose = (): void => {};

  constructor(ask: (wanted: Wanted) => void) {
    dialog.setUp(this.#window, () => {
      this.#stopAsking();
      this.onClose();
    });
    const set = (): void => ask({ does: "set", isOn: this.#isOn.checked, days: Number(this.#days.value) });
    this.#isOn.addEventListener("change", set);
    this.#days.addEventListener("change", set);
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

  set rules(rules: Rules) {
    this.#rules = rules;
    this.#show();
  }

  #show(): void {
    const { isOn, days } = this.#rules!.settings;
    this.#isOn.checked = isOn;
    // The nearest of those that are there.
    const all = [...this.#days.options].map(({ value }) => Number(value));
    this.#days.value = String(all.find((one) => one >= days) ?? all.at(-1));
  }

  open(): void {
    this.#show();
    this.#window.showModal();
  }

  close(): void {
    this.#window.close();
  }
}
