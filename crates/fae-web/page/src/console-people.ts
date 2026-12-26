// The pages of the console about who can sign in, how, and what they may do.

import { type Field, type Values, ask } from "./console-ask.ts";
import { Table, offer, write } from "./console-table.ts";

type Allowed = { who: string; desktop?: string; control: boolean };

type Someone = {
  name: string;
  identities: string[];
  ways: string[];
  groups: string[];
  computers: number;
  last_seen: number | null;
  allowed: Allowed[];
  is_owner: boolean;
  is_kept: boolean;
  is_blocked: boolean;
};

/** What the service answers. */
export type Known = {
  /** Whether this is one person's own service. */
  isOwn: boolean;
  people: Someone[];
  /** Only the provider knows who is in those without members. */
  groups: { name: string; members: string[] | null; allowed: Allowed[]; isBlocked: boolean }[];
  guests: Allowed[];
  methods: { way: string; about: string }[];
  /** What only files can change. */
  others: string[];
  /** Where the provider sends people back to. */
  address: string;
};

const find = <T extends Element>(what: string): T => document.querySelector<T>(what)!;

const lines = (text: string): string[] =>
  text
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line !== "");

const words = (text: string): string[] => lines(text.replaceAll(",", "\n"));

const NAMES: Record<string, string> = {
  OAuth: "OAuth",
  Pki: "PKI",
  Password: "Username and password",
  SshKey: "SSH key",
  Link: "One-time link",
};

export function access(allowed: Allowed[]): string {
  return allowed
    .map(({ desktop, control }) => `${desktop ?? "All"}${control ? "" : ", only watching"}`)
    .join("\n");
}

function seen(seconds: number | null): string {
  if (seconds === null) {
    return "Never";
  }
  const day = new Date(seconds * 1000);
  const isToday = day.toDateString() === new Date().toDateString();
  return isToday
    ? day.toLocaleTimeString(undefined, { timeStyle: "short" })
    : day.toLocaleDateString(undefined, { dateStyle: "medium" });
}

/** For someone, a group or guests: what they may do in the owner's desktops. */
function accessFields(allowed: Allowed[]): Field[] {
  const now = allowed.length === 0 ? "none" : allowed.every(({ control }) => control) ? "control" : "watch";
  const names = allowed.flatMap(({ desktop }) => desktop ?? []);
  return [
    {
      name: "access",
      label: "Your desktops",
      kind: "choice",
      value: now,
      options: [
        ["none", "No access"],
        ["watch", "Watch"],
        ["control", "Control"],
      ],
    },
    {
      name: "desktops",
      label: "Only these desktops",
      kind: "text",
      value: allowed.some(({ desktop }) => !desktop) ? "" : names.join(", "),
      example: "All of them",
      note: "Names or numbers, such as work, 32",
      when: ({ access }) => access !== "none",
    },
  ];
}

export class People {
  #change: (what: object) => Promise<unknown>;
  #known: Known | undefined;
  #people: Table<Someone>;
  #groups: Table<Known["groups"][number]>;
  #ways: Table<Known["methods"][number]>;

