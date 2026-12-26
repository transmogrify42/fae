// The console, where administrators see all desktops and servers. It only uses what the README
// describes for other programs too.

import { Account, TO_CONSOLE } from "./account.ts";
import { Chart, type Measure, type Period, paintCount, paintLoad, summary } from "./console-charts.ts";
import { ask, close, whenDone } from "./console-ask.ts";
import { type Known, People } from "./console-people.ts";
import { type Column, Table, acting, button, offer, write } from "./console-table.ts";
import {
  type Desktop,
  type Server,
  type Status,
  connection,
  csv,
  headline,
  hours,
  memory,
  percent,
  several,
  speed,
  time,
} from "./console-text.ts";

/** How often it looks. */
const OFTEN = 10_000;

const find = <T extends Element>(what: string): T => document.querySelector<T>(what)!;
const title = find("h1");
const about = find("#about");
const main = find<HTMLElement>("main");

class Problem extends Error {
  code: number;
  constructor(code: number, reason: string) {
    super(reason);
    this.code = code;
  }
}

async function call(path: string, body?: object): Promise<unknown> {
  const { token } = Account.recall() ?? { token: new Uint8Array() };
  const text = btoa(String.fromCharCode(...token))
    .replaceAll("+", "-")
    .replaceAll("/", "_")
    .replaceAll("=", "");
  const answer = await fetch(path, {
    method: body ? "POST" : "GET",
    headers: { Authorization: `Bearer ${text}` },
    ...(body && { body: JSON.stringify(body) }),
  });
  const json = (await answer.json()) as { problem?: string };
  if (!answer.ok) {
    throw new Problem(answer.status, json.problem ?? "");
  }
  return json;
}

/** Without a session, people sign in where everyone does, and come back. */
function signIn(): void {
  Account.forget();
  sessionStorage.setItem(TO_CONSOLE, "");
  location.assign("/");
}

// What is there now.

type Row = Desktop & { server: string };

let status: Status | undefined;
let stopped = false;

/** The pages about people, for those who may see them. */
const ABOUT_PEOPLE = ["users", "authentication"];
let known: Known | undefined;

async function look(): Promise<void> {
  try {
    status = (await call("/api/status")) as Status;
    if (status.mayAdminister && ABOUT_PEOPLE.includes(view())) {
      await lookAtPeople();
    }
  } catch (reason) {
    if (reason instanceof Problem && reason.code === 401) {
      stopped = true;
      signIn();
    } else if (reason instanceof Problem && reason.code === 403) {
      stopped = true;
      main.hidden = true;
      title.textContent = "This is for administrators";
      const back = document.createElement("a");
      back.href = "/";
      back.textContent = "Go to your desktops";
      about.replaceChildren(`${reason.message}\n`, back);
    } else {
      about.textContent = "Can\u2019t reach the service. What you see is from before.";
    }
    return;
  }
  show();
}

function show(): void {
  if (!status) {
    return;
  }
  const { you, mayManage } = status;
  find("#you").textContent = you;
  main.hidden = false;
  const hasDesktops = status.servers.some(({ desktops }) => desktops?.length);
  find<HTMLElement>("#message-all").hidden = !mayManage || !hasDesktops;
  const hasGpu = status.servers.some(({ load }) => load?.graphics != null);
  find("#servers table").classList.toggle("no-gpu", !hasGpu);
  showView();
  if (status.isOwn) {
    return;
  }
  servers.show(status.servers, (row, { problem }) => row.classList.toggle("gone", problem !== undefined));
  showDesktops();
}

function setText(element: Element, text: string): void {
  // Screen readers would say it again.
  if (element.textContent !== text) {
    element.textContent = text;
  }
}

function meter(cell: HTMLElement, share: number | null | undefined): void {
  if (share == null) {
    write(cell, "");
    return;
  }
  const bar = cell.querySelector<HTMLElement>(".meter") ?? document.createElement("span");
  bar.className = "meter";
  bar.classList.toggle("full", share >= 0.9);
  bar.style.setProperty("--used", String(Math.min(share, 1)));
  setText(bar, percent(share));
  if (!bar.isConnected) {
    cell.replaceChildren(bar);
  }
}

function complain(reason: unknown): void {
  about.textContent = (reason as Error).message;
}

const load = (part: Measure): Column<Server>["by"] => (server) => server.load?.[part] ?? -1;

const POWER = { off: "Off", "turning on": "Turning on" };

