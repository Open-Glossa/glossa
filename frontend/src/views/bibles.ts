// Bibles: get Bibles from the online catalogues (the default), the installed modules, and
// installing one from a file or folder. Every action is a bible.* command.

import { ask } from "../ask";
import { CatalogueItem, Message, Module, paramEnum, pick, run } from "../api";
import { biblesChanged } from "../bibles";
import { icon } from "../icons";
import { inPhoneApp, onPhone } from "../phone";
import { chip, switchInput } from "../controls";
import { badge, button, clear, field, h, select } from "../dom";
import { aiEditor, licenceChooser, licenceLine, plainName, termsText } from "../licence";
import { CHOICES } from "../licencewords";
import { kindLabel } from "../markupwords";
import { alsoInText, hiddenText, moveSource, showDuplicatesLabel, sourceMoveLabel } from "../sourceorderwords";

type Tab = "get" | "installed" | "file";

export function biblesView() {
  const get = getBibles(() => installed.show());
  const installed = installedList(() => get.show());
  const file = installForm(() => installed.show());
  const panels: Record<Tab, { el: HTMLElement; show(): void }> = { get, installed, file };
  const tabs: Record<Tab, HTMLButtonElement> = {
    get: button("Download", () => open("get")),
    installed: button("Installed", () => open("installed")),
    file: button("From a file", () => open("file")),
  };
  let current: Tab = "get";

  function open(t: Tab) {
    current = t;
    for (const [k, b] of Object.entries(tabs)) b.setAttribute("aria-pressed", String(k === t));
    for (const [k, p] of Object.entries(panels)) p.el.hidden = k !== t;
    panels[t].show();
  }

  const el = h("div", { class: "view" },
    h("div", { class: "row between wrap" }, h("h1", {}, "Get Bibles"),
      h("div", { class: "tabs bible-tabs", role: "group", "aria-label": "Bibles sections" }, tabs.get, tabs.installed, tabs.file)),
    get.el, installed.el, file.el);
  for (const [k, b] of Object.entries(tabs)) b.setAttribute("aria-pressed", String(k === current));
  for (const [k, p] of Object.entries(panels)) p.el.hidden = k !== current;
  return { el, show: () => panels[current].show() };
}

// getMore opens Get Bibles on one kind of text, with a name already searched for: the way out of an empty study tool.
let wanted: { kind: string; search: string; anyLanguage: boolean } | null = null;
export function getMore(kind: "bible" | "commentary" | "dictionary", search = "", anyLanguage = false): void {
  wanted = { kind, search, anyLanguage };
  location.hash = "#bibles";
}

interface Available {
  items: CatalogueItem[];
  total: number;
  duplicates_hidden: number;
  languages: { code: string; name: string; count: number }[];
  enabled: boolean;
  cached: boolean;
}

interface Progress { source: string; item: string; phase: string; done: number; total: number }

export function size(n?: number): string {
  if (!n) return "—";
  return n >= 1 << 20 ? `${(n / (1 << 20)).toFixed(1)} MB` : `${Math.max(1, Math.round(n / 1024))} KB`;
}

const nouns: Record<string, string> = { bible: "Bibles", commentary: "commentaries and cross-reference sets", dictionary: "dictionaries and lexicons" };

function licenceText(l: CatalogueItem["licence"], kind?: CatalogueItem["licence_kind"]): string {
  return plainName(l, kind) + (l?.spdx ? ` (${l.spdx})` : "");
}

// languageName turns a module's language code ("grc") into its name; anything else is shown with a capital.
function languageName(code: string): string {
  try {
    if (code.length === 2 || code.length === 3) return new Intl.DisplayNames(["en"], { type: "language" }).of(code) ?? code;
  } catch { /* not a code: fall through */ }
  return code.charAt(0).toUpperCase() + code.slice(1);
}

