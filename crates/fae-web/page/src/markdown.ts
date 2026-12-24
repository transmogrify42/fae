// The little Markdown that messages in the chat can have. It becomes elements one by one and
// never goes through HTML, so nobody can write any.

/** Some text and how it looks. */
export type Piece = { kind: "text" | "code" | "strong" | "em" | "s" | "link" | "mention"; text: string };

export type Block =
  | { kind: "p" | "blockquote"; pieces: Piece[] }
  | { kind: "pre"; text: string }
  | { kind: "ul" | "ol"; items: Piece[][] };

/** A mark only counts beside a word, so that 2 * 3 * 4 and some_long_name stay what they are. */
const MARKS =
  /(?<code>`[^`\n]+`)|(?<link>https?:\/\/[^\s<>"]*[^\s<>"'.,:;!?)\]}])|(?<strong>\*\*(?!\s)[^*\n]+(?<!\s)\*\*)|(?<s>~~(?!\s)[^~\n]+(?<!\s)~~)|(?<em>(?<![\w*])\*(?!\s)[^*\n]+(?<!\s)\*(?![\w*])|(?<!\w)_(?!\s)[^_\n]+(?<!\s)_(?!\w))/gu;

const AROUND = { code: 1, link: 0, strong: 2, s: 2, em: 1 } as const;

const ITEM = { ul: /^[-*] +/, ol: /^\d{1,3}[.)] +/ };

/** `names` are those that someone can mention. */
function inline(text: string, names: string[]): Piece[] {
  const pieces: Piece[] = [];
  const add = (plain: string): void => {
    pieces.push(...mentions(plain, names));
  };
  let end = 0;
  for (const match of text.matchAll(MARKS)) {
    const [kind, found] = Object.entries(match.groups!).find(([, part]) => part) as [
      keyof typeof AROUND,
      string,
    ];
    add(text.slice(end, match.index));
    const around = AROUND[kind];
    pieces.push({ kind, text: found.slice(around, found.length - around) });
    end = match.index + found.length;
  }
  add(text.slice(end));
  return pieces;
}

function mentions(text: string, names: string[]): Piece[] {
  // A longer name can begin with a shorter one.
  const known = names.toSorted((a, b) => b.length - a.length);
  const pieces: Piece[] = [];
  let from = 0;
  for (let at = text.indexOf("@"); at >= 0; at = text.indexOf("@", at + 1)) {
    const isInWord = at > 0 && /[\p{L}\p{N}]/u.test(text[at - 1]!);
    const name = known.find((name) => {
      const after = text[at + 1 + name.length] ?? " ";
      return text.startsWith(name, at + 1) && !/[\p{L}\p{N}]/u.test(after);
    });
    if (!isInWord && name) {
      pieces.push({ kind: "text", text: text.slice(from, at) }, { kind: "mention", text: `@${name}` });
      from = at + 1 + name.length;
    }
  }
  pieces.push({ kind: "text", text: text.slice(from) });
  return pieces.filter((piece) => piece.text !== "");
}

export function parse(text: string, names: string[] = []): Block[] {
  const blocks: Block[] = [];
  const lines = text.split("\n");
  /** Takes all lines from here on that begin like this, without that. */
  const take = (start: RegExp): string[] => {
    const taken: string[] = [];
    while (lines.length > 0 && start.test(lines[0]!)) {
      taken.push(lines.shift()!.replace(start, ""));
    }
    return taken;
  };
  while (lines.length > 0) {
    const line = lines[0]!;
    if (line.startsWith("```")) {
      const end = lines.findIndex((other, i) => i > 0 && other.trimEnd() === "```");
      const code = lines.splice(0, end < 0 ? lines.length : end + 1);
      blocks.push({ kind: "pre", text: code.slice(1, end < 0 ? undefined : -1).join("\n") });
    } else if (line.startsWith("> ")) {
      blocks.push({ kind: "blockquote", pieces: inline(take(/^> ?/).join("\n"), names) });
    } else if (ITEM.ul.test(line)) {
      blocks.push({ kind: "ul", items: take(ITEM.ul).map((item) => inline(item, names)) });
    } else if (ITEM.ol.test(line)) {
      blocks.push({ kind: "ol", items: take(ITEM.ol).map((item) => inline(item, names)) });
    } else {
      const isPlain = (one: string): boolean =>
        !["```", "> "].some((start) => one.startsWith(start)) &&
        !ITEM.ul.test(one) &&
        !ITEM.ol.test(one);
      const end = lines.findIndex((other) => !isPlain(other));
      const plain = lines.splice(0, end < 0 ? lines.length : end).join("\n");
      for (const paragraph of plain.split(/\n{2,}/).map((part) => part.trim())) {
        if (paragraph !== "") {
          blocks.push({ kind: "p", pieces: inline(paragraph, names) });
        }
      }
    }
  }
  return blocks;
}

/** Without the marks, for one line. */
export function plain(text: string): string {
  const say = (pieces: Piece[]): string => pieces.map((piece) => piece.text).join("");
  return parse(text)
    .map((block) =>
      block.kind === "pre"
        ? block.text
        : "items" in block
          ? block.items.map(say).join(", ")
          : say(block.pieces),
    )
    .join(" ")
    .replace(/\s+/g, " ");
}

function element({ kind, text }: Piece): Node {
  if (kind === "text") {
    return document.createTextNode(text);
  }
  const node = document.createElement(kind === "link" ? "a" : kind === "mention" ? "b" : kind);
  node.textContent = text;
  if (node instanceof HTMLAnchorElement) {
    node.href = text;
    node.target = "_blank";
    node.rel = "noopener noreferrer";
  }
  return node;
}

export function render(text: string, names: string[]): HTMLElement[] {
  return parse(text, names).map((block) => {
    const node = document.createElement(block.kind);
    if (block.kind === "pre") {
      node.textContent = block.text;
    } else if ("items" in block) {
      node.append(
        ...block.items.map((item) => {
          const row = document.createElement("li");
          row.append(...item.map(element));
          return row;
        }),
      );
    } else {
      node.append(...block.pieces.map(element));
    }
    return node;
  });
}
