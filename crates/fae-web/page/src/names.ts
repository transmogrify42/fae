// How to say who is there.

/** "Ana", "Ana and Bo" or "Ana, Bo and 3 others". */
export function together(names: string[]): string {
  const some = names.length > 3 ? [...names.slice(0, 2), `${names.length - 2} others`] : names;
  return some.length > 1 ? `${some.slice(0, -1).join(", ")} and ${some.at(-1)}` : (some[0] ?? "");
}
