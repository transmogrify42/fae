// Formatted text, as far as cards show it: what is bold and so on, headings, lists and tables. Apps
// write HTML in many ways. All of them become the same few things here, so nothing in it can run, or
// ask for something from the network. `rich.rs` does the same.

export type Run = { text: string; bold?: true; italic?: true; underline?: true; strike?: true };
type Look = "text" | "title" | "heading" | "item" | "row" | "code";
/** Only rows have more than one cell. */
export type Block = { look: Look; cells: Run[][] };
export type Font = "serif" | "sans" | "mono";
export type Rich = { font: Font; blocks: Block[] };

const OWN: Record<string, Look> = {
  H1: "title",
  H2: "heading",
  H3: "heading",
  H4: "heading",
  H5: "heading",
  H6: "heading",
  LI: "item",
  TR: "row",
  PRE: "code",
};
const HIDDEN = ["HEAD", "STYLE", "SCRIPT", "TITLE", "TEMPLATE"];
const APART = ["P", "DIV", "UL", "OL", "TABLE", "BLOCKQUOTE", "SECTION", "ARTICLE", "BODY"];
const STYLES = ["bold", "italic", "underline", "strike"] as const;
const TAGS = { bold: "b", italic: "i", underline: "u", strike: "s" };

/** Deeper than this, nobody has written it. */
const DEEPEST = 200;

type Style = Omit<Run, "text">;

/** Reads HTML, up to about this many letters of its text. */
export function read(html: string, most = Infinity): Rich {
  // Windows puts something before it. A document like this loads nothing and runs nothing.
  const page = new DOMParser().parseFromString(html.slice(Math.max(0, html.indexOf("<"))), "text/html");
  return { font: fontOf(html), blocks: readTree(page.documentElement, most) };
}

export function readTree(root: Element, most = Infinity): Block[] {
  const blocks: Block[] = [];
  let left = most;
  const cell = (look: Look): Run[] => {
    if (blocks.length === 0) {
      blocks.push({ look, cells: [] });
    }
    const { cells } = blocks.at(-1)!;
    if (cells.length === 0) {
      cells.push([]);
    }
    return cells.at(-1)!;
  };
  /** A new block, unless the last one has nothing in it yet. */
  const start = (look: Look): void => {
    const block: Block = { look, cells: look === "row" ? [] : [[]] };
    const last = blocks.at(-1);
    if (!last || last.cells.flat().some(({ text }) => text.trim() !== "")) {
      blocks.push(block);
    } else if (last.look !== "item" || look !== "item") {
      blocks[blocks.length - 1] = block;
    }
  };
  const write = (text: string, style: Style, look: Look): void => {
    const all = look === "code" ? text : text.replace(/[ \t\n\r\f]/g, " ");
    if (all.trim() === "" && look === "row" && (blocks.at(-1)?.cells.length ?? 0) === 0) {
      // Between two cells.
      return;
    }
    const letters = [...all];
    cell(look).push({ ...style, text: left < letters.length ? letters.slice(0, left).join("") : all });
    left = Math.max(0, left - letters.length);
  };
  const visit = (element: Element, before: Style, look: Look, depth: number): void => {
    const name = element.nodeName;
    if (depth > DEEPEST || HIDDEN.includes(name)) {
      return;
    }
    const style = styled(element, before);
    const inside = (look: Look): void => {
      for (const child of element.childNodes) {
        if (left <= 0) {
          return;
        }
        if (child instanceof Text || child.nodeType === Node.TEXT_NODE) {
          write(child.nodeValue ?? "", style, look);
        } else if (child.nodeType === Node.ELEMENT_NODE) {
          visit(child as Element, style, look, depth + 1);
        }
      }
    };
    const own = OWN[name];
    if (name === "BR") {
      cell(look).push({ text: look === "row" ? " " : "\n" });
    } else if (look === "row") {
      // What is in a cell stays in one line.
      if (name === "TD" || name === "TH") {
        blocks.at(-1)?.cells.push([]);
      }
      inside(look);
    } else if (own || APART.includes(name)) {
      start(own ?? look);
      inside(own ?? look);
      start(look);
    } else {
      inside(look);
    }
  };
  visit(root, {}, "text", 0);
  for (const block of blocks) {
    block.cells = block.cells.map((runs) => tidy(runs, block.look));
  }
  return blocks.filter(({ cells }) => cells.some((runs) => runs.length > 0));
}