// getBibles lists what the catalogues offer, with a language picker, search and Install buttons.
function getBibles(changed: () => void) {
  const msg = new Message();
  const off = h("div", { class: "card", hidden: true });
  const what = select([["bible", "Bibles"], ["commentary", "Commentaries and cross-references"], ["dictionary", "Dictionaries and lexicons"]],
    "bible", { "aria-label": "What to get" });
  const language = select([["", "All languages"]], "", { "aria-label": "Language" });
  const search = h("input", { type: "search", placeholder: "Search names", "aria-label": "Search Bibles" });
  const licence = select([["", "Any licence"], ...CHOICES.map(([k, name]) => [k, name] as [string, string])], "", { "aria-label": "Licence" });
  const installableChip = chip({ label: "Only ones OpenGlossa can install", checked: true });
  const installable = installableChip.querySelector("input")!;
  const status = h("p", { class: "hint", role: "status" });
  const list = h("div", { class: "table-wrap" });
  const dialog = h("div");
  const orderList = h("ol", { class: "source-order", "aria-label": "Source order" });
  const orderBox = h("details", { class: "more source-order-box" },
    h("summary", {}, "Source order"),
    h("p", { class: "hint" }, "When more than one source offers the same Bible, Get Bibles lists the copy from the source nearest the top and hides the others."),
    orderList);
  const dupLine = h("p", { class: "hint dup-line", hidden: true });
  let sources: { id: string; name: string }[] = [];
  let showDuplicates = false;
  const preferred = (navigator.language || "en").split("-")[0].toLowerCase();
  let pickedLanguage = false;
  let timer = 0;

  const disableButton = button("Turn off catalogues", () => disable(), { hidden: true });
  const lessUsed = [licence, installableChip, button("Refresh catalogues", () => refresh()), disableButton];
  const toolbar = h("div", { class: "row wrap" }, what, language, h("div", { class: "grow" }, search));
  const more = h("details", { class: "shelf-more" }, h("summary", {}, icon("sliders"), "More"), h("div", { class: "row wrap" }, lessUsed), orderBox);
  // Nothing here does anything until the catalogues are on, so it shows then.
  const shelf = h("div", { hidden: true }, toolbar, more, status);

  const el = h("section", { "aria-label": "Get Bibles" },
    off, shelf, msg.el, dialog, list, dupLine);

  language.addEventListener("change", () => { pickedLanguage = true; load(); });
  what.addEventListener("change", () => load());
  for (const c of [licence, installable]) c.addEventListener("change", () => load());
  search.addEventListener("input", () => { clearTimeout(timer); timer = window.setTimeout(load, 250); });

  async function disable() {
    if ((await msg.attempt(() => run("bible.sources", { enable: false }))) !== undefined) {
      msg.ok("Bible catalogues are off. Installed Bibles stay, and OpenGlossa stops downloading the lists.");
      load();
    }
  }

  async function enable() {
    if ((await msg.attempt(() => run("bible.sources", { enable: true }))) !== undefined) refresh();
  }

  async function refresh() {
    msg.info("Downloading the catalogues…");
    const r = await msg.attempt(() => run<{ sources: { name: string; error?: string }[] }>("bible.sources", { refresh: true }));
    if (!r) return;
    const failed = r.sources.filter((s) => s.error);
    if (failed.length) msg.info(`Could not refresh ${failed.map((s) => s.name).join(", ")}; their cached lists are used.`);
    else msg.clear();
    void loadOrder();
    load();
  }

  function drawOrder(focus = "") {
    clear(orderList, ...sources.map((s, i) => h("li", {},
      h("span", { class: "grow" }, s.name),
      button("↑", () => moveTo(i, -1), { "aria-label": sourceMoveLabel(s.name, -1), "data-id": s.id, "data-dir": "up", disabled: i === 0 }),
      button("↓", () => moveTo(i, 1), { "aria-label": sourceMoveLabel(s.name, 1), "data-id": s.id, "data-dir": "down", disabled: i === sources.length - 1 }))));
    if (focus) orderList.querySelector<HTMLButtonElement>(focus)?.focus();
  }

  async function moveTo(i: number, delta: number) {
    const order = moveSource(sources.map((s) => s.id), i, delta);
    const r = await msg.attempt(() => run<{ sources: { id: string; name: string }[] }>("bible.sources", { order }));
    if (!r) return;
    sources = r.sources;
    const next = i + delta;
    // The moved source keeps the keyboard; at either end one of its buttons is disabled, so use the other.
    const dir = next === 0 ? "down" : next === sources.length - 1 ? "up" : delta < 0 ? "up" : "down";
    drawOrder(`button[data-id="${order[next]}"][data-dir="${dir}"]`);
    void load();
  }

  async function loadOrder() {
    const r = await run<{ sources: { id: string; name: string }[] }>("bible.sources").catch(() => null);
    if (!r) return;
    sources = r.sources;
    drawOrder();
  }

  async function load() {
    const params: Record<string, unknown> = { limit: 500, supported: installable.checked, kind: what.value };
    if (showDuplicates) params.include_duplicates = true;
    if (language.value) params.language = language.value;
    if (search.value.trim()) params.text = search.value.trim();
    if (licence.value) params.licence_kind = licence.value;
    const r = await msg.attempt(() => run<Available>("bible.available", params));
    if (!r) return;
    off.hidden = r.enabled;
    shelf.hidden = !r.enabled && !r.cached;
    disableButton.hidden = !r.enabled;
    clear(off, h("h2", {}, "Free Bibles to download"),
      h("p", {}, "Commentaries and lexicons too. Turn this on to get the lists. Nothing about you is sent."),
      button("Turn on Bible catalogues", enable, { class: "primary" }),
      h("details", { class: "more" }, h("summary", {}, "Where they come from"),
        h("p", { class: "hint" }, "CrossWire (crosswire.org), eBible.org, the Free Use Bible API (bible.helloao.org), STEPBible (stepbible.org) and the publishers of its other datasets.")));
    if (fillLanguages(r)) return load();
    status.textContent = r.cached ? `${r.total.toLocaleString()} ${nouns[what.value] ?? "items"}${r.total > r.items.length ? `, showing ${r.items.length}` : ""}.` :
      r.enabled ? "No catalogue downloaded yet. Choose Refresh catalogues." : "";
    dupLine.hidden = r.duplicates_hidden === 0;
    clear(dupLine, hiddenText(r.duplicates_hidden), " · ",
      button(showDuplicatesLabel(showDuplicates), () => { showDuplicates = !showDuplicates; void load(); },
        { class: "link", "aria-pressed": String(showDuplicates) }));
    clear(list, r.items.length === 0 ? (r.cached ? h("p", { class: "empty" }, "Nothing matches.") : null) :
      h("table", { class: "list" },
        h("thead", {}, h("tr", {}, ["Name", "Language", "Licence", "Size", ""].map((t) => h("th", { scope: "col" }, t)))),
        h("tbody", {}, r.items.map(row))));
  }

  // fillLanguages refreshes the picker; it returns true when it chose the user's own language
  // for the first time, so the list must be loaded again.
  function fillLanguages(r: Available): boolean {
    const want = language.value;
    language.replaceChildren(h("option", { value: "" }, "All languages"),
      ...r.languages.map((l) => h("option", { value: l.code }, `${l.name} (${l.count})`)));
    language.value = want;
    if (!pickedLanguage && !want && r.languages.some((l) => l.code === preferred)) {
      pickedLanguage = true;
      language.value = preferred;
      return true;
    }
    return false;
  }

  function row(it: CatalogueItem) {
    const action = h("td", { class: "actions" });
    if (it.installed && !it.update_available) action.append(badge("Installed", "ok"));
    else if (it.locked) action.append(badge("Locked", "bad"), " ", h("small", { class: "hint" }, "Needs the publisher's unlock key"));
    else if (!it.supported) action.append(h("small", { class: "hint" }, `Not available: ${it.reason ?? ""}`));
    else {
      const verb = it.update_available ? "Update" : "Install";
      action.append(button(verb, () => start(it, action), { "aria-label": `${verb} ${it.name}` }));
    }
    return h("tr", {},
      h("td", {}, h("strong", {}, it.name), h("br"),
        h("small", { class: "hint" }, `${it.abbreviation || it.id} · ${it.source_name}${it.version ? ` · version ${it.version}` : ""}`),
        it.duplicate_of ? h("small", { class: "hint dup-mark" }, " · ", alsoInText(it.duplicate_of.source_name || it.duplicate_of.source)) : null),
      h("td", {}, it.language_name),
      h("td", {}, licenceText(it.licence, it.licence_kind), it.licence_clear ? null : h("small", { class: "hint" }, " (to confirm)")),
      h("td", { class: "num" }, it.size ? size(it.size) : ""),
      action);
  }

  const start = (it: CatalogueItem, cell: HTMLElement) => installFlow(it, cell, { msg, dialog, done: () => { changed(); void load(); }, failed: load });

  function show() {
    const asked = wanted;
    wanted = null;
    if (asked) {
      what.value = asked.kind;
      search.value = asked.search;
      // A Greek or Hebrew text is not listed under the reader's own language, which is picked otherwise.
      if (asked.anyLanguage) { pickedLanguage = true; language.value = ""; }
    }
    void loadOrder();
    return asked ? load().then(fetchMissing) : load();
  }

  // The first start fetches only the first Bibles' catalogue. What a study tool asks for is in the others.
  async function fetchMissing() {
    const r = await run<{ enabled: boolean; sources: { refreshed_at?: number }[] }>("bible.sources", {}).catch(() => null);
    if (r?.enabled && r.sources.some((s) => !s.refreshed_at)) await refresh();
  }
  return { el, show };
}

