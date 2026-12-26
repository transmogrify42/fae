// The form on the cover: a password, an account, a question, or which desktop to open.

export type Field = {
  label: string;
  isSecret?: boolean;
  /** What is in it already. */
  value?: string;
  /** What password managers call it. */
  kind: "username" | "current-password" | "one-time-code";
};

/** What someone can do instead of filling in the fields. What is minor comes after them. */
export type Other = { text: string; done: () => void; isMinor?: boolean };

export class Form {
  #form: HTMLFormElement;
  #done: ((values: string[]) => void) | undefined;

  constructor(form: HTMLFormElement) {
    this.#form = form;
    form.addEventListener("submit", (event) => {
      event.preventDefault();
      const inputs = [...form.querySelectorAll("input")];
      const done = this.#done;
      this.hide();
      done?.(inputs.map((input) => input.value));
    });
  }

  get isShown(): boolean {
    return !this.#form.hidden;
  }

  hide(): void {
    this.#done = undefined;
    this.#form.hidden = true;
    // A password has no reason to stay there.
    this.#form.replaceChildren();
  }

  /** Calls `done` with what the person has written in each field. `others` come first, and
   * `between` leads from them to the fields. */
  ask(
    fields: Field[],
    button: string,
    done: (values: string[]) => void,
    others: Other[] = [],
    between = "",
  ): void {
    const parts: HTMLElement[] = fields.map(({ label, isSecret, value = "", kind }) => {
      const input = document.createElement("input");
      input.type = isSecret ? "password" : "text";
      input.autocomplete = kind;
      input.autocapitalize = "off";
      input.spellcheck = false;
      input.required = true;
      input.value = value;
      const whole = document.createElement("label");
      whole.append(label, input);
      return whole;
    });
    const submit = document.createElement("button");
    submit.type = "submit";
    submit.textContent = button;
    const buttons = others.map(({ text, done, isMinor }, index) => {
      const button = document.createElement("button");
      button.type = "button";
      button.classList.toggle("main", index === 0 && !isMinor);
      button.textContent = text;
      button.addEventListener("click", () => {
        this.hide();
        done();
      });
      return button;
    });
    if (fields.length === 0) {
      return this.#show(buttons, undefined);
    }
    const isMinor = (_: unknown, index: number) => others[index]!.isMinor;
    const [minor, major] = [buttons.filter(isMinor), buttons.filter((_, index) => !isMinor(_, index))];
    const lead = document.createElement("p");
    lead.textContent = between;
    this.#show([...major, ...(major.length > 0 ? [lead] : []), ...parts, submit, ...minor], done);
  }

  /** Offers these, with something smaller to say about each. Calls `done` with the position of
   * the one that the person picks. */
  choose(offers: { text: string; about: string }[], done: (index: number) => void): void {
    this.#show(
      offers.map(({ text, about }, index) => {
        const button = document.createElement("button");
        button.type = "button";
        const small = document.createElement("small");
        small.textContent = about;
        button.append(text, " ", small);
        button.addEventListener("click", () => {
          this.hide();
          done(index);
        });
        return button;
      }),
      undefined,
    );
  }

  #show(parts: HTMLElement[], done: ((values: string[]) => void) | undefined): void {
    this.#done = done;
    this.#form.replaceChildren(...parts);
    this.#form.hidden = false;
    const controls = [...this.#form.querySelectorAll<HTMLElement>("input, button")];
    const isEmpty = (control: HTMLElement) => !(control instanceof HTMLInputElement && control.value);
    controls.find(isEmpty)?.focus();
  }
}
