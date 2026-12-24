// What every window over the desktop does.

export function setUp(dialog: HTMLDialogElement, onClose: () => void): void {
  dialog.querySelector(".close")!.addEventListener("click", () => dialog.close());
  dialog.addEventListener("close", onClose);
  // Beside the window is the dialog itself, and in it are its parts.
  dialog.addEventListener("mousedown", (event) => {
    if (event.target === dialog) {
      dialog.close();
    }
  });
}
