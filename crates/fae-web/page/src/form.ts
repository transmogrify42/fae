// The form on the cover: a password, an account, a question, or which desktop to open.

export type Field = {
  label: string;
  isSecret?: boolean;
  /** What is in it already. */
  value?: string;
  /** What password managers call it. */
  kind: "username" | "current-password" | "one-time-code";
};

/** What someone can do instead of filling in the fields. */
export type Other = {
  text: string;
  /** Leads from there to the fields. */
  between: string;
  done: () => void;
};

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

  /** Calls `done` with what the person has written in each field. */
  ask(fields: Field[], button: string, done: (values: string[]) => void, other?: Other): void {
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
    if (other) {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "main";
      button.textContent = other.text;
      button.addEventListener("click", () => {
        this.hide();
        other.done();
      });
      const between = document.createElement("p");
      between.textContent = other.between;
      parts.unshift(button, ...(fields.length > 0 ? [between] : []));
    }
    this.#show(fields.length > 0 ? [...parts, submit] : parts, done);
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
