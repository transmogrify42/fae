// The one thing that floats over a desktop. It takes the shape of what there is to do: the faces
// of who is there, an answer to someone, the list of people, or a pen.

const CALM = matchMedia("(prefers-reduced-motion: reduce)");

const island = document.querySelector<HTMLElement>("#island")!;

export type Shape = "faces" | "question" | "list" | "pen";

/** Changes what is in it, and lets it grow or shrink into that. */
export function reshape(change: () => void): void {
  const before = island.getBoundingClientRect();
  change();
  const after = island.getBoundingClientRect();
  const isSame = before.width === after.width && before.height === after.height;
  if (isSame || before.width === 0 || after.width === 0 || CALM.matches) {
    return;
  }
  const size = ({ width, height }: DOMRect): Keyframe => ({
    width: `${width}px`,
    height: `${height}px`,
  });
  // Fast at first and slow at the end, like something that has weight.
  island.animate([size(before), size(after)], {
    duration: 420,
    easing: "cubic-bezier(0.22, 1, 0.3, 1)",
  });
}

export function setShape(shape: Shape): void {
  island.dataset.shape = shape;
}

export function has(target: EventTarget | null): boolean {
  return target instanceof Node && island.contains(target);
}

export function find<Kind extends HTMLElement>(what: string): Kind {
  return island.querySelector<Kind>(what)!;
}
