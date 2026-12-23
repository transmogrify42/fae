// What the sign-in page looks like. The administrator picks one for everyone, and each person can
// pick another in their browser.

const KEPT = "theme";

const { dataset } = document.documentElement;

/** Shows the person's own, and lets them pick another. */
export function setUp(): void {
  const themes = [...document.querySelectorAll<HTMLInputElement>("[name=theme]")];
  const show = (name: string | null | undefined): void => {
    const theme = themes.find(({ value }) => value === name);
    if (theme) {
      theme.checked = true;
      dataset.theme = theme.value;
    }
  };
  show(dataset.theme);
  show(localStorage.getItem(KEPT));
  for (const theme of themes) {
    theme.addEventListener("change", () => {
      localStorage.setItem(KEPT, theme.value);
      show(theme.value);
    });
  }
}
