// Formatted text, as far as cards show it: what is bold and so on, headings, lists and tables. Apps
// write HTML in many ways. All of them become the same few things here, so nothing in it can run, or
// ask for something from the network. `rich.rs` does the same.
//
// Whoever changes some of it also needs its typefaces, sizes and colors, so that an app gets those
// back. Only the CSS below comes along, and only with values that are harmless. Cards only need the
// names of the typefaces, and show those that are installed.

import { wear } from "./typefaces.ts";

export type Run = {
  text: string;
  bold?: true;
  italic?: true;
  underline?: true;
  strike?: true;
  css?: string;
  /** Where it leads to. */
  link?: string;
};
type Look = "text" | "title" | "heading" | "item" | "row" | "code";
/** Only rows have more than one cell. */
export type Block = { look: Look; css?: string; cells: Run[][] };
/** Code has the letters of a terminal or an editor, which all are as wide. */
export type Rich = { isCode: boolean; blocks: Block[] };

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

/** What stays of the CSS of text and of whole blocks. */
const TEXT_CSS = ["color", "background-color", "font-family", "font-size"];
const BLOCK_CSS = ["text-align", "line-height", "margin-top", "margin-bottom", "margin-left", "text-indent"];
/** Those of `<font>`. */
const SIZES = ["", "x-small", "small", "medium", "large", "x-large", "xx-large", "xxx-large"];
const LONGEST_VALUE = 200;
const LONGEST_NAME = 64;
const MOST_NAMES = 4;
/** These name no typeface. */
const GENERIC =
  /^(serif|sans-serif|monospace|cursive|fantasy|system-ui|ui-.*|emoji|math|inherit|initial|unset)$/i;
const LONGEST_LINK = 2000;
/** More rules than this, no clipboard needs. */
const MOST_RULES = 500;

/** Deeper than this, nobody has written it. */
const DEEPEST = 200;

type Style = Omit<Run, "text"> & { block?: string };

/** Which CSS stays: none on cards, that of an app, or what `build` has put into the editor. */
type Keeps = "none" | "theirs" | "ours";

/** What a card shows of HTML, up to about this many letters of its text. */
export function read(html: string, most: number): Rich {
  return readWith(html, most, "none");
}

/** All of it, for someone who changes it. */
export function readAll(html: string): Rich {
  return readWith(html, Infinity, "theirs");
}

function readWith(html: string, most: number, keeps: Keeps): Rich {
  // Windows puts something before it. A document like this loads nothing and runs nothing.
  const page = new DOMParser().parseFromString(html.slice(Math.max(0, html.indexOf("<"))), "text/html");
  return { isCode: isCode(html), blocks: readTree(page.documentElement, most, keeps) };
}

/** What someone has written in the editor. */
export function readEditor(editor: Element): Block[] {
  return readTree(editor, Infinity, "ours");
}

