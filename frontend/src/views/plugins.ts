// Settings → Plugins, the manager: one switch at the top that turns everything off and back on as it was; the ways to
// Find new plugins (the store) and Other apps, each on its own page; a search box; and every plugin and theme on this
// device, those the person installed and then those that come with Glossa (a removed one can be added back with no
// download). A row is the name, what it does and its switch, and opens the plugin's own page (pluginpage.ts).
// Install from file is last.

import { Message, pick, run } from "../api";
import { named, switchInput, tip, toggleSwitch } from "../controls";
import { badge, button, clear, h } from "../dom";
import { icon } from "../icons";
import { inPhoneApp } from "../phone";
import { filterBy, matchesText, pageId, shortAbout, splitInstalled, worksOnPhone } from "../pluginlist";
import { Info, PluginList, askStoreFor, forgetUpdate, updateFor } from "../pluginstate";
import { conflictCards, connectionNames, settleConflict } from "../syncaction";
import { applyInstalledThemes } from "../themes";
import { flash } from "../listpicker";
import type { SyncConflict } from "../pluginwords";
import { browseView } from "./pluginbrowse";
import { FROM_ASSISTANT, fromStore, installFromPath } from "./plugininstall";
import { PluginHost, removePlugin } from "./pluginpage";

export { FROM_ASSISTANT, installFromPath };

export interface ManagerHost extends PluginHost {
  // listed gives Settings the installed plugins, so each one that has settings gets its page in the list.
  listed(installed: Info[]): void;
}

