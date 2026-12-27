// What there is in a folder that someone uploads.

import type { Item } from "./between.ts";

export const UNREADABLE = "This file can't be read. It may have been moved or changed.";

type Folder = { name: string; is: Item[] };

/** Those that someone has chosen, which browsers give as files with paths. */
export function foldersOf(files: File[]): Folder[] {
  const top: Item[] = [];
  const folders = new Map([["", top]]);
  const find = (path: string): Item[] => {
    let inside = folders.get(path);
    if (!inside) {
      inside = [];
      folders.set(path, inside);
      const { name, above } = split(path);
      find(above).push({ name, is: inside });
    }
    return inside;
  };
  for (const file of files) {
    find(split(file.webkitRelativePath).above).push({ name: file.name, is: file });
  }
  return top.filter((item): item is Folder => Array.isArray(item.is));
}

function split(path: string): { above: string; name: string } {
  const slash = path.lastIndexOf("/");
  return { above: path.slice(0, Math.max(0, slash)), name: path.slice(slash + 1) };
}

/** Everything in a folder that someone has dropped, and in those inside of it. */
export async function read(folder: FileSystemDirectoryEntry): Promise<Item["is"]> {
  const reader = folder.createReader();
  const items: Item[] = [];
  try {
    for (;;) {
      // Browsers only give some at a time.
      const entries = await new Promise<FileSystemEntry[]>((resolve, reject) =>
        reader.readEntries(resolve, reject),
      );
      if (entries.length === 0) {
        return items;
      }
      const files = entries.filter(({ isFile }) => isFile) as FileSystemFileEntry[];
      items.push(...(await Promise.all(files.map(open))));
      for (const entry of entries.filter(({ isDirectory }) => isDirectory)) {
        items.push({ name: entry.name, is: await read(entry as FileSystemDirectoryEntry) });
      }
    }
  } catch {
    return "This folder can't be read.";
  }
}

function open(entry: FileSystemFileEntry): Promise<Item> {
  const { name } = entry;
  return new Promise((resolve) =>
    entry.file(
      (file) => resolve({ name, is: file }),
      () => resolve({ name, is: UNREADABLE }),
    ),
  );
}