// installFlow shows the size and licence first; the download runs only after the user confirms.
// It is used by Get Bibles and by the free copies offered for books from Logos. intro is a line of
// context for the confirmation.
export interface InstallContext {
  msg: Message;
  dialog: HTMLElement;
  done: () => void;
  failed: () => Promise<void> | void;
  intro?: string;
}

export async function installFlow(it: { source: string; id: string }, cell: HTMLElement, ctx: InstallContext) {
  const { msg, dialog } = ctx;
  const pre = await msg.attempt(() => run<{ item: CatalogueItem; size: number }>("bible.get", { source: it.source, item: it.id, preview: true }));
  if (!pre) return;
  const item = pre.item;
  const verb = item.update_available ? "Update" : "Install";
  const form = item.licence_clear ? null : licenceChooser("What may you do with this text?", false);
  if (form) form.set(item.licence, item.licence_kind);
  const box = h("div", { class: "card", role: "dialog", "aria-label": `${verb} ${item.name}` },
    h("h2", {}, `${verb} ${item.name}`),
    ctx.intro ? h("p", { class: "hint" }, ctx.intro) : null,
    h("p", {}, `Download: ${size(pre.size)} from ${item.source_name}.`),
    item.licence_clear ? h("p", {}, `Licence: ${licenceText(item.licence, item.licence_kind)}. ${termsText(item.licence)}`) :
      h("p", {}, "The catalogue does not say clearly what this licence allows. Choose the nearest below; you can change it later."),
    h("details", {}, h("summary", {}, "What the source says"), h("pre", { class: "rights" }, item.rights || "Nothing")),
    form?.el,
    h("div", { class: "row" },
      button(verb, () => go(), { class: "primary" }),
      button("Cancel", () => clear(dialog))));
  clear(dialog, box);
  box.querySelector<HTMLButtonElement>(".row button")?.focus();

  async function go() {
    const params: Record<string, unknown> = { source: item.source, item: item.id, accept_licence: true };
    if (item.update_available) params.replace = true;
    if (form) Object.assign(params, bibleLicenceParams(form.value(), "licence_type"));
    clear(dialog);
    const bar = h("progress", { "aria-label": `Installing ${item.name}` });
    const phase = h("small", { class: "hint", "aria-live": "polite" }, "Starting…");
    clear(cell, bar, " ", phase);
    const poll = window.setInterval(async () => {
      const ps = await run<Progress[]>("bible.progress").catch(() => [] as Progress[]);
      const p = ps.find((x) => x.source === item.source && x.item === item.id);
      if (!p) return;
      if (p.total > 0) { bar.max = p.total; bar.value = Math.min(p.done, p.total); }
      phase.textContent = p.phase === "downloading" ? `Downloading ${size(p.done)}` : p.phase === "checking" ? "Checking" : "Converting";
    }, 400);
    try {
      const r = await run<{ module: Module; warnings: string[] }>("bible.get", params);
      clearInterval(poll);
      msg.ok(`Installed ${r.module.name}.`);
      ctx.done();
    } catch (e) {
      clearInterval(poll);
      // Reload first: a successful reload clears messages, and the failure must stay visible.
      await ctx.failed();
      msg.error(e);
    }
  }
}