/** Joins what looks the same, and leaves out the spaces that nobody would see. */
function tidy(runs: Run[], look: Look): Run[] {
  const all: Run[] = [];
  for (const run of runs) {
    const last = all.at(-1);
    let { text } = run;
    if (look !== "code") {
      text = text.replace(/ +/g, " ").replace(/\n /g, "\n");
      if (!last || /[ \n]$/.test(last.text)) {
        text = text.replace(/^ /, "");
      }
    }
    if (text === "") {
      continue;
    }
    if (last && STYLES.every((style) => last[style] === run[style])) {
      last.text += text;
    } else {
      all.push({ ...run, text });
    }
  }
  for (let last = all.at(-1); last; last = all.at(-1)) {
    last.text = last.text.replace(/[ \n]+$/, "");
    if (last.text !== "") {
      break;
    }
    all.pop();
  }
  return all;
}

function styled(element: Element, before: Style): Style {
  const style = { ...before };
  const set = (name: (typeof STYLES)[number], is: boolean): void => {
    if (is) {
      style[name] = true;
    } else {
      delete style[name];
    }
  };
  switch (element.nodeName) {
    case "B":
    case "STRONG":
    case "TH":
      set("bold", true);
      break;
    case "I":
    case "EM":
      set("italic", true);
      break;
    case "U":
    case "INS":
      set("underline", true);
      break;
    case "S":
    case "STRIKE":
    case "DEL":
      set("strike", true);
  }
  for (const rule of (element.getAttribute("style") ?? "").toLowerCase().split(";")) {
    const [name = "", ...rest] = rule.split(":");
    const value = rest.join(":").trim();
    switch (name.trim()) {
      case "font-weight":
        set("bold", value.startsWith("bold") || Number(value) >= 600);
        break;
      case "font-style":
        set("italic", value.startsWith("italic"));
        break;
      case "text-decoration":
      case "text-decoration-line":
        set("underline", style.underline || value.includes("underline"));
        set("strike", style.strike || value.includes("line-through"));
    }
  }
  return style;
}

/** The kind of the first typeface that it names. */
function fontOf(html: string): Font {
  const first = /(?:font-family:|face=")([^;}>]*)/i.exec(html)?.[1]?.toLowerCase();
  if (first === undefined) {
    return "serif";
  }
  if (/mono|courier|consol|menlo/.test(first)) {
    return "mono";
  }
  return !first.includes("sans") && /serif|times|georgia|garamond|cambria/.test(first) ? "serif" : "sans";
}

/** Whether there is nothing that plain text doesn't have. */
export function isPlain({ blocks }: Rich): boolean {
  return blocks.every(
    ({ look, cells }) => look === "text" && cells.flat().every((run) => !STYLES.some((style) => run[style])),
  );
}

export function textOf(blocks: Block[]): string {
  const cell = (runs: Run[]): string => runs.map(({ text }) => text).join("");
  return blocks.map(({ cells }) => cells.map(cell).join("\t")).join("\n");
}

const AROUND: Partial<Record<Look, string>> = { item: "ul", row: "table" };
const NAMES: Record<Look, string> = {
  text: "p",
  title: "h1",
  heading: "h2",
  item: "li",
  row: "tr",
  code: "pre",
};

/** For the page. */
export function build(blocks: Block[]): HTMLElement[] {
  const all: HTMLElement[] = [];
  let before: Look | undefined;
  for (const { look, cells } of blocks) {
    const around = AROUND[look];
    if (around && look !== before) {
      all.push(document.createElement(around));
    }
    const element = document.createElement(NAMES[look]);
    for (const runs of cells) {
      const cell = look === "row" ? element.appendChild(document.createElement("td")) : element;
      cell.append(...runs.map(buildRun));
    }
    around ? all.at(-1)!.append(element) : all.push(element);
    before = look;
  }
  return all;
}

function buildRun(run: Run): Node {
  const lines = document.createDocumentFragment();
  run.text.split("\n").forEach((line, i) => {
    lines.append(...(i > 0 ? [document.createElement("br"), line] : [line]));
  });
  return STYLES.filter((style) => run[style]).reduce<Node>((inside, style) => {
    const tag = document.createElement(TAGS[style]);
    tag.append(inside);
    return tag;
  }, lines);
}

/** For apps. */
export function htmlOf({ font, blocks }: Rich): string {
  const family = { serif: "serif", sans: "sans-serif", mono: "monospace" }[font];
  const inside = build(blocks).map(({ outerHTML }) => outerHTML);
  return `<meta charset="utf-8"><div style="font-family: ${family}">${inside.join("")}</div>`;
}
