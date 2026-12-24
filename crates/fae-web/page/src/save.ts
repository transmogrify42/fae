/** Gives the browser a file to keep. */
export function save(name: string, file: Blob): void {
  const link = document.createElement("a");
  link.href = URL.createObjectURL(file);
  link.download = name;
  link.click();
  // The browser needs it for a moment.
  setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
}
