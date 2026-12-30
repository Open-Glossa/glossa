// Settings → Your library → Copies of your books. At the top, the one thing worth knowing: whether there is a second copy.
// Then the folders, and any that can't be found. Books are listed one by one only with a synced copy or another device,
// since otherwise every row would say the same. The rules are in the core (storage.overview, storage.free, sync.fetch).

import { inPhoneApp } from "../phone";
import { Message, run } from "../api";
import { ask } from "../ask";
import { segmented } from "../controls";
import { badge, button, clear, h } from "../dom";
import { formatTime } from "../helpers";
import { icon } from "../icons";
import { fetchBook, refreshSync, showProblem } from "../syncstate";
import { sizeText } from "../syncwords";

interface Place { id: string; kind: "folder" | "bibles" | "sync" | "device"; name: string; path?: string; online: boolean; note?: string; count: number; bytes: number; at?: number }
interface Book { id: string; kind: "book" | "bible"; title: string; bytes: number; places: string[]; here: boolean; can_keep: boolean; can_free: boolean }
interface Overview { places: Place[]; books: Book[] }

const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`;

export function storageSection(): { el: HTMLElement; show: () => void } {
  const msg = new Message();
  const status = h("div", {});
  const places = h("div", { class: "copies-grid" });
  const missing = h("div", {});
  const books = h("div", { class: "settings-card" });
  const search = h("input", { type: "search", placeholder: "Find a book", "aria-label": "Find a book" }) as HTMLInputElement;
  let show: "all" | "one" | "free" = "all";
  // "Only one copy" means something only where there can be a second: the synced copy or another device. A synced
  // copy that cannot be read would make every book look like its only one, so then nothing is said either.
  let compare = false;
  let data: Overview = { places: [], books: [] };
  let busy = false;

  const filter = segmented({ label: "Which books to list", options: [["all", "All"], ["one", "Only one copy"], ["free", "Can free space"]], value: "all", onChange: (v) => { show = v as typeof show; paintBooks(); } });
  const list = h("div", {}, h("h3", {}, "Your books"), h("div", { class: "row wrap" }, search, filter), books);
  list.hidden = true; // until the places are known
  search.addEventListener("input", () => paintBooks());

  // showLone narrows the list to the books with one copy and brings it into view.
  function showLone() {
    filter.querySelector<HTMLInputElement>('input[value="one"]')?.click();
    list.scrollIntoView({ block: "start" });
  }

  function statusCard(kind: "ok" | "warn", mark: string, title: string, text: string, action?: HTMLElement): HTMLElement {
    return h("div", { class: "copies-status" },
      h("span", { class: `copies-mark ${kind}` }, icon(mark)),
      h("div", { class: "grow" }, h("strong", {}, title), h("small", { class: "hint" }, text)),
      action ?? null);
  }

  const openSync = (label: string) => button(label, () => { location.hash = "#settings/sync"; }, { class: "primary" });

  function paintStatus() {
    const sync = data.places.find((p) => p.kind === "sync");
    const lone = data.books.filter((b) => b.places.length === 1).length;
    if (!data.books.length) return clear(status);
    if (sync && !sync.online) return clear(status, statusCard("warn", "sync", "Your synced copy can't be checked", sync.note ? sync.note[0].toUpperCase() + sync.note.slice(1) : "", openSync("Open Sync")));
    if (!compare) return clear(status, statusCard("warn", "sync", "Sync is off", "OpenGlossa isn't keeping a second copy of your books.", openSync("Set up sync")));
    clear(status, lone
      ? statusCard("warn", "copy", `${plural(lone, "book")} ${lone === 1 ? "has" : "have"} only one copy`, "If that place is lost, so is the book.", button("Show them", showLone))
      : statusCard("ok", "check", "Everything has a second copy", "Nothing depends on a single place."));
  }

  function placeCard(p: Place): HTMLElement {
    const mark = { folder: "folder", bibles: "reader", sync: "sync", device: "panel" }[p.kind];
    const detail = p.kind === "device" ? (p.at ? `As of ${formatTime(p.at)}` : "") : inPhoneApp() || p.kind === "bibles" ? "" : p.path ?? "";
    const known = !(p.kind === "sync" && !p.online);
    return h("div", { class: "copies-place" },
      h("div", { class: "row" }, icon(mark), h("strong", {}, p.name)),
      h("div", { class: "copies-count" }, known ? plural(p.count, p.kind === "folder" ? "book" : p.kind === "bibles" ? "Bible" : "item") : "Not checked"),
      h("small", { class: "hint" }, known ? sizeText(p.bytes) : ""),
      detail ? h("small", { class: "hint copies-path", title: detail }, detail) : null);
  }

  function missingRow(p: Place): HTMLElement {
    return h("div", { class: "storage-row" },
      h("div", { class: "grow" },
        h("strong", {}, p.name),
        h("small", { class: "hint" }, [plural(p.count, "book"), inPhoneApp() ? "" : p.path].filter(Boolean).join(" · "))),
      button("Remove", () => void removeFolder(p), { class: "danger", "aria-label": `Remove ${p.name}` }));
  }

  // act runs one change, shows what went wrong and reads everything again.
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

  async function removeFolder(p: Place) {
    if (!(await ask(`Remove ${p.name}?`, "It and its books leave the library. No files are deleted.", "Remove"))) return;
    await act(async () => {
      await run("library.remove_folder", { id: p.id });
      msg.ok(`Removed ${p.name}.`);
    });
  }

  async function freeSpace(b: Book) {
    // The synced copy is checked here, but a cloud app may not have sent it on yet.
    if (!(await ask("Free up space?", `${b.title} is removed from here and stays in your synced copy. If a cloud app carries your sync folder, let it finish uploading first.`, "Free up space", false))) return;
    await act(() => run("storage.free", { item_id: b.id }));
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
        b.can_free ? button("Free up space", () => void freeSpace(b)) : null));
  }

  function paintBooks() {
    const q = search.value.trim().toLowerCase();
    const found = data.books.filter((b) => (!compare || show === "all" || (show === "one" ? b.places.length === 1 : b.can_free)) && b.title.toLowerCase().includes(q));
    clear(books, found.length ? found.map(bookRow) : h("p", { class: "hint" }, data.books.length ? "Nothing matches." : "No books yet."));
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
    filter.hidden = !compare;
    list.hidden = !elsewhere;
    paintStatus();
    const gone = data.places.filter((p) => p.kind === "folder" && !p.online);
    const here = data.places.filter((p) => !gone.includes(p));
    clear(places, here.length ? here.map(placeCard) : h("p", { class: "hint" }, "Nothing is stored yet."));
    clear(missing, gone.length ? [h("h3", {}, "Can't be found"), h("div", { class: "settings-card copies-missing" }, gone.map(missingRow))] : null);
    paintBooks();
  }

  const el = h("div", {}, status, msg.el, missing, places, list); // what needs doing comes first
  return { el, show: () => void load() };
}