  /** `change` asks the service for one, and `complain` shows what is wrong. */
  constructor(change: (what: object) => Promise<unknown>, tell: (text: string) => void) {
    this.#change = change;
    const now = (what: object): void => {
      change(what).then(
        () => tell(""),
        (reason: unknown) => tell((reason as Error).message),
      );
    };
    this.#people = new Table<Someone>(
      find("#users table"),
      [
        {
          title: "Person",
          by: ({ name }) => name,
          show: (cell, { name, identities, is_owner }) =>
            write(cell, name, is_owner && this.#known?.isOwn ? "You" : identities.join(", ")),
        },
        {
          title: "Signs in with",
          by: ({ ways }) => ways.join(),
          show: (cell, { ways }) => write(cell, ways.map((way) => NAMES[way] ?? way).join(", ")),
        },
        { title: "Groups", by: ({ groups }) => groups.join(), show: (cell, { groups }) => write(cell, groups.join(", ")) },
        {
          title: "Desktops",
          show: (cell, { allowed, is_owner, is_blocked }) =>
            write(cell, is_blocked ? "Blocked" : is_owner ? "All" : access(allowed)),
        },
        {
          title: "Last here",
          by: ({ last_seen }) => -(last_seen ?? 0),
          show: (cell, { last_seen }) => write(cell, seen(last_seen)),
        },
        {
          title: "",
          show: (cell, someone) => {
            cell.className = "actions";
            const { name, is_blocked, is_owner } = someone;
            offer(cell, "Change", true, `Change ${name}`, () => this.#changePerson(someone));
            offer(cell, "Unblock", is_blocked, `Unblock ${name}`, () => now({ does: "unblock", who: name }));
            offer(cell, "Block", !is_blocked && !is_owner, `Block ${name}`, () => this.#block(name, name));
          },
        },
      ],
      ({ name }) => name,
    );
    this.#groups = new Table(
      find("#groups table"),
      [
        { title: "Group", by: ({ name }) => name, show: (cell, { name }) => write(cell, name) },
        {
          title: "Members",
          show: (cell, { members }) => write(cell, members ? members.map((one) => one.replace(/^group:/, "")).join(", ") : "From your provider"),
        },
        {
          title: "Desktops",
          show: (cell, { allowed, isBlocked }) => write(cell, isBlocked ? "Blocked" : access(allowed)),
        },
        {
          title: "",
          show: (cell, group) => {
            cell.className = "actions";
            const { name, isBlocked, members } = group;
            const who = `group:${name}`;
            offer(cell, "Change", this.#known!.isOwn || members !== null, `Change ${name}`, () => this.#changeGroup(group));
            offer(cell, "Unblock", isBlocked, `Unblock ${name}`, () => now({ does: "unblock", who }));
            offer(cell, "Block", !isBlocked, `Block ${name}`, () => this.#block(who, `everyone in ${name}`));
          },
        },
      ],
      ({ name }) => name,
    );
    this.#ways = new Table(
      find("#authentication table"),
      [
        { title: "Sign in with", show: (cell, { way }) => write(cell, NAMES[way] ?? way) },
        { title: "Details", show: (cell, { about }) => write(cell, about) },
        {
          title: "",
          show: (cell, { way }) => {
            cell.className = "actions";
            const name = NAMES[way];
            if (!name) {
              return;
            }
            offer(cell, "Test", way === "OAuth" || way === "Pki", `Test ${name}`, () => {
              tell(`Testing ${name}`);
              change({ does: "test", way }).then(
                () => tell(`${name} works.`),
                (reason: unknown) => tell((reason as Error).message),
              );
            });
            offer(cell, "Remove", true, `Remove ${name}`, () => this.#removeWay(way));
          },
        },
      ],
      ({ way }) => way,
    );
    find("#add-person").addEventListener("click", () => this.#addPerson());
    find("#add-group").addEventListener("click", () => this.#addGroup());
    find("#guests").addEventListener("click", () => this.#changeGuests());
    find("#add-way").addEventListener("click", () => this.#addWay());
  }

  show(known: Known): void {
    this.#known = known;
    const { isOwn, people, groups, methods, others } = known;
    document.body.classList.toggle("for-many", !isOwn);
    this.#people.show(people);
    this.#groups.show(groups);
    this.#ways.show([...methods, ...others.map((way) => ({ way, about: "Set up in a file" }))]);
    find<HTMLElement>("#add-person").hidden = !isOwn;
    find<HTMLElement>("#guests").hidden = !isOwn;
    find<HTMLElement>("#add-way").hidden = this.#missing().length === 0;
    find<HTMLElement>("#users .wide").hidden = people.length === 0;
    find<HTMLElement>("#users .empty").hidden = people.length > 0;
    find<HTMLElement>("#groups .wide").hidden = groups.length === 0;
    find<HTMLElement>("#groups .empty").hidden = groups.length > 0;
  }

  /** One after the other, so that the first that fails says why. */
  async #all(changes: object[]): Promise<void> {
    for (const change of changes) {
      await this.#change(change);
    }
  }

  /** What it takes from one access to the other. Nothing if nobody has touched it. */
  #accessChanges(who: string, before: Allowed[], { access, desktops }: Values): object[] {
    const [was, only] = accessFields(before);
    if (access === was!.value && (access === "none" || desktops === only!.value)) {
      return [];
    }
    const names = words(desktops ?? "");
    const places = names.length > 0 ? names : [null];
    return [
      ...(before.length > 0 ? [{ does: "disallow", who, desktop: null }] : []),
      ...(access === "none"
        ? []
        : places.map((desktop) => ({ does: "allow", who, desktop, control: access === "control" }))),
    ];
  }

  #block(who: string, name: string): void {
    ask({
      title: `Block ${name}?`,
      about: "They are disconnected now, and can\u2019t sign in until you unblock them.",
      button: "Block",
      isBad: true,
      act: () => this.#all([{ does: "block", who }]),
    });
  }

  #addPerson(): void {
    ask({
      title: "Add a person",
      about: this.#known!.methods.some(({ way }) => way === "OAuth" || way === "Pki")
        ? "People who sign in with OAuth or PKI don\u2019t need this."
        : "",
      fields: [
        { name: "name", label: "Username", kind: "text", isRequired: true },
        {
          name: "way",
          label: "Signs in with",
          kind: "choice",
          options: [
            ["password", "Password"],
            ["key", "SSH key"],
          ],
        },
        {
          name: "password",
          label: "Password",
          kind: "password",
          isRequired: true,
          when: ({ way }) => way === "password",
        },
        {
          name: "keys",
          label: "Public SSH key",
          kind: "lines",
          example: "ssh-ed25519 AAAA\u2026",
          isRequired: true,
          when: ({ way }) => way === "key",
        },
        ...accessFields([]),
      ],
      button: "Add",
      act: (values) =>
        this.#all([
          {
            does: "add-user",
            name: values["name"],
            password: values["password"] || null,
            keys: values["keys"] || null,
          },
          ...this.#accessChanges(values["name"]!, [], values),
        ]),
    });
  }

  #changePerson(someone: Someone): void {
    const { isOwn } = this.#known!;
    const { name, identities, allowed, is_owner, is_kept, computers } = someone;
    const vouched = this.#known!.methods.some(({ way }) => way === "OAuth" || way === "Pki");
    const hasName = is_kept || is_owner || identities.length > 0;
    const own = this.#known!.groups.filter(({ members }) => members?.includes(name)).map((group) => group.name);
    const remove = (): void =>
      ask({
        title: `Remove ${name}?`,
        about: "They can\u2019t sign in any more.",
        button: "Remove",
        isBad: true,
        act: () => this.#all([{ does: "remove-user", name }]),
      });
    const signOut = (): void =>
      ask({
        title: `Sign ${name} out?`,
        about: "They have to sign in again on all their computers.",
        button: "Sign out",
        act: () => this.#all([{ does: "sign-out", person: name }]),
      });
    ask({
      title: name,
      fields: [
        ...(isOwn && !is_owner ? accessFields(allowed) : []),
        { name: "groups", label: "Groups", kind: "text", value: own.join(", ") },
        // Accounts and DNs are long, so people can have a name here.
        {
          name: "short",
          label: "Short name",
          kind: "text",
          example: "andy",
          when: () => !hasName,
        },
        {
          name: "identities",
          when: () => hasName && (identities.length > 0 || vouched),
          label: "Also known as",
          kind: "lines",
          value: identities.join("\n"),
          example: "andy@example.com\nCN=Andy,O=Example",
          note: "Accounts and DNs of the same person, one on each line",
        },
        ...(is_kept || (is_owner && isOwn)
          ? ([
              { name: "password", label: "New password", kind: "password" },
              { name: "keys", label: "Another public SSH key", kind: "text" },
            ] satisfies Field[])
          : []),
      ],
      button: "Save",
      others: [
        ...(computers > 0 ? [{ button: "Sign out", act: signOut }] : []),
        ...(is_kept && !is_owner ? [{ button: "Remove", act: remove }] : []),
      ],
      act: (values) => {
        const wanted = words(values["groups"]!);
        const also = lines(values["identities"]!);
        const added = also.filter((one) => !identities.includes(one));
        const gone = identities.filter((one) => !also.includes(one));
        const { password, keys, short } = values;
        return this.#all([
          ...(password || keys ? [{ does: "change-user", name, password: password || null, keys: keys || null }] : []),
          ...(isOwn && !is_owner ? this.#accessChanges(name, allowed, values) : []),
          ...wanted
            .filter((group) => !own.includes(group))
            .map((group) => ({ does: "add-to-group", group, members: [name] })),
          ...own
            .filter((group) => !wanted.includes(group))
            .map((group) => ({ does: "remove-from-group", group, members: [name] })),
          ...(short ? [{ does: "add-alias", name: short, identities: [name] }] : []),
          ...(added.length > 0 ? [{ does: "add-alias", name, identities: added }] : []),
          ...(gone.length > 0 ? [{ does: "remove-alias", name, identities: gone }] : []),
        ]);
      },
    });
  }

  #changeGuests(): void {
    const { guests } = this.#known!;
    ask({
      title: "Guests",
      about: "Everyone who can reach this computer gets in without signing in.",
      fields: accessFields(guests),
      button: "Save",
      act: (values) => this.#all(this.#accessChanges("guest", guests, values)),
    });
  }

  #groupFields(members: string[] | null, allowed: Allowed[]): Field[] {
    return [
      ...(members === null ? [] : [this.#members(members)]),
      ...(this.#known!.isOwn ? accessFields(allowed) : []),
    ];
  }

  #members(members: string[]): Field {
    return {
        name: "members",
        label: "Members",
        kind: "lines",
        value: members.join("\n"),
        example: "andy\nandy@example.com\ngroup:engineers",
        note: "One on each line. Groups start with group:",
        isRequired: true,
    };
  }

  #addGroup(): void {
    ask({
      title: "Add a group",
      fields: [{ name: "name", label: "Name", kind: "text", isRequired: true }, ...this.#groupFields([], [])],
      button: "Add",
      act: (values) =>
        this.#all([
          { does: "add-to-group", group: values["name"], members: lines(values["members"]!) },
          ...(this.#known!.isOwn ? this.#accessChanges(`group:${values["name"]}`, [], values) : []),
        ]),
    });
  }

  #changeGroup({ name, members: before, allowed }: Known["groups"][number]): void {
    ask({
      title: name,
      fields: this.#groupFields(before, allowed),
      button: "Save",
      others: before === null ? [] : [
        {
          button: "Remove",
          act: () =>
            ask({
              title: `Remove ${name}?`,
              about: "Its members lose what only the group has given them.",
              button: "Remove",
              isBad: true,
              act: () => this.#all([{ does: "remove-from-group", group: name, members: [] }]),
            }),
        },
      ],
      act: (values) => {
        const now = lines(values["members"] ?? "");
        const members = before ?? [];
        const [added, gone] = [
          now.filter((one) => !members.includes(one)),
          members.filter((one) => !now.includes(one)),
        ];
        return this.#all([
          ...(added.length > 0 ? [{ does: "add-to-group", group: name, members: added }] : []),
          ...(gone.length > 0 ? [{ does: "remove-from-group", group: name, members: gone }] : []),
          ...(this.#known!.isOwn ? this.#accessChanges(`group:${name}`, allowed, values) : []),
        ]);
      },
    });
  }

  /** The ways that aren't set up yet, in the order in which `fae start` asks. */
  #missing(): string[] {
    const { isOwn, methods } = this.#known!;
    const all = isOwn ? ["OAuth", "Pki", "Password", "SshKey"] : ["OAuth", "Pki"];
    return all.filter((way) => !methods.some((method) => method.way === way));
  }

  #addWay(): void {
    const { isOwn, address } = this.#known!;
    const is =
      (wanted: string) =>
      ({ way }: Values): boolean =>
        way === wanted;
    ask({
      title: "Add a way to sign in",
      fields: [
        { name: "way", title: "Way to sign in", kind: "choice", options: this.#missing().map((way) => [way, way === "Password" ? "Password" : NAMES[way]!]) },
        {
          name: "issuer",
          label: "Address of the provider",
          kind: "text",
          example: "https://id.example.com",
          note: `Add Fae at the provider first, with this address to send people back to: ${address}`,
          isRequired: true,
          when: is("OAuth"),
        },
        { name: "client", label: "Client ID", kind: "text", isRequired: true, when: is("OAuth") },
        { name: "secret", label: "Client secret, if it has one", kind: "password", when: is("OAuth") },
        { name: "authority", label: "Certificate of the authority", kind: "file", isRequired: true, when: is("Pki") },
        ...(isOwn
          ? ([
              { name: "account", label: "Your username there", kind: "text", isRequired: true, when: is("OAuth") },
              { name: "dn", label: "DN of your certificate", kind: "text", example: "CN=Andy,O=Example", isRequired: true, when: is("Pki") },
              { name: "password", label: "Password", kind: "password", isRequired: true, when: is("Password") },
              { name: "keys", label: "Your public SSH key", kind: "lines", example: "ssh-ed25519 AAAA\u2026", isRequired: true, when: is("SshKey") },
            ] satisfies Field[])
          : []),
      ],
      button: "Add",
      act: async (values) => {
        const text = (name: string): string | null => values[name] || null;
        const { way } = values;
        await this.#change(
          way === "OAuth"
            ? { does: "add-oauth", issuer: values["issuer"], client: values["client"], secret: text("secret"), account: text("account") }
            : way === "Pki"
              ? { does: "add-pki", authority: values["authority"], dn: text("dn") }
              : { does: "add-own", password: text("password"), keys: text("keys") },
        );
      },
    });
  }

  #removeWay(way: string): void {
    const isTheirs = way === "Password" || way === "SshKey";
    ask({
      title: `Remove ${NAMES[way]}?`,
      about: isTheirs
        ? "This removes everyone\u2019s, and signs them out."
        : "Everyone who signed in with it is signed out.",
      button: "Remove",
      isBad: true,
      act: () => this.#all([{ does: "remove-way", way }]),
    });
  }
}
