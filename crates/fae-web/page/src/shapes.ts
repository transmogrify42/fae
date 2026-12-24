// What each tool makes of the points that someone drew. The native client does the same.

import type { Place, Tool } from "./between.ts";

/** A hand and a mouse shake by a few pixels. Points that are closer than this don't count. */
const SHAKE = 4;

/** The largest head of an arrow, and how far its sides are from the shaft, as an angle. */
const HEAD = 22;
const SPREAD = Math.PI / 6;

/** How many straight parts look like a curve. */
const PARTS = 4;
const AROUND = 72;

/** How far apart the lines of a text are, and how far below their top the letters stand. Both are
 * in sizes of the letters, and suit the typeface. */
export const LINE = 1.3;
export const BASE = 0.984;

/** How close to a drawing the eraser has to be. */
const REACH = 12;

/** The lines to draw, each through all its points. */
export function outline(tool: Tool, points: Place[]): Place[][] {
  const [from, to] = [points[0], points.at(-1)];
  if (!from || !to) {
    return [];
  }
  switch (tool) {
    case "arrow":
      return arrow(from, to);
    case "rectangle":
      return [[from, { x: to.x, y: from.y }, to, { x: from.x, y: to.y }, from]];
    case "oval":
      return [oval(from, to)];
    case "text":
      return [];
    default:
      return [smooth(points)];
  }
}

/** Whether the eraser hits one of these lines there. */
export function hits(lines: Place[][], { x, y }: Place): boolean {
  return lines.some((line) =>
    line.some((to, i) => {
      const from = line[Math.max(0, i - 1)]!;
      const [across, down] = [to.x - from.x, to.y - from.y];
      const length = across * across + down * down;
      const along = length > 0 ? ((x - from.x) * across + (y - from.y) * down) / length : 0;
      const t = Math.min(1, Math.max(0, along));
      return Math.hypot(from.x + t * across - x, from.y + t * down - y) <= REACH;
    }),
  );
}

/** Breaks a text into lines that aren't wider than this, between words where it can. */
export function fold(text: string, width: number, measure: (text: string) => number): string {
  const fit = (line: string): string => {
    let [done, current] = ["", ""];
    for (const piece of line.split(/(?<= )/)) {
      if (current !== "" && measure((current + piece).trimEnd()) > width) {
        done += `${current.trimEnd()}\n`;
        current = "";
      }
      for (const letter of piece) {
        if (current !== "" && letter !== " " && measure(current + letter) > width) {
          done += `${current}\n`;
          current = "";
        }
        current += letter;
      }
    }
    return done + current.trimEnd();
  };
  return text.split("\n").map(fit).join("\n");
}

function arrow(from: Place, to: Place): Place[][] {
  const [x, y] = [to.x - from.x, to.y - from.y];
  const size = Math.min(HEAD, Math.hypot(x, y) / 2);
  const direction = Math.atan2(y, x);
  const side = (angle: number): Place => ({
    x: to.x - size * Math.cos(direction + angle),
    y: to.y - size * Math.sin(direction + angle),
  });
  return [
    [from, to],
    [side(SPREAD), to, side(-SPREAD)],
  ];
}

function oval(from: Place, to: Place): Place[] {
  const middle = halfway(from, to);
  const [width, height] = [(to.x - from.x) / 2, (to.y - from.y) / 2];
  return Array.from({ length: AROUND + 1 }, (_, part) => {
    const angle = (part / AROUND) * 2 * Math.PI;
    return { x: middle.x + width * Math.cos(angle), y: middle.y + height * Math.sin(angle) };
  });
}

const halfway = (a: Place, b: Place): Place => ({ x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 });

/** Goes from the middle of each part to the next, and bends toward the point between them. */
function smooth(points: Place[]): Place[] {
  const kept: Place[] = [];
  for (const point of points) {
    const last = kept.at(-1);
    if (!last || Math.hypot(point.x - last.x, point.y - last.y) >= SHAKE) {
      kept.push(point);
    }
  }
  const curve = [kept[0]!];
  for (let i = 1; i + 1 < kept.length; i++) {
    const bend = kept[i]!;
    const [start, end] = [halfway(kept[i - 1]!, bend), halfway(bend, kept[i + 1]!)];
    for (let part = 0; part <= PARTS; part++) {
      const [t, rest] = [part / PARTS, 1 - part / PARTS];
      const at = (along: "x" | "y"): number =>
        rest * rest * start[along] + 2 * rest * t * bend[along] + t * t * end[along];
      curve.push({ x: at("x"), y: at("y") });
    }
  }
  // The end is where the hand is.
  curve.push(points.at(-1)!);
  return curve;
}
