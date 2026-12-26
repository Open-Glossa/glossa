// Working with other apps on a phone: saving what their Share button sends, and sharing text back. The Android shell
// does the Android side (MainActivity.kt, Inbox.kt); everything is saved through the same commands as anywhere else.

import { run } from "./api";
import { flash } from "./listpicker";

export type Shared =
  | { kind: "text"; title: string; text: string }
  | { kind: "file"; name: string; path: string }
  | { kind: "error"; name: string };

interface Native {
  shared(): string;
  sharedDone(saved: number): void;
  share(text: string): void;
  shareFile(path: string): boolean;
}

function native(): Native | undefined {
  return typeof window === "undefined" ? undefined : (window as unknown as { GlossaAndroid?: Native }).GlossaAndroid;
}

export interface Saved {
  message: string;
  view: string; // where to see what was saved; "" when nothing was
  count: number;
}

// saveShared saves text and links as notes and files as library books.
export async function saveShared(items: Shared[], call: typeof run = run): Promise<Saved> {
  const lines: string[] = [];
  let view = "";
  let count = 0;
  for (const item of items) {
    if (item.kind === "error") lines.push(`Could not read ${item.name}.`);
    if (item.kind !== "text") continue;
    try {
      const note = await call<{ id: string }>("note.create", { body: item.text, ...(item.title ? { title: item.title } : {}) });
      view = `notes/note/${note.id}`;
      count++;
      lines.push("Saved to your notes.");
    } catch (e) {
      lines.push(`Could not save the note: ${e}`);
    }
  }
  const paths = items.flatMap((i) => (i.kind === "file" ? [i.path] : []));
  if (paths.length) {
    try {
      const r = await call<{ summary: string; added: number; errors: { rel_path: string; error: string }[] | null }>("library.add", { paths });
      view = "library";
      count += r.added;
      lines.push(r.summary, ...(r.errors ?? []).map((e) => `${e.rel_path.split("/").pop()}: ${e.error}`));
    } catch (e) {
      lines.push(`Could not add to your library: ${e}`);
    }
  }
  return { message: [...new Set(lines)].join(" "), view, count };
}

// receiveShared takes what other apps have shared, now and each time the shell says there is more.
export function receiveShared(go: (view: string) => void) {
  const shell = native();
  if (!shell?.shared) return;
  const take = async () => {
    const items = JSON.parse(shell.shared()) as Shared[];
    if (!items.length) return;
    const saved = await saveShared(items);
    shell.sharedDone(saved.count);
    if (saved.view) go(saved.view);
    if (saved.message) flash(saved.message);
  };
  const mobile = (window as unknown as { glossaMobile?: { shared?: () => void } }).glossaMobile;
  if (mobile) mobile.shared = () => void take();
  void take();
}

// canShare is true where there is a Share sheet to hand text to.
export const canShare = () => !!native()?.share;

export function shareText(text: string) {
  native()?.share(text);
}

// shareNote shares a note as Markdown. It goes through export.make, so the licences of what it quotes apply.
export async function shareNote(id: string, title: string) {
  try {
    const r = await run<{ path: string }>("export.make", { sources: [{ kind: "note", id }], format: "md", title });
    if (!native()?.shareFile(r.path)) flash("This note is too long to share as text.");
  } catch (e) {
    flash(`Could not share the note: ${e}`);
  }
}
