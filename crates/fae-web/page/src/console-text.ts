// How the console writes numbers and what it says about the servers.

export type Viewer = {
  name: string;
  role: string;
  address: string | null;
  kilobits: number;
  pictures: number;
  milliseconds: number;
};

export type Use = { processors: number; memory: number; graphics: number; encoder: number };

export type Desktop = {
  display: number;
  name: string;
  owner: string;
  account: string;
  program: string;
  pool: string;
  since: number;
  people: Viewer[];
  use: Use | null;
};

export type Load = {
  processors: number;
  processor: number | null;
  memory: number | null;
  graphics: number | null;
  encoder: number | null;
};

export type Server = {
  name: string;
  /** Why it doesn't say anything. Then the rest isn't there. */
  problem?: string;
  /** Only while it isn't there because nobody needs it, or not yet. */
  power?: "off" | "turning on";
  load?: Load;
  isResting?: boolean;
  desktops?: Desktop[];
};

export type Status = {
  you: string;
  mayManage: boolean;
  /** Whether they may change who can sign in, and how. */
  mayAdminister: boolean;
  /** Whether this is one person's own service, which has no servers to show. */
  isOwn?: boolean;
  isGateway: boolean;
  canTurn: boolean;
  servers: Server[];
};

export function several(count: number, one: string, more = `${one}s`): string {
  return `${count.toLocaleString()} ${count === 1 ? one : more}`;
}

/** The names, for a sentence. */
export function list(names: string[]): string {
  return new Intl.ListFormat("en", { type: "conjunction" }).format(names);
}

/** What an administrator wants to know first, and what needs them. */
export function headline(servers: Server[]): { title: string; about: string } {
  const here = servers.filter(({ load }) => load !== undefined);
  const off = servers.filter(({ power }) => power === "off");
  const away = servers.filter(({ problem }) => problem !== undefined).map(({ name }) => name);
  const resting = here.filter(({ isResting }) => isResting).map(({ name }) => name);
  const desktops = here.reduce((sum, server) => sum + (server.desktops?.length ?? 0), 0);
  const count = desktops === 0 ? "No desktops" : several(desktops, "desktop");
  const where = here.length === 1 ? here[0]!.name : several(here.length, "server");
  const about = [
    away.length > 0 && `${list(away)} ${away.length === 1 ? "doesn\u2019t" : "don\u2019t"} answer.`,
    resting.length > 0 &&
      `${list(resting)} ${resting.length === 1 ? "takes" : "take"} no new desktops.`,
    off.length > 0 && `${several(off.length, "server")} ${off.length === 1 ? "is" : "are"} off.`,
  ];
  const quiet = here.length > 1 && here.length === servers.length ? "All servers answer." : "";
  return {
    title: here.length === 0 ? (away.length > 0 ? "No server answers" : "All servers are off") : `${count} on ${where}`,
    about: about.filter(Boolean).join(" ") || quiet,
  };
}

export function percent(share: number | null | undefined): string {
  return share == null ? "" : `${Math.round(share * 100)}%`;
}

export function memory(bytes: number | null | undefined): string {
  if (bytes == null) {
    return "";
  }
  const megabytes = bytes / 1e6;
  return megabytes < 1000 ? `${Math.round(megabytes)} MB` : `${(megabytes / 1000).toFixed(1)} GB`;
}

export function speed(kilobits: number | null | undefined): string {
  return kilobits == null ? "" : `${(kilobits / 1000).toFixed(1)} Mbit/s`;
}

/** Of minutes. */
export function time(minutes: number): string {
  if (minutes < 60) {
    return `${Math.round(minutes)} min`;
  }
  const hours = minutes / 60;
  return hours < 48 ? `${hours < 10 ? Number(hours.toFixed(1)) : Math.round(hours)} h` : several(Math.round(hours / 24), "day");
}

/** Of minutes, for adding them up. */
export function hours(minutes: number): string {
  return `${(minutes / 60).toLocaleString(undefined, { maximumFractionDigits: 1 })} h`;
}

/** How the owner gets the picture, and who else is there. */
export function connection(people: Viewer[]): string[] {
  const owner = people.find(({ role }) => role === "owner");
  const others = people.filter((person) => person !== owner);
  // A still desktop sends no pictures, which isn't slow.
  const quality = owner && `${owner.milliseconds} ms delay, ${speed(owner.kilobits)}`;
  const guests = others.length > 0 && `With ${list(others.map(({ name }) => name))}`;
  return [quality || "Not connected", guests || ""];
}

/** A table for other programs. Spreadsheets run what starts with some characters. */
export function csv(rows: (string | number | null)[][]): string {
  const cell = (value: string | number | null): string => {
    if (typeof value !== "string") {
      return value === null ? "" : String(value);
    }
    const safe = /^[=+\-@\t\r]/.test(value) ? `'${value}` : value;
    return /[",\n\r]/.test(safe) ? `"${safe.replaceAll('"', '""')}"` : safe;
  };
  return rows.map((row) => row.map(cell).join(",")).join("\r\n") + "\r\n";
}