// installedList shows the installed modules and available updates.
function installedList(changed: () => void) {
  const msg = new Message();
  const updates = h("div");
  const editor = h("div");
  const table = h("div", { class: "table-wrap" });
  const el = h("section", { "aria-label": "Installed Bibles" }, msg.el, updates, editor, table);

  async function show() {
    const [ms, ups] = await Promise.all([
      msg.attempt(() => run<Module[]>("bible.modules", { kind: "all" })),
      run<{ module: string; name: string; version: string; installed_version: string }[]>("bible.updates").catch(() => []),
    ]);
    if (!ms) return;
    // This list is shown again after every install, removal and licence change: tell the panes.
    void biblesChanged();
    clear(updates, ups.length ? h("p", { class: "msg", role: "status" },
      `Updates are available for ${ups.map((u) => `${u.name} (${u.installed_version || "?"} → ${u.version})`).join(", ")}. ` +
      "Update them from Get Bibles.") : null);
    clear(table, ms.length === 0 ? h("p", { class: "empty" }, "No Bibles installed yet. Get one from the catalogues, or install one from a file.") :
      h("table", { class: "list" },
        h("thead", {}, h("tr", {}, ["Name", "Kind", "Language", "Numbering", "Contents", "Licence", ""].map((t) => h("th", { scope: "col" }, t)))),
        h("tbody", {}, ms.map((m) => h("tr", {},
          h("td", {}, h("strong", {}, m.name || m.id), h("br"), h("small", { class: "hint" }, `${m.abbreviation} · ${m.id}`)),
          h("td", {}, kindLabel(m.kind)),
          h("td", {}, languageName(m.language)),
          h("td", {}, m.kind === "dictionary" || m.kind === "lexicon" ? "—" : onPhone() ? `${languageName(m.versification)} numbering` : languageName(m.versification)),
          h("td", { class: "num" }, `${(m.verse_count ?? 0).toLocaleString()} ${m.kind === "dictionary" || m.kind === "lexicon" ? "entries" : "verses"}`),
          h("td", {}, licenceLine(m.licence, "Bible", () => clear(editor, bibleLicenceEditor(m, () => { clear(editor); show(); })), m.licence_kind)),
          h("td", {}, button("Remove", () => remove(m), { class: "danger", "aria-label": `Remove ${m.name || m.id}` })))))));
  }

  async function remove(m: Module) {
    if (!(await ask(`Remove ${m.name || m.id}?`, "Its file is deleted from this computer. Your notes are kept. You can install it again later.", "Remove"))) return;
    if ((await msg.attempt(() => run("bible.remove", { module: m.id }))) !== undefined) {
      msg.ok(`Removed ${m.name || m.id}.`);
      show();
      changed();
    }
  }

  return { el, show };
}

