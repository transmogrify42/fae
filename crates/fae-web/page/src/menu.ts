// A menu that a button opens below it. The browser closes it with Escape and with a click beside it,
// and gives the focus back to the button.

export function setUp(button: HTMLButtonElement, menu: HTMLElement): void {
  button.popoverTargetElement = menu;
  button.ariaHasPopup = "menu";
  // Before it is there, so that it never shows in another place.
  menu.addEventListener("beforetoggle", () => {
    const { right, bottom } = button.getBoundingClientRect();
    menu.style.right = `${document.documentElement.clientWidth - right}px`;
    menu.style.top = `${bottom + 6}px`;
  });
  menu.addEventListener("click", () => menu.hidePopover());
  const items = [...menu.querySelectorAll<HTMLElement>("[role=menuitem]")];
  menu.addEventListener("keydown", (event) => {
    const at = items.indexOf(document.activeElement as HTMLElement);
    const places: Record<string, number> = {
      ArrowDown: at + 1,
      ArrowUp: at - 1,
      Home: 0,
      End: -1,
    };
    const place = places[event.key];
    if (place !== undefined) {
      event.preventDefault();
      items.at(place % items.length)!.focus();
    } else if (event.key === "Tab") {
      event.preventDefault();
      menu.hidePopover();
    }
  });
}
