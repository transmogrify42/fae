import type { Quality } from "./between.ts";

/** What to say about the picture: in the order of the page. */
export function describe(quality: Quality, isLess: boolean, isFullColor: boolean): string[] {
  const { framesPerSecond, dropped, kilobitsPerSecond, limit, isOnGpu, processor, graphics } = quality;
  let state = "Full";
  if (limit === "person") {
    state = "Lowered by your limit";
  } else if (limit === "connection") {
    state = "Slow connection";
  } else if (isLess) {
    state = "Using less data";
  } else if (!isFullColor) {
    state = "Reduced color";
  }
  const share = (name: string, busy: number) =>
    busy < 0 ? [] : [`${name} ${Math.round(busy * 100)}%`];
  return [
    state,
    `${Math.round(framesPerSecond)} per second`,
    // Even one shows.
    `${Math.ceil(dropped * 100)}%`,
    `${(kilobitsPerSecond / 1000).toFixed(1)} Mbit/s`,
    isOnGpu ? "GPU" : "CPU",
    [...share("CPU", processor), ...share("GPU", graphics)].join(", "),
  ];
}