const servers = new Table<Server>(
  find("#servers table"),
  [
    {
      title: "Server",
      by: ({ name }) => name,
      show: (cell, { name, problem, power, load }) =>
        write(cell, name, problem ?? (load ? `${load.processors} processors` : POWER[power!])),
    },
    { title: "CPU", by: load("processor"), show: (cell, server) => meter(cell, server.load?.processor) },
    { title: "Memory", by: load("memory"), show: (cell, server) => meter(cell, server.load?.memory) },
    { title: "GPU", by: load("graphics"), show: (cell, server) => meter(cell, server.load?.graphics) },
    { title: "Encoder", by: load("encoder"), show: (cell, server) => meter(cell, server.load?.encoder) },
    {
      title: "Desktops",
      isNumber: true,
      by: ({ desktops }) => desktops?.length ?? -1,
      show: (cell, { desktops }) => write(cell, desktops ? String(desktops.length) : ""),
    },
    {
      title: "New desktops",
      show: (cell, server) => showRest(cell, server),
    },
    {
      title: "",
      show: (cell, { name, power, desktops }) => {
        cell.className = "actions";
        const mayManage = status?.mayManage ?? false;
        const canTurn = mayManage && (status?.canTurn ?? false);
        offer(cell, "Message", mayManage && !!desktops?.length, `Message everyone on ${name}`, () =>
          message(`everyone on ${name}`, { server: name }),
        );
        offer(cell, "Turn on", canTurn && power === "off", `Turn ${name} on`, () => {
          order({ does: "turn", server: name, on: true }).catch(complain);
        });
        offer(cell, "Turn off", canTurn && power === undefined, `Turn ${name} off`, () => turnOff(name, desktops ?? []));
      },
    },
  ],
  ({ name }) => name,
);

function showRest(cell: HTMLElement, { name, load, isResting }: Server): void {
  if (load === undefined) {
    cell.replaceChildren();
    return;
  }
  let rest = cell.querySelector("input");
  if (!rest) {
    rest = document.createElement("input");
    rest.type = "checkbox";
    rest.role = "switch";
    rest.addEventListener("change", ({ currentTarget }) => acting.get(currentTarget as HTMLElement)?.());
    cell.replaceChildren(rest);
  }
  const element = rest;
  element.ariaLabel = `New desktops on ${name}`;
  element.disabled = !status?.mayManage;
  element.checked = !isResting;
  acting.set(element, () => {
    void order({ does: "rest", server: name, rests: !element.checked }).catch((reason: unknown) => {
      element.checked = !element.checked;
      complain(reason);
    });
  });
}

const desktops = new Table<Row>(
  find("#desktops table"),
  [
    { title: "Person", by: ({ owner }) => owner, show: (cell, { owner }) => write(cell, owner) },
    {
      title: "Desktop",
      by: ({ name, program }) => name || program,
      show: (cell, { name, display, program, pool }) => write(cell, name || `Desktop ${display}`, pool ? `${pool}, ${program}` : program),
    },
    { title: "Server", by: ({ server }) => server, show: (cell, { server }) => write(cell, server) },
    {
      title: "Open for",
      by: ({ since }) => -since,
      show: (cell, { since }) => write(cell, time(Math.max(Date.now() / 1000 - since, 0) / 60)),
    },
    {
      title: "Connection",
      by: ({ people }) => connection(people)[0]!,
      show: (cell, { people }) => {
        const [quality, others] = connection(people);
        write(cell, quality!, others);
      },
    },
    {
      title: "Uses",
      by: ({ use }) => use?.processors ?? -1,
      show: (cell, { use }) => {
        const gpu = use && use.graphics > 0 ? `, ${percent(use.graphics)} GPU` : "";
        write(cell, use ? `${use.processors.toFixed(1)} CPU, ${memory(use.memory)}${gpu}` : "");
      },
    },
    {
      title: "",
      show: (cell, { server, owner, display, name, people }) => {
        cell.className = "actions";
        if (!status?.mayManage) {
          cell.replaceChildren();
          return;
        }
        const what = name ? `desktop \u201c${name}\u201d` : `desktop ${display}`;
        const place = { server, display };
        offer(cell, "Message", people.length > 0, `Message ${owner} on ${what}`, () => message(owner, place));
        button(cell, "End", `End ${owner}\u2019s ${what}`, () => end(owner, what, place));
      },
    },
  ],
  ({ server, display }) => `${server} ${display}`,
);