// installForm asks only for the file. The licence is the one the file states, or Personal copy, and
// can be changed afterwards; the module's names and numbering are under More options.
function installForm(installed: () => void) {
  const msg = new Message();
  const result = h("div");
  const path = h("input", { type: "text", required: true, spellcheck: "false", placeholder: inPhoneApp() ? "No file chosen" : "Choose a file or folder" });
  const format = select([["", "Detect from file"]], "");
  paramEnum("bible.install", "format").then((fs) => fs.forEach((f) => format.append(h("option", { value: f }, f.toUpperCase()))));
  const text = (placeholder = "") => h("input", { type: "text", placeholder, autocomplete: "off" });
  const fields = {
    id: text("e.g. web"), name: text("e.g. World English Bible"), abbreviation: text("e.g. WEB"),
    language: text("e.g. eng"), version: text(), versification: text("english or hebrew"), source: text("Where it came from"),
  };
  const replace = switchInput(false, () => {});
  // The install reports no amount done, so the bar only says that it is still running.
  const working = h("progress", { "aria-label": "Installing", hidden: true });
  const install = h("button", { type: "submit", class: "primary" }, "Install");

  const browse = async (kind: "file" | "folder") => {
    const p = await msg.attempt(() => pick(kind, kind === "file" ? "Choose a Bible file, a .leaf file or a .zip archive" : "Choose a folder of Bible or .leaf files, or a SWORD module folder"));
    if (p) path.value = p;
  };

  const form = h("form", { class: "card", "aria-labelledby": "install-h" },
    h("h2", { id: "install-h" }, "Install a Bible from a file"),
    h("p", { class: "hint" }, inPhoneApp() ? "OSIS, USFM, USX or SWORD, as one file or a .zip." : "OSIS, USFM, USX or SWORD: a file, a .zip or a folder."),
    h("p", { class: "hint" }, "Commentaries and cross-references in .leaf files can be installed here too."),
    h("div", { class: "field" },
      h("label", { for: "install-path" }, inPhoneApp() ? "File" : "File or folder"),
      h("div", { class: "row" }, Object.assign(path, { id: "install-path" }),
        button("Choose file…", () => browse("file")), inPhoneApp() ? null : button("Choose folder…", () => browse("folder")))),
    h("details", { class: "more" }, h("summary", {}, "More options"),
      h("div", { class: "grid3" },
        field("Format", format),
        field("Module ID", fields.id, "Made from the abbreviation if blank"),
        field("Name", fields.name, "Read from the file if blank"),
        field("Abbreviation", fields.abbreviation),
        field("Language", fields.language, "Read from the file if blank"),
        field("Version", fields.version),
        field("Verse numbering", fields.versification),
        field("Source", fields.source)),
      h("label", { class: "check" }, replace, " Replace a Bible with the same module ID")),
    h("div", { class: "row" }, install, working),
    msg.el, result);

  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    const params: Record<string, unknown> = { path: path.value.trim() };
    if (format.value) params.format = format.value;
    for (const [k, input] of Object.entries(fields)) if (input.value.trim()) params[k] = input.value.trim();
    if (replace.checked) params.replace = true;
    msg.info("Installing… large files can take a minute. You can keep using OpenGlossa while you wait.");
    clear(result);
    working.hidden = false;
    install.disabled = true;
    const r = await msg.attempt(() => run<{ module: Module; modules?: Module[]; warnings: string[] }>("bible.install", params));
    working.hidden = true;
    install.disabled = false;
    if (!r) return;
    msg.ok(r.modules && r.modules.length > 1
      ? `Installed ${r.modules.length} modules: ${r.modules.map((m) => m.name || m.id).join(", ")}.`
      : `Installed ${r.module.name || r.module.id} (${r.module.verse_count.toLocaleString()} ${r.module.verse_count === 1 ? "verse" : "verses"}).`);
    const showResult = (m: Module) => clear(result,
      h("p", {}, licenceLine(m.licence, "Bible", () => clear(result, bibleLicenceEditor(m, (fresh) => showResult(fresh ?? m))), m.licence_kind)),
      r.warnings?.length ? h("details", {}, h("summary", {}, `${r.warnings.length} warnings`), h("ul", {}, r.warnings.map((w) => h("li", {}, w)))) : null);
    showResult(r.module);
    installed();
  });

  return { el: form, show() {} };
}