function readTree(root: Element, most: number, keeps: Keeps): Block[] {
  const blocks: Block[] = [];
  const rules = rulesOf(root);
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
  const start = (look: Look, css: string | undefined): void => {
    const block: Block = { look, ...(css && { css }), cells: look === "row" ? [] : [[]] };
    const last = blocks.at(-1);
    if (!last || last.cells.flat().some(({ text }) => text.trim() !== "")) {
      blocks.push(block);
    } else if (last.look !== "item" || look !== "item") {
      blocks[blocks.length - 1] = block;
    }
  };
  const write = (text: string, { block: _, ...style }: Style, look: Look): void => {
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
    const style = styled(element, before, rules, keeps);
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
      start(own ?? look, style.block);
      inside(own ?? look);
      start(look, before.block);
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
    if (last && looksLike(last, run)) {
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

function looksLike(one: Run, other: Run): boolean {
  return ([...STYLES, "css", "link"] as const).every((part) => one[part] === other[part]);
}

type Rule = { name: string; own: string };

/**
 * The rules of its style sheets for elements and classes, such as `h1.western`. Those for classes
 * come last, because they count more.
 */
function rulesOf(root: Element): Rule[] {
  const text = [...root.querySelectorAll("style")].map(({ textContent }) => textContent).join("");
  const bare = text.replace(/<!--|-->/g, "").replace(/\/\*[^]*?(\*\/|$)/g, "");
  const rules: Rule[] = [];
  for (const rule of bare.split("}").slice(0, MOST_RULES)) {
    const at = rule.indexOf("{");
    for (const name of at < 0 ? [] : rule.slice(0, at).split(",")) {
      // Other names aren't valid, or don't say something about text.
      if (/^([a-z][a-z0-9]*)?(\.[a-z_][\w-]*)*$/i.test(name.trim()) && name.trim() !== "") {
        rules.push({ name: name.trim(), own: rule.slice(at + 1) });
      }
    }
  }
  const isClass = ({ name }: Rule): number => Number(name.includes("."));
  return rules.sort((one, other) => isClass(one) - isClass(other));
}

/** Sets this in the CSS, if it is harmless. Nothing here can load something or end the attribute. */
function put(css: string | undefined, name: string, value: string): string | undefined {
  const bare = value.replaceAll('"', "'");
  const isColor = /^(rgb|hsl)a?\(/.test(bare);
  const isHarmless = (isColor ? /^[\p{L}\p{N} #%.,'+\-_()/]+$/u : /^[\p{L}\p{N} #%.,'+\-_]+$/u).test(bare);
  if (!isHarmless || bare.length > LONGEST_VALUE || /^(inherit|initial|unset|transparent)$/.test(bare)) {
    return css;
  }
  const others = (css ?? "").split(";").filter((rule) => rule !== "" && !rule.startsWith(`${name}:`));
  return [...others, `${name}:${bare}`].join(";");
}

/** The typefaces that something was copied in. Only plain names, because they go into CSS. */
function typefacesOf(css: string): string[] {
  const value = css.split(";").find((rule) => rule.startsWith("font-family:"));
  return value ? typefaces(value.slice("font-family:".length)) : [];
}

function typefaces(value: string): string[] {
  const names = value.split(",").map((name) => name.trim().replace(/^["']+|["']+$/g, "").trim());
  const isName = (name: string): boolean =>
    /^[\p{L}\p{N} .&+_-]*[\p{L}\p{N}][\p{L}\p{N} .&+_-]*$/u.test(name) &&
    name.length <= LONGEST_NAME &&
    !GENERIC.test(name);
  return names.filter(isName).slice(0, MOST_NAMES);
}

function isLink(address: string): boolean {
  return address.length <= LONGEST_LINK && /^(https?:\/\/|mailto:)/.test(address);
}

function styled(element: Element, before: Style, rules: Rule[], keeps: Keeps): Style {
  const style = { ...before };
  const own = (name: string): string => element.getAttribute(name) ?? "";
  const dress = (name: string, value: string): void => {
    const css = put(style.css, name, value);
    if (css) {
      style.css = css;
    }
  };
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
      break;
    case "A":
      if (keeps === "theirs" && isLink(own("href"))) {
        style.link = own("href");
      }
      break;
    case "FONT":
      if (keeps === "theirs") {
        dress("color", own("color"));
        dress("font-family", own("face"));
        dress("font-size", SIZES[Number(own("size"))] ?? "");
      }
  }
  /** Nothing if there are only generic ones, so that a card looks as usual. */
  const name = (value: string): void => {
    delete style.css;
    dress("font-family", typefaces(value).join(", "));
  };
  if (keeps === "none" && element.nodeName === "FONT" && own("face")) {
    name(own("face"));
  }
  // Browsers write their own CSS into the editor, which would say how the editor looks.
  if (keeps === "ours" && element instanceof HTMLElement) {
    const { css, block, link } = element.dataset;
    Object.assign(style, css && { css }, block && { block }, link && { link });
  }
  const sheets = rules.filter(({ name }) => element.matches(name));
  for (const rule of [...sheets.map(({ own }) => own), own("style")].join(";").split(";")) {
    const [start = "", ...rest] = rule.split(":");
    const property = start.trim().toLowerCase();
    const text = rest.join(":").trim();
    const value = text.toLowerCase();
    if (keeps === "theirs") {
      if (TEXT_CSS.includes(property) || property === "background") {
        dress(property === "background" ? "background-color" : property, text);
      } else if (BLOCK_CSS.includes(property)) {
        const css = put(style.block, property, text);
        Object.assign(style, css && { block: css });
      }
    } else if (keeps === "none" && property === "font-family") {
      name(text);
    }
    switch (property) {
      case "font-weight":
        // A heading is bold anyway.
        if (!/^H[1-6]$/.test(element.nodeName)) {
          set("bold", value.startsWith("bold") || Number(value) >= 600);
        }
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

/** Whether the first typeface that it names is one for code. */
function isCode(html: string): boolean {
  const first = /(?:font-family:|face=")([^;}>]*)/i.exec(html)?.[1] ?? "";
  return /mono|courier|consol|menlo/i.test(first);
}

/** Whether there is nothing that plain text doesn't have. */
export function isPlain({ blocks }: Rich): boolean {
  return blocks.every(
    ({ look, css, cells }) => look === "text" && !css && cells.flat().every((run) => looksLike(run, { text: "" })),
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

/** For the page. The editor remembers what an app gets back, without showing it. */
export function build(blocks: Block[], isForApps = false): HTMLElement[] {
  const all: HTMLElement[] = [];
  let before: Look | undefined;
  for (const { look, css, cells } of blocks) {
    const around = AROUND[look];
    if (around && look !== before) {
      all.push(document.createElement(around));
    }
    const element = document.createElement(NAMES[look]);
    if (css) {
      isForApps ? (element.style.cssText = css) : (element.dataset.block = css);
    }
    for (const runs of cells) {
      const cell = look === "row" ? element.appendChild(document.createElement("td")) : element;
      cell.append(...runs.map((run) => buildRun(run, isForApps)));
    }
    around ? all.at(-1)!.append(element) : all.push(element);
    before = look;
  }
  return all;
}

function buildRun(run: Run, isForApps: boolean): Node {
  const lines = document.createDocumentFragment();
  run.text.split("\n").forEach((line, i) => {
    lines.append(...(i > 0 ? [document.createElement("br"), line] : [line]));
  });
  const inside = STYLES.filter((style) => run[style]).reduce<Node>((inside, style) => {
    const tag = document.createElement(TAGS[style]);
    tag.append(inside);
    return tag;
  }, lines);
  if (!run.css && !run.link) {
    return inside;
  }
  const around = document.createElement(run.link && isForApps ? "a" : "span");
  if (isForApps) {
    run.css && (around.style.cssText = run.css);
    run.link && around.setAttribute("href", run.link);
  } else {
    Object.assign(around.dataset, run.css && { css: run.css }, run.link && { link: run.link });
    void wear(around, typefacesOf(run.css ?? ""));
  }
  around.append(inside);
  return around;
}

/** For apps. */
export function htmlOf(blocks: Block[]): string {
  const inside = build(blocks, true).map(({ outerHTML }) => outerHTML);
  return `<meta charset="utf-8">${inside.join("")}`;
}
