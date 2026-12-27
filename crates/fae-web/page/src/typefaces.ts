// The typefaces that text was copied in, if this computer has them. Naming one in CSS isn't enough,
// because some systems then show a similar one.

/** Each name asks the system, and few people copy from more. */
const MOST = 64;

const known = new Map<string, Promise<boolean>>();

/** Shows this in the first of these that is installed. It takes a moment, and until then it looks as usual. */
export async function wear(element: HTMLElement, names: string[]): Promise<void> {
  for (const name of names) {
    if (await isInstalled(name)) {
      // For letters that it doesn't have.
      element.style.fontFamily = `"${name}", var(--usual)`;
      return;
    }
  }
}

function isInstalled(name: string): Promise<boolean> {
  let answer = known.get(name);
  if (!answer) {
    if (known.size >= MOST) {
      return Promise.resolve(false);
    }
    // Nothing here is fetched. Some have "Regular" in the name of their usual one.
    const face = new FontFace("copied", `local("${name}"), local("${name} Regular")`);
    answer = face.load().then(
      () => true,
      () => false,
    );
    known.set(name, answer);
  }
  return answer;
}
