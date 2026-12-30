// Settings → Your library → Books and Bibles: the places books and Bibles are kept (folders here, the synced copy, other
// devices), which places have each one, and keeping a book on this device or freeing its space.
// The rules are in the core (storage.overview, storage.free, sync.fetch).

import { inPhoneApp } from "../phone";
import { Message, run } from "../api";
import { ask } from "../ask";
import { named, segmented, tip } from "../controls";
import { badge, button, clear, h } from "../dom";
import { formatTime } from "../helpers";
import { fetchBook, refreshSync, showProblem } from "../syncstate";
import { sizeText } from "../syncwords";

interface Place { id: string; kind: "folder" | "bibles" | "sync" | "device"; name: string; path?: string; online: boolean; note?: string; count: number; bytes: number; at?: number }
interface Book { id: string; kind: "book" | "bible"; title: string; bytes: number; places: string[]; here: boolean; can_keep: boolean; can_free: boolean }
interface Overview { places: Place[]; books: Book[] }

export function storageSection(): { el: HTMLElement; show: () => void } {
  const msg = new Message();
  const placeMsg = new Message();
  const places = h("div", { class: "settings-card" });
  const books = h("div", { class: "settings-card" });
  const search = h("input", { type: "search", placeholder: "Find a book", "aria-label": "Find a book" }) as HTMLInputElement;
  let onlyOne = false;
  // "Only one copy" means something only where there can be a second: the synced copy or another device. A synced
  // copy that cannot be read would make every book look like its only one, so then nothing is said either.
  let compare = false;
  let data: Overview = { places: [], books: [] };
  let busy = false;

  const filter = segmented({ label: "Which books to list", options: [["all", "All"], ["one", "Only one copy"]], value: "all", onChange: (v) => { onlyOne = v === "one"; paintBooks(); } });
  const filterHelp = h("p", { class: "hint" }, "A book marked Only one copy is kept in one place. If that place is lost, so is the book.");
  search.addEventListener("input", () => paintBooks());

  function placeRow(p: Place): HTMLElement {
    const detail = [inPhoneApp() ? "" : p.path, p.kind === "device" && p.at ? `as of ${formatTime(p.at)}` : ""].filter(Boolean).join(" · ");
    return h("div", { class: "storage-row" },
      h("div", {},
        h("strong", {}, p.name), " ",
        p.kind === "device" ? badge("Other device") : p.online ? badge("Available", "ok") : badge(p.note ?? "Not available", "warn"),
        detail ? h("small", { class: "hint" }, detail) : null),
      h("div", { class: "row" },
        h("span", {}, p.kind === "sync" && !p.online ? "" : `${p.count} ${p.kind === "folder" ? "book" : p.kind === "bibles" ? "Bible" : "item"}${p.count === 1 ? "" : "s"} · ${sizeText(p.bytes)}`),
        // A folder that is gone would otherwise stay listed for good.
        p.kind === "folder" && !p.online ? button("Remove", () => void removeFolder(p), { class: "danger", "aria-label": `Remove ${p.name}` }) : null));
  }

  async function removeFolder(p: Place) {
    if (!(await ask(`Remove ${p.name}?`, "It and its books leave the library. No files are deleted.", "Remove"))) return;
    placeMsg.clear();
    if (await placeMsg.attempt(() => run("library.remove_folder", { id: p.id }))) placeMsg.ok(`Removed ${p.name}.`);
    await load();
  }

  async function act(work: () => Promise<unknown>) {
    if (busy) return;
    busy = true;
    msg.clear();
    try {
      await work();
    } catch (e) {
      showProblem(msg, e);
    } finally {
      busy = false;
    }
    await load();
  }

  function bookRow(b: Book): HTMLElement {
    const names = data.places.filter((p) => b.places.includes(p.id)).map((p) => p.name);
    return h("div", { class: "storage-row" },
      h("div", {},
        h("strong", {}, b.title), " ",
        b.kind === "bible" ? badge("Bible") : null, " ",
        compare && b.places.length === 1 ? badge("Only one copy", "warn") : null,
        h("small", { class: "hint" }, names.join(", ") || "No copy found")),
      h("div", { class: "row" },
        h("span", { class: "hint" }, sizeText(b.bytes)),
        b.can_keep ? button("Keep on this device", () => void act(async () => {
          await refreshSync(); // the status may date from before sync was set up or unlocked
          await fetchBook(b.id, msg);
        })) : null,
        b.can_free ? button("Free up space", () => void act(() => run("storage.free", { item_id: b.id }))) : null));
  }

  function paintBooks() {
    const q = search.value.trim().toLowerCase();
    const list = data.books.filter((b) => (!(compare && onlyOne) || b.places.length === 1) && b.title.toLowerCase().includes(q));
    clear(books, list.length ? list.map(bookRow) : h("p", { class: "hint" }, data.books.length ? "Nothing matches." : "No books yet."));
  }

  async function load() {
    try {
      data = await run<Overview>("storage.overview");
      // The overview knows a Bible by its id only; show its name.
      const mods = await run<{ id: string; name: string }[]>("bible.modules", { kind: "all" }).catch(() => []);
      const names = new Map(mods.map((m) => [`bible:${m.id}`, m.name]));
      for (const b of data.books) b.title = names.get(b.id) || b.title;
    } catch (e) {
      return showProblem(msg, e);
    }
    const elsewhere = data.places.some((p) => p.kind === "sync" || p.kind === "device");
    compare = elsewhere && !data.places.some((p) => p.kind === "sync" && !p.online);
    freeHelp.hidden = !elsewhere;
    if (freeMark) freeMark.hidden = !elsewhere;
    filter.hidden = filterHelp.hidden = !compare;
    clear(places, data.places.length ? data.places.map(placeRow) : h("p", { class: "hint" }, "Nothing is stored yet."));
    paintBooks();
  }

  const [freeMark, freeLine] = inPhoneApp() ? [] : tip("Free up space removes only copies that came from your other devices, after checking the synced copy. If a cloud app carries your sync folder, make sure it has finished uploading first. Other devices are shown as they were at their last sync.", "freeing up space");
  // Freeing space, like a second copy, needs a synced copy or another device.
  const freeHelp = h("div", { hidden: true }, freeLine ?? null);
  const el = h("div", {},
    h("h3", {}, "Places"), places, placeMsg.el,
    named(h("h3", {}, "All books and Bibles"), freeMark), freeHelp,
    h("div", { class: "row wrap" }, search, filter), filterHelp,
    msg.el, books);
  filter.hidden = filterHelp.hidden = true; // until the places are known
  return { el, show: () => void load() };
}
