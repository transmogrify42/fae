// Questions to an agent about a part of a recording, or about all of them. Only the person who asks gets the answers.

import type { Input, Question } from "./between.ts";
import { render } from "./markdown.ts";

type Part = { from: number; to: number };

/** How agents write times. */
const TIME = /\[((?:[\da-f]+-[\da-f]+\/)?(?:\d+:)?\d{1,3}:\d{2})\]/g;

/** Such as 1:02:09, in milliseconds. */
export function milliseconds(time: string): number {
  return time.split(":").reduce((sum, part) => sum * 60 + Number(part), 0) * 1000;
}

/** Of the last question, whatever it was about. */
let last = 0;

/** Questions and answers, one after the other. */
export class Talk {
  #list: HTMLElement;
  #tell: (input: Input) => void;
  #number = 0;
  #agent = "";
  /** The answer that still grows. */
  #answer: HTMLElement | undefined;
  /** How to write a moment. The recording is empty if there is only one. */
  time = (_at: number, _recording: string): string => "";
  onSeek = (_at: number, _recording: string): void => {};

  constructor(list: HTMLElement, tell: (input: Input) => void) {
    this.#list = list;
    this.#tell = tell;
  }

  get isEmpty(): boolean {
    return this.#number === 0;
  }

  /** Nobody wants to know any more. */
  clear(): void {
    this.#number > 0 && this.#tell({ does: "stop asking" });
    this.#number = 0;
    this.#answer = undefined;
    this.#list.replaceChildren();
  }

  ask(question: Omit<Question, "number">): void {
    this.#stopWaiting();
    this.add("strong", question.text);
    this.#agent = question.agent;
    this.#answer = this.add("div", "");
    this.#answer.ariaBusy = "true";
    this.#number = last += 1;
    this.#tell({ does: "ask about recording", number: this.#number, ...question });
  }

  add(kind: string, text: string): HTMLElement {
    const node = document.createElement(kind);
    node.textContent = text;
    this.#list.append(node);
    node.scrollIntoView({ block: "nearest" });
    return node;
  }

  /** Nothing more comes for this one. */
  #stopWaiting(): void {
    if (this.#answer) {
      this.#answer.ariaBusy = null;
      this.#answer.textContent === "" && this.#answer.remove();
    }
  }

  hear({ number, text, isDone, problem }: { number: number; text: string; isDone: boolean; problem: string }): void {
    const answer = this.#answer;
    if (!answer || number !== this.#number) {
      return;
    }
    const isAtEnd = this.#list.scrollHeight - this.#list.scrollTop - this.#list.clientHeight < 40;
    answer.replaceChildren(...render(text, []));
    this.#link(answer);
    if (problem !== "") {
      const reason = document.createElement("p");
      reason.className = "problem";
      reason.textContent = `${this.#agent} can’t answer. ${problem}`;
      answer.append(reason);
    }
    if (isDone) {
      answer.ariaBusy = null;
    }
    if (isAtEnd) {
      this.#list.scrollTop = this.#list.scrollHeight;
    }
  }

  /** People can click on the times. */
  #link(answer: HTMLElement): void {
    const walker = document.createTreeWalker(answer, NodeFilter.SHOW_TEXT);
    const texts: Text[] = [];
    while (walker.nextNode()) {
      texts.push(walker.currentNode as Text);
    }
    for (const text of texts) {
      // Every second part is a time.
      const parts = text.data.split(TIME);
      if (parts.length > 1) {
        text.replaceWith(...parts.map((part, i) => (i % 2 === 0 ? part : this.#moment(part))));
      }
    }
  }

  #moment(place: string): HTMLElement {
    const [time, recording = ""] = place.split("/").reverse() as [string, string?];
    const at = milliseconds(time);
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = this.time(at, recording);
    button.addEventListener("click", () => this.onSeek(at, recording));
    return button;
  }
}

/** The panel for questions about a part. */
export class Asking {
  #panel: HTMLElement;
  #ideas: HTMLElement;
  #form: HTMLFormElement;
  #question: HTMLInputElement;
  #agents: HTMLSelectElement;
  readonly talk: Talk;
  #about = "";
  /** The recording, what the clock said when it started, and which part someone means. */
  where = (): { recording: string; clock: string; part: Part; name: string } => {
    throw new Error("Nobody watches anything");
  };

  constructor(panel: HTMLElement, tell: (input: Input) => void) {
    this.#panel = panel;
    this.talk = new Talk(panel.querySelector(".talk")!, tell);
    this.#ideas = panel.querySelector(".ideas")!;
    this.#form = panel.querySelector("form")!;
    this.#question = panel.querySelector("input")!;
    this.#agents = panel.querySelector("select")!;
    this.#form.addEventListener("submit", (event) => {
      event.preventDefault();
      this.#ask(this.#question.value.trim());
    });
    this.#ideas.addEventListener("click", ({ target }) => {
      target instanceof HTMLButtonElement && this.#ask(target.textContent!);
    });
  }

  set agents(names: string[]) {
    const chosen = this.#agents.value;
    this.#agents.replaceChildren(...names.map((name) => new Option(name)));
    this.#agents.value = names.includes(chosen) ? chosen : (names[0] ?? "");
    this.#agents.hidden = names.length < 2;
  }

  get isOpen(): boolean {
    return !this.#panel.hidden;
  }

  open(): void {
    this.#panel.hidden = false;
    this.update();
    this.#question.focus();
  }

  close(): void {
    this.#panel.hidden = true;
  }

  /** Someone watches something else now. */
  clear(): void {
    this.close();
    this.talk.clear();
    this.#about = "";
    this.#question.value = "";
    this.#ideas.hidden = false;
  }

  /** They can have chosen another part. */
  update(): void {
    this.isOpen && (this.#panel.querySelector("h3")!.textContent = this.where().name);
  }

  #ask(text: string): void {
    if (text === "") {
      return;
    }
    const { recording, clock, part, name } = this.where();
    this.#question.value = "";
    this.#ideas.hidden = true;
    // Later questions can be about another part.
    if (this.#about !== "" && this.#about !== name) {
      this.talk.add("small", name);
    }
    this.#about = name;
    const [since, until] = [Math.floor(part.from), Math.ceil(part.to)];
    this.talk.ask({ agent: this.#agents.value, recording, since, until, clock, text });
  }
}
