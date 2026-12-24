/** Gives the browser a file to keep. */
export function save(name: string, file: Blob): void {
  const link = document.createElement("a");
  link.href = URL.createObjectURL(file);
  link.download = name;
  link.click();
  // The browser needs it for a moment.
  setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
}

/** Opens the browser's own dialog for printing this PDF. */
export function print(file: Blob): void {
  const frame = document.createElement("iframe");
  frame.className = "printed";
  frame.src = URL.createObjectURL(file);
  frame.addEventListener("load", () => frame.contentWindow?.print());
  // The last one has to stay while the dialog is open, and nothing says when that ends.
  const last = document.querySelector<HTMLIFrameElement>("iframe.printed");
  if (last) {
    URL.revokeObjectURL(last.src);
    last.remove();
  }
  document.body.append(frame);
}