// bibleLicenceParams turns chooser values into bible.* licence parameters; typeKey is the name of
// the type parameter ("type" for bible.set_licence, "licence_type" for bible.get).
function bibleLicenceParams(v: Record<string, unknown>, typeKey: string): Record<string, unknown> {
  const p: Record<string, unknown> = { [typeKey]: v.type };
  for (const k of ["spdx", "rights_holder", "attribution", "share_allowed"]) if (v[k] !== undefined) p[k] = v[k];
  if (v.url) p.licence_url = v.url;
  if (typeKey === "licence_type") delete p.share_allowed;
  return p;
}

// bibleLicenceEditor changes an installed Bible's licence; done gets the updated module, or null
// when cancelled.
function bibleLicenceEditor(m: Module, done: (m: Module | null) => void): HTMLElement {
  const msg = new Message();
  const chooser = licenceChooser(`Licence of ${m.name || m.id}`, false);
  chooser.set(m.licence, m.licence_kind);
  const aiRule = aiEditor(m.licence_kind, m.licence?.type === "own_work", async (p) => {
    const r = await msg.attempt(() => run<Module>("bible.set_licence", { module: m.id, ...p }));
    if (r) done(r);
  }, { kind: "module", id: m.id });
  const box = h("div", { class: "card" }, chooser.el, aiRule,
    h("p", { class: "hint" }, termsText(m.licence)),
    h("div", { class: "row" },
      button("Save licence", async () => {
        const r = await msg.attempt(() => run<Module>("bible.set_licence", { module: m.id, ...bibleLicenceParams(chooser.value(), "type") }));
        if (r) done(r);
      }, { class: "primary" }),
      button("Cancel", () => done(null))),
    msg.el);
  setTimeout(() => box.querySelector<HTMLInputElement>("input:checked")?.focus());
  return box;
}