export function pluginsSection(host: ManagerHost): { el: HTMLElement; show: () => void; focus: () => void } {
  const msg = new Message();
  const attention = h("div", { class: "plugin-attention" });
  const master = h("div", { class: "settings-card plugin-master", "data-plugin-master": "1" });
  const own = h("div", { class: "plugin-list", "data-plugin-group": "installed" });
  const included = h("div", { class: "plugin-list", "data-plugin-group": "included" });
  const search = h("input", { type: "search", class: "plugin-search", placeholder: "Search installed plugins and themes", "aria-label": "Search installed plugins and themes", autocomplete: "off", "data-plugin-search": "1" }) as HTMLInputElement;

  const [fileMark, fileLine] = tip("Pick a folder or .zip file. You see what it asks for before it is installed.", "Install from file");
  const installedView = h("div", { class: "plugin-installed", "data-plugin-view": "installed" },
    master, attention,
    h("div", { class: "settings-card row-list" },
      more("Find new plugins", "plugins-browse", { "data-plugin": "browse" }),
      more("Other apps", "apps", { "data-plugin": "apps" })),
    search, own, included,
    h("div", { class: "plugin-files" },
      named(h("h3", {}, "Install from file"), fileMark), fileLine,
      h("div", { class: "row wrap" },
        button("Choose a folder…", () => void fromFile("folder"), { "data-plugin": "install-folder" }),
        button("Choose a .zip file…", () => void fromFile("file"), { "data-plugin": "install-zip" }))));
  const el = h("div", { class: "plugins" }, msg.el, installedView);

  const byline = (author: string) => h("p", { class: "hint" }, `By ${author}`);

  // more is a row that leads to another page.
  function more(label: string, page: string, attrs: Record<string, unknown>): HTMLElement {
    return h("button", { type: "button", class: "plugin-row plugin-more", onclick: () => host.open(page), ...attrs }, h("span", { class: "plugin-text" }, label), icon("next"));
  }

  const worksHere = (p: { id: string }) => !inPhoneApp() || worksOnPhone(p.id);
  let list: PluginList = { installed: [], included: [], all_off: false };
  search.addEventListener("input", () => draw());

  async function show() {
    try {
      list = await run<PluginList>("plugin.list");
    } catch (e) {
      return msg.error(e);
    }
    host.listed(list.installed);
    draw();
    await conflicts();
  }

  function draw() {
    const q = search.value;
    drawMaster();
    const groups = splitInstalled(filterBy(list.installed.filter((p) => p.enabled || worksHere(p)), q));
    const none = !groups.own.length && !groups.included.length;
    const box = (title: string, rows: HTMLElement[]) => rows.length ? [h("h3", {}, title), h("div", { class: "settings-card row-list" }, rows)] : [];
    const gone = list.included.filter((p) => worksHere(p) && matchesText(`${p.name} ${p.description ?? ""}`, q)).map((p) =>
      h("section", { class: "plugin-row", "data-included": p.id, "aria-label": p.name },
        text(p.name, shortAbout(p, true), [badge("Removed", "")]),
        byline(p.author),
        button("Add back", async () => { await attempt(() => run("plugin.add_back", { id: p.id })); void show(); }, { "aria-label": `Add back ${p.name}` })));
    clear(own, box("Installed", groups.own.map(row)), !none ? null
      : q.trim() ? [h("p", { class: "hint", "data-plugin": "none" }, "Nothing installed matches."),
        h("div", { class: "row wrap" }, button(`Search the store for "${q.trim()}"`, () => { askStoreFor(q); host.open("plugins-browse"); }, { "data-plugin": "store-search" }))]
      : h("p", { class: "hint", "data-plugin": "none" }, "Nothing is installed yet."));
    clear(included, box("Included with OpenGlossa", [...groups.included.map(row), ...gone]));
  }

  // text is a row's name, with a badge only for what needs attention or is not a plain plugin, over what it does.
  function text(name: string, about: string | undefined, badges: (HTMLElement | null)[], id?: string): HTMLElement {
    return h("div", { class: "plugin-text" }, h("div", { class: "plugin-name" }, h("h4", {}, name), badges),
      about ? h("p", { class: "hint", id }, about) : null);
  }

  function drawMaster() {
    clear(master, toggleSwitch({
      label: "Use plugins and themes", checked: !list.all_off,
      hint: "Turn this off to stop them all, for example to find out which one is causing a problem. Your choices are kept.",
      onChange: async (on) => {
        await attempt(() => run("plugin.all_off", { off: !on }));
        await applyInstalledThemes();
        void show();
      },
    }), list.all_off ? h("p", { class: "msg warn", "data-plugin-paused": "1" }, "Plugins and themes are off. Syncing through a plugin is paused.") : null);
  }

  function row(p: Info): HTMLElement {
    const stopped = p.status === "stopped";
    const hasPage = (!!p.card || !!p.commands?.length) && p.kind !== "theme";
    const newer = updateFor(p.id);
    const sw = switchInput(p.enabled, async (on) => {
      await attempt(() => run(on ? "plugin.enable" : "plugin.disable", { id: p.id }));
      await applyInstalledThemes();
      void show();
    }, { "aria-label": p.kind === "theme" ? `Offer ${p.name} in Appearance` : `Use ${p.name}`, "data-plugin-switch": p.id });
    const about = `plugin-about-${p.id}`;
    const words = text(p.name, shortAbout(p), [p.kind === "theme" ? badge("Theme", "") : null, p.not_reviewed ? badge("Not reviewed", "warn") : null,
      newer ? badge("Update available", "warn") : null, stopped ? badge(p.status_text ?? "Stopped", "bad") : null], about);
    const actions = [
      newer ? button("Update", async (e) => {
        const b = e.currentTarget as HTMLButtonElement;
        b.disabled = true;
        const done = await fromStore(newer, msg);
        b.disabled = false;
        if (done) { forgetUpdate(p.id); void show(); }
      }, { "data-plugin-update": p.id, "aria-label": `Update ${p.name}` }) : null,
      hasPage ? null : button("Remove", async () => { if (await removePlugin(p, msg)) void show(); }, { class: "danger", "data-plugin-remove": p.id, "aria-label": `Remove ${p.name}` }),
    ].filter((b) => b !== null);
    words.append(byline(p.author));
    if (actions.length) words.append(h("div", { class: "row wrap plugin-row-links" }, actions));
    // The link covers the whole row; the switch and the buttons sit over it.
    return h("section", { class: `plugin-row${list.all_off ? " paused" : ""}`, "data-plugin-row": p.id, "aria-label": p.name },
      hasPage ? h("a", { class: "plugin-open", href: `#settings/${pageId(p.id)}`, "data-plugin-options": p.id, "aria-label": `Options for ${p.name}`, "aria-describedby": p.description ? about : undefined,
        onclick: (e: Event) => { e.preventDefault(); host.open(pageId(p.id)); } }) : null,
      words, h("div", { class: "plugin-row-switch" }, sw), hasPage ? icon("next") : null);
  }

  async function attempt<T>(fn: () => Promise<T>): Promise<T | null> {
    try {
      msg.info("");
      return await fn();
    } catch (e) {
      msg.error(e);
      return null;
    }
  }

  // The one list of conflicts: items that changed on both sides, or whose page is gone.
  async function conflicts() {
    const out = await run<{ conflicts: SyncConflict[] }>("connect.sync.conflicts").catch(() => ({ conflicts: [] as SyncConflict[] }));
    clear(attention);
    if (!out.conflicts.length) return;
    const names = await connectionNames();
    attention.append(conflictCards(out.conflicts, names, (c, choice) => void settle(c, choice)));
  }

  async function settle(c: SyncConflict, choice: string) {
    if (await attempt(() => settleConflict(c, choice))) {
      flash("Settled.");
      await conflicts();
    }
  }

  // Install from file: choose it, then check, show what it asks for, ask once.
  async function fromFile(kind: "file" | "folder") {
    let path = "";
    try {
      path = await pick(kind, kind === "folder" ? "Choose a plugin folder" : "Choose a plugin .zip file");
    } catch (e) {
      return msg.error(e);
    }
    if (!path) return;
    if (await installFromPath(path, msg)) void show();
  }

  return { el, show: () => void show(), focus: () => el.querySelector<HTMLElement>("button:not(.tip)")?.focus() };
}

// The Find new plugins page: the store’s list, asked for only when the page is opened.
export function browsePageSection(host: ManagerHost): { el: HTMLElement; show: () => void; focus: () => void } {
  const msg = new Message();
  const browse = browseView(msg, { changed: () => host.changed() });
  const el = h("div", { class: "plugins" }, msg.el, browse.el);
  return { el, show: () => void browse.open(), focus: () => el.querySelector<HTMLElement>("input, button")?.focus() };
}