const search = find<HTMLInputElement>("#desktops input");
search.addEventListener("input", () => showDesktops());

function showDesktops(): void {
  const all = (status?.servers ?? []).flatMap(({ name, desktops = [] }) =>
    desktops.map((desktop) => ({ ...desktop, server: name })),
  );
  const wanted = search.value.trim().toLowerCase();
  const found = all.filter((row) =>
    [row.owner, row.name, row.program, row.pool, row.server, `desktop ${row.display}`].some((text) =>
      text.toLowerCase().includes(wanted),
    ),
  );
  desktops.show(found);
  find<HTMLElement>("#desktops .wide").hidden = found.length === 0;
  search.hidden = all.length === 0;
  const empty = find<HTMLElement>("#desktops .empty");
  empty.hidden = found.length > 0;
  setText(empty, all.length === 0 ? "Desktops show up here when people sign in and start one." : "Nothing matches.");
}

// What to do.

async function tell(what: object): Promise<void> {
  await call("/api/orders", what);
}

async function order(what: object): Promise<void> {
  await tell(what);
  await look();
}

function message(whom: string, place: object): void {
  ask({
    title: `Message ${whom}`,
    about: "It stays on their screen until they close it.",
    fields: [{ name: "text", title: "Message", kind: "lines", isRequired: true }],
    button: "Send",
    act: ({ text }) => tell({ does: "announce", ...place, text }),
  });
}

find("#message-all").addEventListener("click", () => message("everyone", {}));

function end(owner: string, what: string, place: object): void {
  ask({
    title: `End ${owner}\u2019s ${what}?`,
    about: "Its apps close, and work that isn\u2019t saved is lost.",
    fields: [{ name: "also", label: `Also sign ${owner} out everywhere`, kind: "check" }],
    button: "End desktop",
    isBad: true,
    act: async ({ also }) => {
      if (also) {
        await tell({ does: "sign-out", person: owner });
      }
      await tell({ does: "end", ...place });
    },
  });
}

function turnOff(server: string, desktops: Desktop[]): void {
  const count = several(desktops.length, "desktop");
  ask({
    title: `Turn ${server} off?`,
    about:
      desktops.length === 0
        ? "It goes on again when people need it."
        : `${count} there will end, and work that isn\u2019t saved is lost.`,
    button: "Turn off",
    isBad: desktops.length > 0,
    act: () => tell({ does: "turn", server, on: false }),
  });
}

// Who can sign in.

const people = new People(
  async (what) => {
    await call("/api/people", what);
    await lookAtPeople();
  },
  (text) => {
    said = text;
    showView();
  },
);

/** What came of the last thing that someone did there. */
let said = "";

async function lookAtPeople(): Promise<void> {
  known = (await call("/api/people")) as Known;
  people.show(known);
  showView();
}

whenDone(() => void look());

// What was there before.

type Person = {
  name: string;
  minutesOpen: number;
  minutesConnected: number;
  milliseconds: number | null;
  kilobits: number | null;
  processors: number | null;
  memory: number | null;
  graphics: number | null;
};

type History = Period & { people: Person[] };

const count = new Chart(find("#count"), "Desktops open and people connected over time", paintCount);
const loadChart = new Chart(
  find("#load"),
  "How busy each server was over time",
  paintLoad(() => find<HTMLInputElement>("[name=measure]:checked").value as Measure),
);

function legend(figure: Element, parts: [string, string][]): void {
  const list = document.createElement("ul");
  list.className = "legend";
  for (const [text, color] of parts) {
    const item = document.createElement("li");
    const key = document.createElement("i");
    key.style.setProperty("--color", color);
    item.append(key, text);
    list.append(item);
  }
  figure.prepend(list);
}

legend(find("#count"), [
  ["Desktops open", "var(--desktops)"],
  ["People connected", "var(--people)"],
]);

const number = (
  title: string,
  by: (person: Person) => number | null,
  text: (value: number) => string,
): Column<Person> => ({
  title,
  isNumber: true,
  by: (person) => by(person) ?? -1,
  show: (cell, person) => {
    const value = by(person);
    write(cell, value === null ? "" : text(value));
  },
});

