// A table that changes in place, so that nobody loses what they point at or have the focus on.

export type Column<Row> = {
  title: string;
  /** What to sort by. Columns without it have nothing to sort. */
  by?: (row: Row) => string | number;
  isNumber?: boolean;
  /** Fills the cell. `has` says whether it is new. */
  show: (cell: HTMLElement, row: Row) => void;
};

export class Table<Row> {
  #table: HTMLTableElement;
  #columns: Column<Row>[];
  #key: (row: Row) => string;
  #shown = new Map<string, HTMLTableRowElement>();
  #rows: Row[] = [];
  #sorted: Column<Row>;
  #isDescending: boolean;
  #heads = new Map<Column<Row>, HTMLElement>();

  constructor(
    table: HTMLTableElement,
    columns: Column<Row>[],
    key: (row: Row) => string,
    first = columns[0]!,
    isDescending = false,
  ) {
    this.#table = table;
    this.#columns = columns;
    this.#key = key;
    this.#sorted = first;
    this.#isDescending = isDescending;
    const head = table.createTHead().insertRow();
    for (const column of columns) {
      const cell = document.createElement("th");
      cell.scope = "col";
      cell.classList.toggle("number", column.isNumber ?? false);
      if (column.by) {
        const button = document.createElement("button");
        button.type = "button";
        button.textContent = column.title;
        button.addEventListener("click", () => {
          this.#isDescending =
            column === this.#sorted ? !this.#isDescending : (column.isNumber ?? false);
          this.#sorted = column;
          this.show(this.#rows);
        });
        cell.append(button);
      } else {
        cell.setAttribute("aria-label", column.title || "Actions");
        cell.textContent = column.title;
      }
      head.append(cell);
      this.#heads.set(column, cell);
    }
    table.createTBody();
  }

  show(rows: Row[], change?: (element: HTMLTableRowElement, row: Row) => void): void {
    this.#rows = rows;
    const by = this.#sorted.by ?? (() => "");
    const order = this.#isDescending ? -1 : 1;
    const sorted = rows.toSorted((a, b) => {
      const [left, right] = [by(a), by(b)];
      if (typeof left === "number" && typeof right === "number") {
        return (left - right) * order;
      }
      return String(left).localeCompare(String(right), undefined, { numeric: true }) * order;
    });
    for (const [column, head] of this.#heads) {
      if (column.by) {
        const sort = this.#isDescending ? "descending" : "ascending";
        head.ariaSort = column === this.#sorted ? sort : "none";
      }
    }
    const body = this.#table.tBodies[0]!;
    const focused = [...body.rows].findIndex((row) => row.contains(document.activeElement));
    const before = this.#shown;
    this.#shown = new Map();
    let next = body.firstElementChild;
    for (const row of sorted) {
      const key = this.#key(row);
      const element = before.get(key) ?? this.#make();
      before.delete(key);
      this.#shown.set(key, element);
      this.#columns.forEach((column, index) => {
        column.show(element.children[index] as HTMLElement, row);
      });
      change?.(element, row);
      // Moving a row would take the focus from it.
      if (element === next) {
        next = next.nextElementSibling;
      } else {
        body.insertBefore(element, next);
      }
    }
    for (const old of before.values()) {
      old.remove();
    }
    // What was pressed can be gone, and then the keyboard would start at the top of the page again.
    if (focused >= 0 && !body.contains(document.activeElement)) {
      const row = body.rows[Math.min(focused, body.rows.length - 1)];
      row?.setAttribute("tabindex", "-1");
      row?.focus();
    }
  }

  #make(): HTMLTableRowElement {
    const element = document.createElement("tr");
    this.#columns.forEach((column, index) => {
      const cell = document.createElement(index === 0 ? "th" : "td");
      if (index === 0) {
        (cell as HTMLTableCellElement).scope = "row";
      }
      cell.classList.toggle("number", column.isNumber ?? false);
      element.append(cell);
    });
    return element;
  }
}

/** Puts text into a cell, and less important text below it. */
export function write(cell: HTMLElement, text: string, more = ""): void {
  const [first, small] = cell.childNodes;
  if (first?.nodeValue === text && (small?.textContent ?? "") === more) {
    return;
  }
  const below = document.createElement("small");
  below.textContent = more;
  below.title = more;
  cell.replaceChildren(text, ...(more ? [below] : []));
}

/** Buttons that act on what the row is about now. */
export const acting = new WeakMap<HTMLElement, () => void>();

export function button(cell: HTMLElement, text: string, label: string, act: () => void): void {
  const buttons = [...cell.querySelectorAll("button")];
  let one = buttons.find(({ textContent }) => textContent === text);
  if (!one) {
    one = document.createElement("button");
    one.type = "button";
    one.textContent = text;
    one.addEventListener("click", ({ currentTarget }) => acting.get(currentTarget as HTMLElement)?.());
    cell.append(one);
  }
  one.ariaLabel = label;
  acting.set(one, act);
}

/** The same, only if it is of use now. */
export function offer(cell: HTMLElement, text: string, isOffered: boolean, label: string, act: () => void): void {
  if (isOffered) {
    button(cell, text, label, act);
  } else {
    cell.querySelectorAll("button").forEach((one) => one.textContent === text && one.remove());
  }
}
