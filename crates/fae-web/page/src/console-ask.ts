// The one dialog of the console. Every question goes through it.

export type Field = {
  name: string;
  /** None if the title says it already. Screen readers read `title` then. */
  label?: string;
  title?: string;
  kind: "text" | "password" | "lines" | "check" | "choice" | "file";
  value?: string;
  /** For a choice: what is kept, and what people read. */
  options?: [string, string][];
  /** Below the field. */
  note?: string;
  example?: string;
  isRequired?: boolean;
  /** Whether it is of use, with what the others say now. */
  when?: (values: Values) => boolean;
};

/** Checks are "yes" or "". Files are what is in them. */
export type Values = Record<string, string>;

export type Question = {
  title: string;
  about?: string;
  fields?: Field[];
  button: string;
  isBad?: boolean;
  /** What else can be done here. */
  others?: { button: string; act: () => void }[];
  act: (values: Values) => Promise<void>;
};

const dialog = document.querySelector<HTMLDialogElement>("#ask")!;
const form = dialog.querySelector("form")!;
const fields = dialog.querySelector<HTMLElement>("#fields")!;
const others = dialog.querySelector<HTMLElement>("#others")!;
const problem = dialog.querySelector<HTMLElement>(".problem")!;
const go = dialog.querySelector<HTMLButtonElement>("[type=submit]")!;

type Input = HTMLInputElement | HTMLTextAreaElement | HTMLFieldSetElement;

let asked: Question | undefined;
let done: () => void = () => {};
let shown: { field: Field; row: HTMLElement; input: Input }[] = [];

/** `then` is called when something was done. */
export function whenDone(then: () => void): void {
  done = then;
}

export function close(): void {
  dialog.close();
}

function make(field: Field): { field: Field; row: HTMLElement; input: Input } {
  if (field.kind === "choice") {
    const set = document.createElement("fieldset");
    set.ariaLabel = field.label ?? field.title ?? "";
    for (const [value, text] of field.options!) {
      const label = document.createElement("label");
      const input = document.createElement("input");
      input.type = "radio";
      input.name = `field-${field.name}`;
      input.value = value;
      input.checked = value === (field.value ?? field.options![0]![0]);
      label.append(input, text);
      set.append(label);
    }
    const row = document.createElement("div");
    row.className = "field";
    if (field.label) {
      const name = document.createElement("span");
      name.textContent = field.label;
      row.append(name);
    }
    row.append(set);
    return { field, row, input: set };
  }
  const row = document.createElement("label");
  row.className = field.kind === "check" ? "check" : "field";
  const input = document.createElement(field.kind === "lines" ? "textarea" : "input");
  if (input instanceof HTMLInputElement) {
    input.type = field.kind === "check" ? "checkbox" : field.kind;
    input.autocomplete = field.kind === "password" ? "new-password" : "off";
  } else {
    input.rows = 3;
    input.maxLength = 20_000;
  }
  input.required = field.isRequired ?? false;
  if (field.kind !== "file" && field.kind !== "check") {
    input.value = field.value ?? "";
    input.placeholder = field.example ?? "";
    input.spellcheck = false;
  }
  if (field.title) {
    input.ariaLabel = field.title;
  }
  const name = document.createElement("span");
  name.textContent = field.label ?? "";
  row.append(...(field.kind === "check" ? [input, name] : field.label ? [name, input] : [input]));
  return { field, row, input };
}

function valueOf(input: Input): string {
  if (input instanceof HTMLFieldSetElement) {
    return input.querySelector<HTMLInputElement>(":checked")?.value ?? "";
  }
  if (input.type === "checkbox") {
    return (input as HTMLInputElement).checked ? "yes" : "";
  }
  return input.type === "file" ? "" : input.value;
}

function values(): Values {
  return Object.fromEntries(shown.map(({ field, input }) => [field.name, valueOf(input)]));
}

/** Only what is of use can be seen, and has to be filled in. */
function sort(): void {
  const now = values();
  for (const { field, row, input } of shown) {
    row.hidden = field.when ? !field.when(now) : false;
    input.disabled = row.hidden;
  }
}

async function readAll(): Promise<Values> {
  const all = values();
  for (const { field, row, input } of shown) {
    const file = input instanceof HTMLInputElement ? input.files?.[0] : undefined;
    if (row.hidden) {
      all[field.name] = "";
    } else if (file) {
      all[field.name] = await file.text();
    }
  }
  return all;
}

export function ask(question: Question): void {
  asked = question;
  dialog.querySelector("h2")!.textContent = question.title;
  dialog.querySelector("p")!.textContent = question.about ?? "";
  shown = (question.fields ?? []).map(make);
  fields.replaceChildren(
    ...shown.map(({ field, row }) => {
      if (field.note) {
        const note = document.createElement("small");
        note.textContent = field.note;
        row.append(note);
      }
      return row;
    }),
  );
  others.replaceChildren(
    ...(question.others ?? []).map(({ button, act }) => {
      const element = document.createElement("button");
      element.type = "button";
      element.textContent = button;
      element.addEventListener("click", act);
      return element;
    }),
  );
  sort();
  problem.textContent = "";
  go.textContent = question.button;
  go.className = question.isBad ? "bad" : "main";
  go.disabled = false;
  if (!dialog.open) {
    dialog.showModal();
  }
}

fields.addEventListener("change", sort);
dialog.querySelector(".cancel")!.addEventListener("click", close);
form.addEventListener("submit", (event) => {
  event.preventDefault();
  go.disabled = true;
  problem.textContent = "";
  const now = asked!;
  readAll()
    .then((all) => now.act(all))
    .then(
      () => {
        // First, so that the focus goes back to where it was while that is still there.
        if (asked === now) {
          close();
        }
        done();
      },
      (reason: unknown) => {
        problem.textContent = (reason as Error).message || "Can\u2019t reach the service.";
        go.disabled = false;
      },
    );
});