const columns: Column<Person>[] = [
  { title: "Person", by: ({ name }) => name, show: (cell, { name }) => write(cell, name) },
  number("Desktop open", ({ minutesOpen }) => minutesOpen, hours),
  number("Connected", ({ minutesConnected }) => minutesConnected, hours),
  number("Delay", ({ milliseconds }) => milliseconds, (value) => `${Math.round(value)} ms`),
  number("Data", ({ kilobits }) => kilobits, speed),
  number("CPU", ({ processors }) => processors, (value) => value.toFixed(1)),
  number("Memory", ({ memory }) => memory, memory),
  number("GPU", ({ graphics }) => graphics, percent),
];
const usage = new Table<Person>(find("#usage table"), columns, ({ name }) => name, columns[1], true);

let past: History | undefined;

async function lookBack(): Promise<void> {
  const days = find<HTMLInputElement>("[name=days]:checked").value;
  const figures = document.querySelectorAll("figure");
  figures.forEach((figure) => figure.classList.add("waiting"));
  try {
    past = (await call(`/api/history?days=${days}`)) as History;
  } catch (reason) {
    // The next look at the status says what is wrong.
    if (reason instanceof Problem) {
      about.textContent = reason.message;
    }
    return;
  } finally {
    figures.forEach((figure) => figure.classList.remove("waiting"));
  }
  const isEmpty = past.points.length === 0;
  find<HTMLElement>("#charts").hidden = isEmpty;
  const empty = find<HTMLElement>("#usage .empty");
  empty.hidden = !isEmpty;
  setText(empty, "Nothing is written down for this time yet. The first numbers show up after 15 minutes.");
  if (!isEmpty) {
    count.show(past);
    loadChart.show(past);
    usage.show(past.people);
  }
  showView();
}

document.querySelectorAll("[name=days]").forEach((day) => day.addEventListener("change", () => void lookBack()));
document
  .querySelectorAll("[name=measure]")
  .forEach((measure) => measure.addEventListener("change", () => past && loadChart.show(past)));

find("#download").addEventListener("click", () => {
  if (!past) {
    return;
  }
  const names = [
    ["Person", "name"],
    ["Minutes open", "minutesOpen"],
    ["Minutes connected", "minutesConnected"],
    ["Delay in ms", "milliseconds"],
    ["Data in kbit/s", "kilobits"],
    ["Processors", "processors"],
    ["Memory in bytes", "memory"],
    ["GPU", "graphics"],
  ] as const;
  const rows = past.people.map((person) => names.map(([, key]) => person[key]));
  const file = new Blob([csv([names.map(([title]) => title), ...rows])], { type: "text/csv" });
  const link = document.createElement("a");
  link.href = URL.createObjectURL(file);
  link.download = "fae-people.csv";
  link.click();
  URL.revokeObjectURL(link.href);
});

// Which part of it is shown.

const ABOUT_SERVERS = ["servers", "desktops", "usage"];
const VIEWS = [...ABOUT_SERVERS, ...ABOUT_PEOPLE];

/** Those that are of use to this person here. */
function views(): string[] {
  const { isOwn, mayAdminister } = status ?? {};
  return [...(isOwn ? [] : ABOUT_SERVERS), ...(mayAdminister ? ABOUT_PEOPLE : [])];
}

function view(): string {
  const wanted = location.hash.slice(1);
  const all = status ? views() : VIEWS;
  return all.includes(wanted) ? wanted : all[0]!;
}

function showView(): void {
  const now = view();
  for (const name of VIEWS) {
    find<HTMLElement>(`section#${name}`).hidden = name !== now;
    const link = find<HTMLElement>(`nav a[href="#${name}"]`);
    link.ariaCurrent = name === now ? "page" : null;
    link.hidden = !views().includes(name);
  }
  if (!status) {
    return;
  }
  if (ABOUT_PEOPLE.includes(now)) {
    setText(title, now === "users" ? "Users" : "Authentication");
    const why = now === "users" ? "Who can sign in, and what they may open." : "How people prove who they are.";
    setText(about, said || why);
    return;
  }
  const line = headline(status.servers);
  const isPast = now === "usage" && past !== undefined && past.points.length > 0;
  setText(title, isPast ? summary(past!) : line.title);
  setText(about, line.about);
}

addEventListener("hashchange", () => {
  scrollTo(0, 0);
  close();
  said = "";
  showView();
  if (ABOUT_PEOPLE.includes(view())) {
    void look();
  }
  if (view() === "usage") {
    void lookBack();
  }
});

if (Account.recall()) {
  for (await look(), view() === "usage" && void lookBack(); !stopped; await look()) {
    await new Promise((resolve) => setTimeout(resolve, OFTEN));
  }
} else {
  signIn();
}
