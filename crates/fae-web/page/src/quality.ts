import type { Quality } from "./between.ts";

/** What to say about the picture: first how good it is, then what the page shows below. */
export function describe(quality: Quality, isLess: boolean, isFullColor: boolean): string[] {
  const { delay, framesPerSecond, dropped, kilobitsPerSecond, limit, isOnGpu, processor, graphics } = quality;
  let state = "Full quality";
  if (limit === "person") {
    state = "Your speed limit is lowering the quality";
  } else if (limit === "connection") {
    state = "Your connection is lowering the quality";
  } else if (isLess) {
    state = "Using less data";
  } else if (!isFullColor) {
    state = "Reduced color";
  }
  const share = (name: string, busy: number) =>
    busy < 0 ? [] : [`${name} ${Math.round(busy * 100)}%`];
  return [
    state,
    `${Math.round(delay)} ms`,
    `${Math.round(framesPerSecond)} per second`,
    // Even one shows.
    `${Math.ceil(dropped * 100)}%`,
    `${(kilobitsPerSecond / 1000).toFixed(1)} Mbit/s`,
    isOnGpu ? "GPU" : "CPU",
    [...share("CPU", processor), ...share("GPU", graphics)].join(", "),
  ];
}
