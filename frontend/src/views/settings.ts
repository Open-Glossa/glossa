// Settings: one list of pages down the left side (settingsnav.ts). Some rows open a page of their own, such as
// Export or Commands, which leads back. Pages are addressed as #settings/<page>, so Help and the sidebar can link
// straight to one; the address of a page that was merged into another opens that one at the right section.

import { inPhoneApp, inWebApp, onPhone } from "../phone";
import { ask } from "../ask";
import { Message, RunError, onEvent, run } from "../api";
import { AssistantConfig, CLIInfo, CLIStatus, LOCAL_CHOICES, ONLINE_CHOICES, SUBSCRIPTIONS, providerLine, subscriptionView } from "../assistantwords";
import { goRow, segmented, settingRow, tick, toggleSwitch } from "../controls";
import { badge, button, clear, field, h } from "../dom";
import { icon, nibMark } from "../icons";
import { openLogFolder, reportProblem } from "../problems";
import { railControls } from "../shell/rail";
import { APP_THEMES, DARK_COLOURS, ToolId, moveTool, showTool, toolLabel } from "../shellwords";
import { prefs, setPrefs } from "../state";
import { NAV, parentOf, target } from "../settingsnav";
import { commandsView } from "./commands";
import { citationsSection } from "./citations";
import { pageId, worksOnPhone } from "../pluginlist";
import { formatTime } from "../helpers";
import { Info, PluginList } from "../pluginstate";
import { ManagerHost, browsePageSection, pluginsSection } from "./plugins";
import { backToPlugins, pluginPage } from "./pluginpage";
import { applyInstalledThemes, chooseTheme, chosenThemeId } from "../themes";
import { backupsSection, exportSection, importSection } from "./data";
import { locationSection } from "./location";
import { logosSection } from "./logos";
import { readingControls } from "./reader";
import { speechSettings } from "./speechsettings";
import { setSpell, spellOn } from "../spellcheck";
import { storageSection } from "./storage";
import { syncSection } from "./sync";
import { ApiStatus, AppInfo, PRIVACY_NOTE, SWITCH_HINT, SWITCH_LABEL, levelWords } from "../localapiwords";
import { refreshUpdates, restartToUpdate } from "../updates";
import { CHANNELS, Channel, NO_KEY_LINE, UpdateInfo, channelHint, lastCheckedText, lastErrorText, updateAction, versionLine } from "../updatewords";

interface KeyStatus {
  key_set: boolean;
  valid?: boolean;
  message?: string;
  cached_items?: number;
  commercial_allowed?: boolean;
}

interface PageView { el: HTMLElement; show?: () => void; focus?: () => void }
interface Page { id: string; make: (host: ManagerHost) => PageView }

const PAGES: Page[] = [
  { id: "appearance", make: appearancePage },
  { id: "reading", make: readingPage },
  { id: "books", make: booksPage },
  { id: "online", make: apiBiblePage },
  { id: "library", make: libraryPage },
  { id: "storage", make: storagePage },
  { id: "export", make: (host) => sectionPage(host, "library", "Export", "Markdown and JSON, in open formats that other apps can read.", exportSection()) },
  { id: "import", make: (host) => sectionPage(host, "library", "Import", "Bring in an export made by OpenGlossa.", importSection()) },
  { id: "logos", make: (host) => sectionPage(host, "library", "Import from Logos", null, logosSection()) },
  { id: "sync", make: syncPage },
  { id: "model", make: modelPage },
  { id: "privacy", make: privacyPage },
  { id: "plugins", make: pluginsPage },
  { id: "plugins-browse", make: browsePage },
  { id: "apps", make: appsPage },
  { id: "about", make: aboutPage },
  { id: "commands", make: commandsPage },
];

const labelOf = (id: string) => NAV.find(([n]) => n === id)?.[1] ?? "Settings";

export function settingsView() {
  // Each installed plugin that has settings gets its own page, reached from Plugins.
  let pluginPages: Page[] = [];
  const allPages = () => [...PAGES, ...pluginPages];
  const made = new Map<string, PageView>();
  const links = new Map<string, HTMLAnchorElement>();
  const body = h("div", { class: "settings-page" });
  let current = "appearance";
  // Pages for things a web page cannot do: there is no folder to sync and no model it may call.
  // The screen check (e2e/screens.mjs) asks for every page, so that none goes unlooked at.
  const hidden = (id: string) => inWebApp() && !("__everyScreen" in window) && ["sync", "model"].includes(id);
  const listed = NAV.filter(([id]) => !hidden(id));

  const select = h("select", { class: "settings-select", "aria-label": "Settings page" },
    listed.map(([id, label]) => h("option", { value: id }, label))) as HTMLSelectElement;
  select.addEventListener("change", () => open(select.value, true));
  const nav = h("nav", { class: "settings-nav", "aria-label": "Settings pages" }, h("ul", { class: "plain" }, listed.map(([id, label]) => {
    const a = h("a", { href: `#settings/${id}` }, label);
    a.addEventListener("click", (e) => {
      e.preventDefault();
      open(id, true);
    });
    links.set(id, a);
    return h("li", {}, a);
  })));

  const host: ManagerHost = {
    changed: () => void refreshPlugins(),
    open: (page) => open(page, true),
    listed: (installed) => setPluginPages(installed),
  };

  function setPluginPages(installed: Info[]) {
    const next: Page[] = installed.filter((p) => (p.card || p.commands?.length) && p.kind !== "theme")
      .map((p) => ({ id: pageId(p.id), make: () => pluginPage(p.id, host) }));
    if (next.map((p) => p.id).join("|") === pluginPages.map((p) => p.id).join("|")) return;
    pluginPages = next;
    for (const [id, pg] of made) if (id.startsWith("plugin-") && !next.some((p) => p.id === id)) { pg.el.remove(); made.delete(id); }
  }

  async function refreshPlugins() {
    try {
      setPluginPages((await run<PluginList>("plugin.list")).installed);
    } catch { /* the pages are drawn again at the next visit */ }
  }

  // On a phone Settings is the list of pages, then one page with the way back (phone.css shows one of the two).
  // A page reached from another goes back to that one.
  const up = () => (parentOf(current) === current ? null : parentOf(current));
  const backTo = h("span", {}, "Settings");
  const toList = h("button", { type: "button", class: "phone-only settings-back", onclick: () => { const to = up(); if (to) open(to, true); else list(); } }, icon("prev"), backTo);
  const el = h("div", { class: "view settings" }, toList, h("h1", {}, "Settings"), select, h("div", { class: "settings-body" }, nav, body));
  function list() {
    el.dataset.at = "list";
    history.replaceState(null, "", "#settings");
    el.closest("main")?.scrollTo(0, 0);
  }

  function open(address: string, focus = false) {
    const to = target(address);
    const p = allPages().find((x) => x.id === to.page) ?? PAGES[0];
    const moved = current !== p.id;
    current = p.id;
    backTo.textContent = up() ? labelOf(up()!) : "Settings";
    if (moved || el.dataset.at === "list") el.closest("main")?.scrollTo(0, 0);
    el.dataset.at = "page";
    let page = made.get(p.id);
    if (!page) {
      page = p.make(host);
      made.set(p.id, page);
      body.append(page.el);
    }
    for (const [pid, pg] of made) pg.el.hidden = pid !== p.id;
    for (const [lid, a] of links) {
      if (lid === parentOf(p.id)) a.setAttribute("aria-current", "page");
      else a.removeAttribute("aria-current");
    }
    select.value = parentOf(p.id);
    history.replaceState(null, "", `#settings/${p.id}`);
    page.show?.();
    if (focus) (page.focus ? page.focus() : page.el.querySelector<HTMLElement>("h2")?.focus());
    if (to.section) page.el.querySelector(`[data-section="${to.section}"]`)?.scrollIntoView({ block: "start" });
  }

  return {
    el,
    show: () => {
      const asked = /^#settings\/([\w-]+)/.exec(location.hash)?.[1];
      if (onPhone() && !asked) { list(); void refreshPlugins(); return; }
      const go = () => open(asked && allPages().some((p) => p.id === target(asked).page) ? asked : current);
      // A plugin's page is only known once the list of plugins is read.
      if (asked?.startsWith("plugin-") && !allPages().some((p) => p.id === asked)) void refreshPlugins().then(go);
      else { go(); void refreshPlugins(); }
    },
    focus: () => links.get(parentOf(current))?.focus(),
  };
}

function pluginsPage(host: ManagerHost): PageView {
  const sec = pluginsSection(host);
  return { el: pageEl("Plugins", "Connect other apps to OpenGlossa, or change how it looks.", sec.el), show: sec.show, focus: sec.focus };
}

function browsePage(host: ManagerHost): PageView {
  const sec = browsePageSection(host);
  return { el: underPluginsEl(host, "Find new plugins", null, sec.el), show: sec.show, focus: sec.focus };
}

// underPluginsEl is a page reached from Plugins, with the way back above its title as on a plugin's own page.
function underPluginsEl(host: ManagerHost, title: string, intro: string | null, ...children: (Node | null)[]): HTMLElement {
  const el = pageEl(title, intro, ...children);
  el.prepend(backToPlugins(host));
  return el;
}

// backLink leads from a page reached from another back to it.
function backLink(host: ManagerHost, page: string): HTMLElement {
  return button(`‹ ${labelOf(page)}`, () => host.open(page), { class: "link plugin-back" });
}

interface Section { el: HTMLElement; show?: () => void; focus?: () => void }

// sectionPage is a page of one section, reached from a row on another page.
function sectionPage(host: ManagerHost, parent: string, title: string, intro: string | null, sec: Section): PageView {
  const el = pageEl(title, intro, sec.el);
  el.prepend(backLink(host, parent));
  return { el, show: sec.show, focus: sec.focus };
}

// part marks a section with the address that used to be its page, so that address still finds it.
function part(address: string, sec: Section): Section {
  sec.el.dataset.section = address;
  return sec;
}

function pageEl(title: string, intro: string | null, ...children: (Node | null)[]): HTMLElement {
  return h("section", { class: "settings-section" },
    h("h2", { tabindex: "-1" }, title),
    intro ? h("p", { class: "hint settings-lead" }, intro) : null,
    children);
}

// General -----------------------------------------------------------------------------------------

function appearancePage(): PageView {
  const rail = h("div", {});
  const looks = h("div", { class: "theme-choices", role: "radiogroup", "aria-label": "Theme" });
  async function drawLooks() {
    const list = await applyInstalledThemes();
    const now = chosenThemeId() || prefs.dark;
    const row = (id: string, name: string, choose: () => void) => {
      const r = h("input", { type: "radio", name: "look", value: id, checked: id === now, "data-theme-id": id }) as HTMLInputElement;
      r.addEventListener("change", choose);
      return h("label", { class: "theme-choice" }, r, h("span", {}, ` ${name}`));
    };
    // Glossa's own two differ only in their dark colours; an installed theme goes on top of them.
    clear(looks,
      ...DARK_COLOURS.map(([id, name]) => row(id, name, () => { chooseTheme(""); setPrefs({ dark: id }); })),
      ...list.map((t) => row(t.id, t.name, () => { setPrefs({ dark: "navy" }); chooseTheme(t.id); })),
      h("a", { class: "theme-more", href: "#settings/plugins" }, "Add more themes", icon("next")));
  }
  const theme = segmented({ label: "Light or dark", value: prefs.theme, options: APP_THEMES, onChange: (v) => setPrefs({ theme: v }) });
  const el = pageEl("Appearance", null,
    h("h3", {}, "Theme"),
    h("div", { class: "settings-card", "data-appearance": "themes" },
      settingRow("Light or dark", undefined, theme), looks),
    h("h3", { class: "wide-only" }, "Rail"),
    h("div", { class: "settings-card wide-only" }, rail));
  return {
    el,
    show: () => {
      void drawLooks();
      clear(rail, railControls());
    },
  };
}

function readingPage(): PageView {
  const text = h("div", {});
  const tools = part("sidebar", studyToolsSection());
  const writing = h("div", { class: "settings-part", "data-section": "writing" },
    h("h3", {}, "Writing"),
    h("div", { class: "settings-card" }, toggleSwitch({
      label: "Check spelling", checked: spellOn(),
      hint: "Underline misspelt words in what you write, using your computer's dictionary. Nothing is sent.",
      onChange: (on) => setSpell(on),
    })));
  const el = pageEl("Reading", "How text looks and sounds, and what sits beside it.",
    h("h3", {}, "Text"), h("div", { class: "settings-card" }, text), writing, tools.el);
  return {
    el,
    show: () => {
      clear(text, readingControls(), toggleSwitch({
        label: "Show tagged words", checked: prefs.reading.taggedWords,
        hint: "Underline words that carry Strong's numbers and reach them with the keyboard. A click looks one up either way.",
        onChange: (taggedWords) => setPrefs({ reading: { ...prefs.reading, taggedWords } }),
      }), speechSettings());
      tools.show?.();
    },
  };
}

function studyToolsSection(): Section {
  const list = h("ol", { class: "tool-order settings-card" });
  const toggle = button("", () => setPrefs({ sidebar: { ...prefs.sidebar, open: !prefs.sidebar.open } }));
  const el = h("div", { class: "settings-part" },
    h("h3", {}, "Study tools"), h("p", { class: "hint" }, "Choose which study tools show, and their order."), list,
    h("div", { class: "row wrap" }, toggle));

  function render(focus?: { id: ToolId; which: "up" | "down" | "box" }) {
    toggle.textContent = prefs.sidebar.open ? "Hide study tools now" : "Show study tools now";
    const tools = prefs.sidebar.tools;
    clear(list, tools.map((t, i) => {
      const box = tick({ label: toolLabel(t.id), checked: t.shown, attrs: { "data-tool": t.id },
        onChange: (on) => {
          setPrefs({ sidebar: { ...prefs.sidebar, tools: showTool(prefs.sidebar.tools, t.id, on) } });
          render({ id: t.id, which: "box" });
        } });
      box.classList.add("grow");
      const move = (by: -1 | 1) => {
        setPrefs({ sidebar: { ...prefs.sidebar, tools: moveTool(prefs.sidebar.tools, t.id, by) } });
        render({ id: t.id, which: by < 0 ? "up" : "down" });
      };
      const arrow = (which: "up" | "down", by: -1 | 1, disabled: boolean) =>
        h("button", {
          type: "button", class: "icon-btn", "aria-label": `Move ${toolLabel(t.id)} ${which}`, title: `Move ${which}`, disabled,
          "data-tool": t.id, "data-which": which, onclick: () => move(by),
        }, icon(which));
      return h("li", { class: `tool-row${t.shown ? "" : " off"}` }, box,
        arrow("up", -1, i === 0), arrow("down", 1, i === tools.length - 1));
    }));
    if (focus) {
      const sel = focus.which === "box" ? `input[data-tool="${focus.id}"]` : `button[data-tool="${focus.id}"][data-which="${focus.which}"]`;
      let target = list.querySelector<HTMLElement>(sel);
      // At the top or bottom the button is disabled; keep the keyboard on the other one.
      if (target && (target as HTMLButtonElement).disabled) target = list.querySelector<HTMLElement>(`button[data-tool="${focus.id}"]:not([disabled])`);
      target?.focus();
    }
  }
  return { el, show: () => render() };
}

function apiBiblePage(host: ManagerHost): PageView {
  const msg = new Message();
  const status = h("div", { "aria-live": "polite", class: "key-status" });
  const key = h("input", { type: "password", autocomplete: "off", spellcheck: "false", placeholder: "Paste your key" });

  const save = h("button", { type: "submit", class: "primary" }, "Save key");
  const form = h("form", { "aria-label": "API.Bible key" },
    h("div", { class: "settings-card" },
      settingRow("API.Bible key", "Read Bibles online with your own free key. It is kept in your system keychain and never shown again. Reading sends only the passage you ask for.", status),
      settingRow("New key", undefined, h("div", { class: "row wrap" }, key, save)),
      settingRow("Check or remove", "Checking asks API.Bible whether the key works. Removing also deletes the text saved from it.",
        h("div", { class: "row wrap" },
          button("Check key works", () => check(true)),
          button("Remove key", async () => {
            if (!(await ask("Remove the API.Bible key?", `The key and the text saved from it are removed from this ${onPhone() ? "device" : "computer"}. You will need to paste the key again to read Bibles online.`, "Remove"))) return;
            if (await msg.attempt(() => run("apibible.clear_key"))) {
              msg.ok("Key removed.");
              check(false);
            }
          }, { class: "danger" })))),
    msg.el);
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    const k = key.value.trim();
    key.value = "";
    if (!k) return msg.info("Paste a key first.");
    if (await msg.attempt(() => run("apibible.set_key", { key: k }))) {
      msg.ok("Key saved to the keychain.");
      check(true);
    }
  });

  async function check(verify: boolean) {
    const s = await msg.attempt(() => run<KeyStatus>("apibible.status", verify ? { verify: true } : {}));
    if (!s) return;
    clear(status, h("p", {},
      s.key_set ? badge("Key set", "ok") : badge("No key", "warn"), " ",
      verify && s.key_set ? (s.valid ? badge("Works", "ok") : badge("Not accepted", "bad")) : null, " ",
      s.message && s.key_set ? h("span", { class: "hint" }, s.message) : null,
      s.cached_items ? h("span", { class: "hint" }, ` ${s.cached_items} passages cached.`) : null));
  }

  const el = pageEl("Bibles online", "Read more translations from API.Bible with your own free key.", form);
  el.prepend(backLink(host, "books"));
  return { el, show: () => check(false), focus: () => key.focus() };
}

// Free books: the Bible catalogues and the two free-book libraries. Each is off until turned on, and each says what it sends.
// The status commands read local settings only; turning one on is what asks the service for its list.
function freeBooksSection(): Section {
  const msg = new Message();
  const card = h("div", { class: "settings-card" });
  const el = h("div", { class: "settings-part" },
    h("h3", {}, "Free books"), h("p", { class: "hint" }, "Each one is off until you turn it on. Nothing about you or your library is sent."),
    card, msg.el);

  async function show() {
    const [cat, ccel, gut] = await Promise.all([
      run<{ enabled: boolean }>("bible.sources").catch(() => null),
      run<{ enabled: boolean; works: number }>("ccel.settings").catch(() => null),
      run<{ enabled: boolean; works: number }>("gutenberg.settings").catch(() => null),
    ]);
    const switchFor = (label: string, hint: string, on: boolean | undefined, set: (on: boolean) => Promise<void>) => toggleSwitch({
      label, checked: !!on, hint,
      onChange: async (v) => { await set(v); void show(); },
    });
    clear(card,
      switchFor("Bible catalogues", `Free Bibles${inWebApp() ? "" : " from CrossWire, eBible.org and others"}. Find them in Library → Get Bibles.`, cat?.enabled, async (on) => {
        if ((await msg.attempt(() => run("bible.sources", { enable: on }))) === undefined || !on) return;
        await msg.attempt(() => run("bible.sources", { refresh: true }));
      }),
      // Neither site lets a web page read from it.
      ...(inWebApp() ? [] : [switchFor("Christian Classics Ethereal Library (ccel.org)", "Asks ccel.org for its book list, and for the books you choose.", ccel?.enabled, async (on) => {
        if ((await msg.attempt(() => run("ccel.settings", { enable: on }))) === undefined || !on) return;
        // Turning it on fetches CCEL's list of books once; the cache is kept for a week.
        await msg.attempt(() => run("ccel.refresh"));
      }),
      switchFor("Project Gutenberg (gutenberg.org)", "Asks gutenberg.org for its catalogue, and for the books you choose.", gut?.enabled, async (on) => {
        if ((await msg.attempt(() => run("gutenberg.settings", { enable: on }))) === undefined || !on) return;
        await msg.attempt(() => run("gutenberg.refresh"));
      })]));
  }
  return { el, show };
}

// shortSends is the first part of a plugin's "what it sends" sentence: up to the first colon, semicolon or bracket.
function shortSends(full: string): string {
  const cut = full.search(/[:;(]|\. /);
  const first = (cut > 0 ? full.slice(0, cut) : full).trim().replace(/[,.]$/, "");
  return first.length < full.length ? first + "." : full;
}

// A change link inside the Privacy overview: it opens the page where the feature is set.
function changeLink(host: ManagerHost, page: string, what: string): HTMLElement {
  return h("a", { href: `#settings/${page}`, class: "privacy-change", "aria-label": `Change ${what}`, onclick: (e: Event) => { e.preventDefault(); host.open(page); } }, "Change");
}

interface AiAccess { allow_changes: boolean; keep_writing_private: boolean }

// What AI apps set up with OpenGlossa's MCP server may do (ADR 0036). They do not ask to connect, so these
// hold for all of them. The web version and the phone app have no MCP server.
function aiAppsSection(): { el: HTMLElement | null; show: () => Promise<void> } {
  if (inWebApp() || inPhoneApp()) return { el: null, show: async () => {} };
  const msg = new Message();
  const card = h("div", { class: "settings-card" });
  async function desktop(connect: boolean) {
    if (connect && !(await ask("Connect Claude Desktop?", "Claude will be able to read your library when you ask it to, and what it reads goes to Anthropic. The two switches here still apply.", "Connect", false))) return;
    if ((await msg.attempt(() => run(connect ? "mcp.desktop.connect" : "mcp.desktop.disconnect"))) !== undefined) {
      msg.ok(connect ? "Connected. Quit Claude Desktop and open it again." : "Disconnected. It applies when Claude Desktop next opens.");
    }
    await show();
  }
  async function set(params: Partial<AiAccess>) {
    if ((await msg.attempt(() => run("mcp.settings", params))) !== undefined) msg.ok("Saved. It applies from an AI app’s next request.");
    await show();
  }
  async function show() {
    const a = await msg.attempt(() => run<AiAccess>("mcp.settings"));
    if (!a) return;
    const d = await run<{ found: boolean; connected: boolean }>("mcp.desktop.status").catch(() => null);
    clear(card,
      d ? settingRow("Claude Desktop", d.connected ? "Set up to use this library." : d.found ? "Add OpenGlossa to it, with no files to edit." : "Not found on this computer.",
        !d.found ? h("span", { class: "setting-value" }, "") : d.connected
          ? button("Disconnect", () => void desktop(false))
          : button("Connect to Claude Desktop", () => void desktop(true))) : null,
      toggleSwitch({ label: "Let AI apps make changes", checked: a.allow_changes, hint: "Off, apps such as Claude Desktop can read your library but not change it. Notes and sermons they write are labelled “Written with AI”.", onChange: (on) => void set({ allow_changes: on }) }),
      toggleSwitch({ label: "Keep notes and sermons private", checked: a.keep_writing_private, hint: "AI apps can use your Bibles and books, but cannot read or change your notes, sermons, lessons or studies.", onChange: (on) => void set({ keep_writing_private: on }) }));
  }
  return { el: h("div", {}, h("h3", {}, "AI apps"), card, msg.el), show };
}

// Privacy is an overview: one row for each feature that can use the network, with where to change it. The status
// commands read local settings only; none uses the network. The full explanations are in docs/privacy.md.
function privacyPage(host: ManagerHost): PageView {
  const card = h("div", { class: "settings-card privacy-list" });
  const el = pageEl("Privacy",
    "OpenGlossa sends nothing about you: no tracking and no usage statistics. Only these features use the internet, and each can be turned off.",
    card);
  const aiApps = aiAppsSection();
  if (aiApps.el) el.append(aiApps.el);

  async function show() {
    void aiApps.show();
    const [key, cat, ai, ccel, gut, plugins, styles, upd, api, meaning] = await Promise.all([
      run<KeyStatus>("apibible.status").catch(() => null),
      run<{ enabled: boolean }>("bible.sources").catch(() => null),
      run<AssistantConfig>("assistant.config.get").catch(() => null),
      run<{ enabled: boolean }>("ccel.settings").catch(() => null),
      run<{ enabled: boolean }>("gutenberg.settings").catch(() => null),
      run<{ installed: { id: string; name: string; kind: string; enabled: boolean; sends?: string; card?: unknown; commands?: unknown[] }[] }>("plugin.list").then((r) => r.installed.filter((p) => p.kind === "connection" || p.kind === "sync")).catch(() => []),
      run<{ enabled: boolean }>("cite.styles.online").catch(() => null),
      run<{ enabled: boolean }>("update.settings.get").catch(() => null),
      run<ApiStatus>("localapi.settings").catch(() => null),
      run<MeaningLevel>("meaning.level").catch(() => null),
    ]);
    const aiOn = !!ai && ai.provider !== "off";
    const state = (on: boolean | undefined, label = "On") => (on ? badge(label, "ok") : badge("Off"));
    const row = (name: string, note: string, st: HTMLElement, page: string) =>
      settingRow(name, note, h("div", { class: "row" }, st, changeLink(host, page, name)), undefined, true);
    // A plugin's own sentence about what it sends can run long. The row shows its first part on one line, and the whole
    // sentence opens under it, so nothing about what is sent or where is lost.
    const sendsRow = (name: string, full: string, st: HTMLElement, page: string) => {
      const short = shortSends(full);
      const r = row(name, short, st, page);
      if (short === full) return r;
      const hint = r.querySelector<HTMLElement>(".hint")!;
      const d = h("details", { class: "privacy-more" }, h("summary", { class: "hint", id: hint.id, title: "Show all of it" }, short), h("p", { class: "hint" }, full));
      hint.replaceWith(d);
      return r;
    };
    clear(card,
      row("Bible catalogues", "Lists of Bibles to download, and the downloads you choose.", state(cat?.enabled), "freebooks"),
      inWebApp() ? null : row("Christian Classics Ethereal Library", "Asks ccel.org for its book list, and for the books you choose.", state(ccel?.enabled), "freebooks"),
      inWebApp() ? null : row("Project Gutenberg", "Asks gutenberg.org for its catalogue, and for the books you choose.", state(gut?.enabled), "freebooks"),
      inWebApp() ? null : row("Bibles online", "Reads Bibles from API.Bible with your own key.", state(key?.key_set), "online"),
      upd ? row("Updates", "Looks at GitHub’s releases page once a day. Nothing else is sent.", state(upd.enabled), "updates") : null,
      meaning ? row("Search by meaning", "Downloads a small model once from OpenGlossa’s releases on GitHub. Your searches stay here.", state(meaning.level !== "off"), "search") : null,
      row("Citation styles", "Downloads styles from the Citation Style Language project. Your searches stay here.", state(styles?.enabled), "citations"),
      ...plugins.filter((p) => !inPhoneApp() || worksOnPhone(p.id)).map((p) => sendsRow(p.name, p.sends || "Open its page to see what it asks for.", state(p.enabled), p.card || p.commands?.length ? pageId(p.id) : "plugins")),
      api && !inWebApp() ? row(`Other apps on this ${onPhone() ? "device" : "computer"}`, onPhone() ? PRIVACY_NOTE.replace("this computer", "this device") : PRIVACY_NOTE, state(api.enabled), "apps") : null,
      inWebApp() ? null : row("Assistant", !aiOn ? "Nothing is sent." : `${providerLine(ai!)}. The chat shows what is sent first.`,
        badge(!aiOn ? "Off" : ai!.local ? (onPhone() ? "On this device" : "On this computer") : "On", aiOn ? "ok" : ""), "model"));
  }
  return { el, show };
}

interface MeaningLevel { level: "off" | "quick" | "better"; available: string[]; bytes: number }

const LEVEL_HINTS: Record<string, string> = {
  off: "Search follows the links already in your library: the meanings of the original words, cross-references, and notes and books on the verses it finds.",
  quick: "Also finds verses and notes that say the same thing in other words, with a small model that runs on this computer.",
  better: "Also checks the best matches again with a second, sharper model, so the closest come first. Searches take a moment longer.",
};
const LEVEL_NAMES: Record<string, string> = { off: "Off", quick: "Standard", better: "Thorough" };

// Search: how far search reaches past your own words (ADR 0030). Quick downloads its model once from
// Glossa's releases on GitHub and checks it; Off deletes it. Searches never leave this computer.
// The commands call the levels quick and better; people see Standard and Thorough.
function searchSection(): Section {
  const msg = new Message();
  const body = h("div", {});
  const el = h("div", { class: "settings-part" }, h("h3", {}, "Search"), body, msg.el);

  async function set(level: string, size: number) {
    if (size) msg.info(`Downloading the model (${Math.round(size / 1e6)} MB)…`);
    if ((await msg.attempt(() => run("meaning.set_level", { level }))) === undefined) return void show(true);
    msg.ok(level === "off" ? "Search by meaning is off, and its models are deleted." : `Search by meaning is set to ${LEVEL_NAMES[level]}.`);
    void show(true);
  }
  async function show(keep = false) {
    if (!keep) msg.clear();
    const info = await msg.attempt(() => run<MeaningLevel>("meaning.level"));
    if (!info) return;
    const size = info.bytes;
    // The next level up shows what it downloads.
    const next = info.available[info.available.indexOf(info.level) + 1];
    const options = info.available.map((v): [string, string] => [v, v === next && size ? `${LEVEL_NAMES[v]} (${Math.round(size / 1e6)} MB)` : LEVEL_NAMES[v]]);
    clear(body, h("div", { class: "settings-card" },
      settingRow("Search by meaning", LEVEL_HINTS[info.level],
        segmented<string>({ label: "Search by meaning", options, value: info.level, onChange: (v) => void set(v, v === next ? size : 0) }))));
  }
  return { el, show: () => void show() };
}

// Updates: on unless turned off (ADR 0016). The check is one HTTPS GET of the release's latest.json on
// GitHub (the Preview channel also reads the release list); a download is signed and checked before it
// runs (docs/privacy.md).
function updatesSection(): Section {
  const msg = new Message();
  const body = h("div", {});
  const el = h("div", { class: "settings-part" }, h("h3", {}, "Updates"), body, msg.el);

  async function setOn(on: boolean) {
    if ((await msg.attempt(() => run("update.settings.set", { enabled: on }))) === undefined) return;
    await refreshUpdates();
    void show();
  }
  async function setChannel(channel: Channel) {
    if ((await msg.attempt(() => run("update.settings.set", { channel }))) === undefined) return;
    // The new channel may offer something else: look at once, so the page and the notice say what is true now.
    const info = await refreshUpdates();
    if (info?.enabled) await checkNow(true);
    else void show();
  }
  async function checkNow(quiet = false) {
    const r = await msg.attempt(() => run<{ newer: boolean; latest?: string; message?: string }>("update.check"));
    if (r) {
      if (r.message) msg.info(r.message);
      else if (r.newer) msg.ok(`Version ${r.latest} is available.`);
      else if (!quiet || r.latest) msg.ok("You have the newest version.");
    }
    await refreshUpdates();
    void show(true);
  }
  async function show(keep = false) {
    if (!keep) msg.clear();
    // The Microsoft Store build, the phone's store build and the web version have no updater.
    const info = await run<UpdateInfo>("update.settings.get").catch(() => null);
    el.hidden = !info;
    if (!info) return;
    const newer = !!info.enabled && !!info.newer;
    const noKey = !info.key_set && !info.manual;
    const check = button("Check for updates", () => void checkNow(), { class: "check-updates" });
    check.disabled = !info.enabled;
    const checkRow = settingRow("Check now", lastCheckedText(info.last_checked) + " " + versionLine(info, newer),
      h("div", { class: "row wrap update-actions" }, check, newer ? button(updateAction(info.manual, noKey), () => void restartToUpdate(msg), { class: "primary" }) : null));
    checkRow.querySelector("small")?.classList.add("update-status");
    clear(body,
      h("div", { class: "settings-card" },
        toggleSwitch({ label: "Check for updates automatically", hint: "Looks at GitHub once a day while OpenGlossa is open.", checked: info.enabled, onChange: (on) => void setOn(on) }),
        settingRow("Channel", channelHint(info.channel), segmented<Channel>({ label: "Channel", options: CHANNELS, value: info.channel, onChange: (c) => void setChannel(c) })),
        checkRow),
      info.last_error ? h("p", { class: "hint update-error" }, lastErrorText(info.last_error)) : null,
      noKey ? h("p", { class: "hint" }, NO_KEY_LINE) : null);
  }
  return { el, show: () => void show() };
}

// Your library: where it is, its backups, the copies of its books, and what goes in and out.
function libraryPage(host: ManagerHost): PageView {
  const where = locationSection();
  const backups = backupsSection();
  const count = h("span", {});
  const copies = h("div", { class: "settings-part", "data-section": "storage" },
    h("h3", {}, "Copies of your books"),
    h("div", { class: "settings-card" },
      goRow("Books and Bibles", "Where they are, and whether there is a second copy.", () => host.open("storage"), count)));
  const moves = h("div", { class: "settings-part" },
    h("h3", {}, "Bring in or take out"),
    h("div", { class: "settings-card" },
      goRow("Export", "Markdown and JSON that other apps can read.", () => host.open("export")),
      goRow("Import an OpenGlossa export", undefined, () => host.open("import")),
      // Logos's files are on a computer.
      inPhoneApp() ? null : goRow("Import from Logos", "Your own notes, highlights and sermons.", () => host.open("logos"))));
  const el = pageEl("Your library", "Your notes, highlights, documents and settings, and the copies you keep of them.",
    where.el, backups.el, copies, moves);

  async function show() {
    where.show();
    backups.show();
    const o = await run<{ books: { kind: string }[] }>("storage.overview").catch(() => null);
    if (!o) return;
    const bibles = o.books.filter((b) => b.kind === "bible").length;
    const books = o.books.length - bibles;
    count.textContent = `${books} book${books === 1 ? "" : "s"}, ${bibles} Bible${bibles === 1 ? "" : "s"}`;
  }
  return { el, show: () => void show() };
}

function storagePage(host: ManagerHost): PageView {
  return sectionPage(host, "library", "Copies of your books", null, storageSection());
}

function syncPage(): PageView {
  const s = syncSection();
  return { el: pageEl("Sync", "Your notes, highlights and books, the same on every device.", s.el), show: s.show, focus: s.focus };
}

// Books and Bibles: where new ones come from, and how they are searched and cited.
function booksPage(host: ManagerHost): PageView {
  const free = part("freebooks", freeBooksSection());
  const search = part("search", searchSection());
  const cite = part("citations", citationsSection());
  const key = h("span", {});
  // API.Bible does not let a web page read from it.
  const online = inWebApp() ? null : h("div", { class: "settings-part" },
    h("h3", {}, "Bibles online"),
    h("div", { class: "settings-card" },
      goRow("API.Bible", "Read more translations with your own free key.", () => host.open("online"), key)));
  const el = pageEl("Books and Bibles", "Where new books and Bibles come from, and how you search and cite them.",
    free.el, online, search.el, cite.el);

  return {
    el,
    show: () => {
      free.show?.();
      search.show?.();
      cite.show?.();
      if (online) void run<KeyStatus>("apibible.status").then((s) => { key.textContent = s.key_set ? "Key set" : "No key"; }).catch(() => {});
    },
  };
}

// Assistant ---------------------------------------------------------------------------------------

// The Model page chooses the provider, keeps its key in the system keychain (shown back only as
// "Saved"), picks a model from the provider's list and tests the connection. Choosing sends
// nothing; the model list and the test reach the provider only when asked for.
function modelPage(): PageView {
  const msg = new Message();
  const current = h("strong", { class: "provider-current" });
  const chips = h("div", { class: "provider-choices settings-card", hidden: true });
  const change = button("Change", () => toggle(chips.hidden), { "aria-expanded": "false" });
  const saved = h("p", { class: "msg ok", role: "status", "aria-live": "polite" });
  const details = h("div", { class: "assistant-details settings-card" });
  let cfg: AssistantConfig | null = null;
  let tools: CLIInfo[] = []; // Claude Code and Codex, found or not
  const statuses = new Map<string, CLIStatus>(); // what each tool says about its sign-in (assistant.cli.status)
  let signingIn = ""; // the tool whose sign-in is waiting on the browser
  const subs = h("div", { class: "subscriptions", hidden: inPhoneApp() }); // they need a program on this computer

  function toggle(open: boolean) {
    chips.hidden = !open;
    change.setAttribute("aria-expanded", String(open));
    if (open) chips.querySelector<HTMLElement>("[aria-pressed=true]")?.focus();
  }

  const openLink = (url: string) => {
    const rt = (window as unknown as { runtime?: { BrowserOpenURL?: (u: string) => void } }).runtime;
    if (rt?.BrowserOpenURL) rt.BrowserOpenURL(url);
    else window.open(url, "_blank", "noopener");
  };
  const isTool = (id: string) => !!cfg?.presets.find((p) => p.id === id)?.cli;

  // Signing in with a button. The command waits for the browser, so the page shows Cancel meanwhile.
  async function signInWith(id: string, cmd: "assistant.signin.start" | "assistant.signin.end", into: Message) {
    signingIn = cmd === "assistant.signin.start" ? id : "";
    render();
    await into.attempt(() => run(cmd, { id }));
    signingIn = "";
    cfg = (await msg.attempt(() => run<AssistantConfig>("assistant.config.get"))) ?? cfg;
    if (id === "chatgpt") await loadStatus(id);
    document.dispatchEvent(new CustomEvent("glossa:assistant-changed"));
    render();
    void loadModels();
  }
  const cancelSignIn = (id: string) => button("Cancel", () => void run("assistant.signin.cancel", { id }).catch(() => undefined));
  const chip = (id: string, label: string) => {
    if (!isTool(id)) {
      return h("button", { type: "button", class: "provider-chip", "aria-pressed": "false", "data-id": id, onclick: () => void pick(id) }, label);
    }
    // A command-line tool is Ready when found on PATH; otherwise the chip is off, with a link to install it.
    const t = tools.find((x) => x.id === id);
    const ready = !!t?.found;
    return h("span", { class: "tool-choice" },
      h("button", {
        type: "button", class: "provider-chip", "aria-pressed": "false", "data-id": id, "data-state": ready ? "ready" : "missing", disabled: !ready,
        title: ready ? t!.path : `${label} was not found on this computer`, onclick: () => void pick(id),
      }, label, h("span", { class: "chip-later" }, ready ? ` · Ready${t!.version ? ` · ${t!.version}` : ""}` : tools.length ? " · Not found" : " · checking…")),
      !ready && t ? h("a", { class: "install-link", href: t.install_url, onclick: (e: Event) => { e.preventDefault(); openLink(t.install_url); } }, `Install ${label}`) : null);
  };
  const labelOf = (id: string) => cfg?.presets.find((p) => p.id === id)?.label ?? id;

  function renderChips() {
    clear(chips,
      h("h3", {}, "Online, with your own key"),
      h("div", { class: "row wrap" }, ONLINE_CHOICES.map((id) => chip(id, labelOf(id)))),
      h("h3", {}, "On this computer"),
      h("div", { class: "row wrap" }, LOCAL_CHOICES.map((id) => chip(id, labelOf(id)))),
      h("h3", {}, "Other"),
      h("div", { class: "row wrap" }, chip("custom", "Custom address"), chip("off", "Off")));
  }

  // Your subscriptions: Claude (through Claude Code) and ChatGPT (through Codex). Choosing one picks that tool
  // as the assistant; the tool does its own signing in and Glossa only runs it.
  function renderSubs() {
    const on = SUBSCRIPTIONS.find((x) => x.id === cfg?.provider);
    clear(subs,
      h("h3", {}, "Your subscriptions"),
      h("div", { class: "settings-card" }, h("div", { class: "setting-block" },
        h("div", { class: "row wrap", role: "group", "aria-label": "Your subscriptions" }, SUBSCRIPTIONS.map((x) =>
          h("button", { type: "button", class: "provider-chip", "aria-pressed": String(cfg?.provider === x.id), "data-sub": x.id, onclick: () => void pickSub(x.id) }, x.chip))),
        on ? subPanel(on.id) : h("p", { class: "hint" }, "Choose one to use a subscription you already pay for, with no key."))));
  }

  function subPanel(id: string): HTMLElement {
    const st = statuses.get(id) ?? null;
    const v = subscriptionView(id, st, signingIn === id);
    const t = tools.find((x) => x.id === id);
    const status = new Message();
    const own = id === "chatgpt"; // signed in here, not by a tool
    const act = async (cmd: string) => {
      if (own) return signInWith(id, cmd === "assistant.cli.sign_in" ? "assistant.signin.start" : "assistant.signin.end", status);
      signingIn = cmd === "assistant.cli.sign_in" ? id : "";
      renderSubs();
      const r = await status.attempt(() => run<CLIStatus>(cmd, { id }));
      signingIn = "";
      if (r) statuses.set(id, r);
      renderSubs();
    };
    let action: HTMLElement | null = null;
    if (v.action === "install") {
      const url = st?.install_url || t?.install_url || "";
      action = h("a", { class: "install-link", href: url, onclick: (e: Event) => { e.preventDefault(); if (url) openLink(url); } }, v.actionLabel);
    } else if (v.action === "sign-in") {
      action = signingIn === id
        ? h("span", { class: "row wrap" }, h("button", { type: "button", class: "primary", disabled: true }, v.actionLabel),
          own ? cancelSignIn(id) : button("Cancel", () => void run("assistant.cli.cancel", { id }).catch(() => undefined)))
        : button(v.actionLabel, () => void act("assistant.cli.sign_in"), { class: "primary" });
    } else if (v.action === "sign-out") {
      action = button(v.actionLabel, () => void act("assistant.cli.sign_out"));
    }
    return h("div", { class: "subscription-panel", "data-state": v.state, role: "group", "aria-label": `${SUBSCRIPTIONS.find((x) => x.id === id)?.chip} subscription` },
      h("p", {}, v.intro),
      h("p", { class: "subscription-who", role: "status", "aria-live": "polite" }, v.who),
      h("div", { class: "row wrap" }, action,
        h("a", { class: "refresh-link", href: "#", onclick: (e: Event) => { e.preventDefault(); void loadStatus(id); } }, "Refresh")),
      v.note ? h("p", { class: "hint" }, v.note) : null,
      h("p", { class: "hint" }, own
        ? "What the assistant reads from your library goes to OpenAI and counts against your plan. OpenGlossa never sees your password."
        : "These tools send what they read from your library to their own service. OpenGlossa never sees your sign-in."),
      status.el);
  }

  async function loadStatus(id: string) {
    statuses.delete(id);
    renderSubs();
    const r = id === "chatgpt"
      ? await run<{ signedIn: boolean; account?: string }>("assistant.signin.status", { id })
        .then((s): CLIStatus => ({ id, label: "ChatGPT", installed: true, ...s })).catch(() => null)
      : await run<CLIStatus>("assistant.cli.status", { id }).catch(() => null);
    if (r) statuses.set(id, r);
    renderSubs();
  }

  async function pickSub(id: string) {
    await pick(id);
    if (!statuses.has(id)) void loadStatus(id);
  }

  async function set(params: object): Promise<boolean> {
    const c = await msg.attempt(() => run<AssistantConfig>("assistant.config.set", params));
    if (c) {
      cfg = c;
      // The AI chat in the right sidebar shows the provider, so it must hear about the change.
      document.dispatchEvent(new CustomEvent("glossa:assistant-changed"));
    }
    return !!c;
  }

  async function pick(id: string) {
    if (!(await set({ provider: id }))) return;
    saved.textContent = id === "off" ? "The assistant is off." : `Saved: ${providerLine(cfg!)}. Nothing has been sent.`;
    render();
    void loadModels();
  }

  function keyForm(c: AssistantConfig): HTMLElement {
    const key = h("input", { type: "password", autocomplete: "off", spellcheck: "false", placeholder: c.key_saved ? "Saved" : "Paste your key", "aria-label": `${c.label} key` });
    const form = h("form", { class: "key-form", "aria-label": `${c.label} key` },
      h("div", { class: "row wrap" }, key, h("button", { type: "submit", class: "primary" }, "Save key"),
        c.key_saved ? button("Remove key", async () => {
          if (await set({ clear_key: true })) { msg.ok("Key removed from the keychain."); render(); }
        }, { class: "danger" }) : null),
      h("p", { class: "key-state" }, c.key_saved ? badge("Saved", "ok") : badge(c.needs_key ? "No key" : "No key needed", c.needs_key ? "warn" : "")),
      c.provider === "openrouter" && !c.key_saved && !inPhoneApp()
        ? h("div", { class: "row wrap" }, signingIn === c.provider
          ? [h("button", { type: "button", class: "primary", disabled: true }, "Waiting for your browser…"), cancelSignIn(c.provider)]
          : button("Sign in with OpenRouter", () => void signInWith(c.provider, "assistant.signin.start", msg)),
        h("span", { class: "hint" }, "Or paste a key above."))
        : null);
    form.addEventListener("submit", async (e) => {
      e.preventDefault();
      const k = key.value.trim();
      key.value = "";
      if (!k) return msg.info("Paste a key first.");
      if (await set({ key: k })) {
        msg.ok("Key saved to the keychain.");
        render();
        void loadModels();
      }
    });
    return form;
  }

  const models = h("div", { class: "model-chips row wrap", role: "group", "aria-label": "Models" });
  async function loadModels() {
    if (cfg?.provider === "chatgpt" && !cfg.signed_in) return void clear(models, h("span", { class: "hint" }, "Sign in to see the models."));
    if (!cfg || cfg.provider === "off" || isTool(cfg.provider) || (cfg.needs_key && !cfg.key_saved)) {
      clear(models, h("span", { class: "hint" }, cfg?.needs_key ? "Save the key to see the models." : ""));
      return;
    }
    clear(models, h("span", { class: "hint" }, "Asking for the models…"));
    let list: string[] = [];
    try {
      list = await run<string[]>("assistant.models");
    } catch (e) {
      clear(models, h("span", { class: "hint" }, e instanceof RunError ? e.info.message : String(e)));
      return;
    }
    const chosen = cfg.model ?? "";
    if (chosen && !list.includes(chosen)) list = [chosen, ...list];
    clear(models, list.length ? list.map((m) => h("button", {
      type: "button", class: "provider-chip model-chip", "aria-pressed": String(m === chosen), "data-model": m,
      onclick: async () => {
        if (await set({ model: m })) {
          for (const b of models.querySelectorAll<HTMLElement>(".model-chip")) b.setAttribute("aria-pressed", String(b.dataset.model === m));
          saved.textContent = `Model: ${m}.`;
        }
      },
    }, m)) : h("span", { class: "hint" }, "This service does not list its models. Type the model's name below."));
  }

  function render() {
    if (!cfg) return;
    current.textContent = providerLine(cfg);
    renderSubs();
    for (const b of chips.querySelectorAll<HTMLElement>(".provider-chip")) b.setAttribute("aria-pressed", String(b.dataset.id === cfg.provider));
    if (cfg.provider === "off") return void clear(details);
    const c = cfg;
    if (isTool(c.provider)) return renderTool(c);
    const addr = h("input", { type: "url", value: c.base_url ?? "", placeholder: "https://…/v1", "aria-label": "Address", spellcheck: "false" });
    const saveAddr = button("Save address", async () => {
      if (await set({ base_url: addr.value.trim() })) { msg.ok("Address saved."); render(); void loadModels(); }
    });
    const typed = h("input", { type: "text", value: c.model ?? "", placeholder: "Model name", "aria-label": "Model name", spellcheck: "false" });
    const test = new Message();
    const where = c.local ? "Runs on this computer: nothing leaves it, and personal copies of books may be read."
      : `Sends to ${hostOf(c.base_url)} over the internet. Personal copies of books are never sent.`;
    const address = h("div", { class: "row wrap" }, addr, saveAddr);
    clear(details,
      h("p", { class: "hint" }, where),
      c.needs_key || c.provider === "local" || c.provider === "custom" ? [h("h3", {}, "Key"), keyForm(c)] : null,
      h("h3", {}, "Model"), models,
      h("div", { class: "row wrap" }, typed, button("Use this model", async () => {
        const m = typed.value.trim();
        if (m && (await set({ model: m }))) { saved.textContent = `Model: ${m}.`; void loadModels(); }
      })),
      c.provider === "custom" ? [h("h3", {}, "Address"), address]
        : c.provider === "chatgpt" ? null : h("details", { class: "more-options" }, h("summary", {}, "More options"), field("Address", address, "Change it only for a proxy or another server with the same interface.")),
      h("div", { class: "row wrap test-row" }, button("Test connection", async () => {
        test.info("Testing…");
        const r = await test.attempt(() => run<{ ok: boolean; message: string }>("assistant.test"));
        if (r) (r.ok ? test.ok(r.message) : test.error(new RunError({ code: "unavailable", message: r.message })));
      })),
      test.el);
  }

  // A command-line tool needs no key and offers no model list: it uses the account and model set in
  // the tool itself. The page says what that means for what is sent.
  function renderTool(c: AssistantConfig) {
    const t = tools.find((x) => x.id === c.provider);
    const test = new Message();
    clear(details,
      h("p", { class: "hint" }, t?.found
        ? `Runs ${c.label}${t.version ? ` ${t.version}` : ""} on this computer, signed in as you already are. It makes its own network calls to its own service, so what it reads from your library goes there. Personal copies of books are never given to it.`
        : `${c.label} was not found on this computer.`),
      h("div", { class: "row wrap test-row" }, button("Test connection", async () => {
        test.info("Testing…");
        const r = await test.attempt(() => run<{ ok: boolean; message: string }>("assistant.test"));
        if (r) (r.ok ? test.ok(r.message) : test.error(new RunError({ code: "unavailable", message: r.message })));
      })),
      test.el);
  }

  async function show() {
    cfg = (await msg.attempt(() => run<AssistantConfig>("assistant.config.get"))) ?? null;
    if (!cfg) return;
    tools = [];
    renderChips();
    render();
    void loadModels();
    // Looking for the tools runs each with --version; the chips fill in when that is done.
    tools = await run<CLIInfo[]>("assistant.cli.detect").catch(() => []);
    renderChips();
    render();
    if (SUBSCRIPTIONS.some((x) => x.id === cfg?.provider)) void loadStatus(cfg!.provider);
  }

  const el = pageEl("Assistant", "Online services use a key or a sign-in kept in your system keychain. Claude Code and Codex use the account already set up on this computer. The assistant only reads your library; what it writes comes as a draft that you check and install yourself.",
    h("div", { class: "settings-card" }, settingRow("Provider", "Who answers the assistant’s questions. Choosing sends nothing.", h("div", { class: "row wrap provider-row" }, current, change))),
    subs, chips, saved, details, msg.el);
  return { el, show };
}

function hostOf(url?: string): string {
  try {
    return new URL(url ?? "").host;
  } catch {
    return url ?? "the service";
  }
}

// Advanced ----------------------------------------------------------------------------------------

// Other apps (ADR 0019): the switch for the local API, where it listens, and the apps the person allowed. Nothing
// here uses the internet; the API listens on this computer only.
function appsPage(host: ManagerHost): PageView {
  // Android keeps apps apart, so there an app reaches Glossa through Share, not through the local API below.
  if (inPhoneApp()) return { el: underPluginsEl(host, "Other apps", null,
    h("div", { class: "settings-card" },
      settingRow("Share to OpenGlossa", "Text becomes a note. Books go in your library.", h("span", {}), undefined, true),
      settingRow("Share from OpenGlossa", "Select text, or open a note's menu.", h("span", {}), undefined, true))) };
  const msg = new Message();
  const card = h("div", { class: "settings-card" });
  const list = h("div", { class: "settings-card" });
  const el = underPluginsEl(host, "Other apps", "Let apps on this computer open passages in OpenGlossa and use your library.", card, h("h3", {}, "Allowed apps"), list, msg.el);

  async function setOn(on: boolean) {
    if ((await msg.attempt(() => run("localapi.settings", { enable: on }))) === undefined) return void show();
    msg.info(on ? "Other apps can now ask to connect." : "Off. No other app can reach OpenGlossa. Your allowed apps stay in the list.");
    void show();
  }
  async function remove(a: AppInfo) {
    if ((await msg.attempt(() => run("localapi.remove", { id: a.id }))) === undefined) return;
    msg.ok(`${a.name} was removed. It has to ask again to connect.`);
    void show();
  }
  async function show() {
    const [st, apps] = await Promise.all([
      msg.attempt(() => run<ApiStatus>("localapi.settings")),
      msg.attempt(() => run<AppInfo[]>("localapi.apps")),
    ]);
    if (!st || !apps) return;
    clear(card,
      toggleSwitch({ label: SWITCH_LABEL, checked: st.enabled, hint: SWITCH_HINT, onChange: (on) => void setOn(on) }),
      st.enabled ? settingRow("Address", "Apps look this up themselves.", h("span", { class: "setting-value" }, st.address ? h("code", { id: "localapi-address" }, st.address) : "Not listening")) : null);
    clear(list, ...(apps.length === 0
      ? [h("p", { class: "hint" }, "None yet. When an app asks, you can allow or deny it.")]
      : apps.map((a) => settingRow(a.name, `Can ${levelWords(a.levels).join(", ")}. Connected ${formatTime(a.connected_at)}.`,
        button("Remove", () => void remove(a), { "aria-label": `Remove ${a.name}` })))));
  }
  onEvent("localapi:changed", () => {
    if (el.isConnected) void show();
  });
  return { el, show };
}

function commandsPage(host: ManagerHost): PageView {
  const v = commandsView();
  v.el.prepend(backLink(host, "about"));
  return { el: v.el, show: v.show, focus: v.focus };
}

function aboutPage(host: ManagerHost): PageView {
  const msg = new Message();
  const info = h("div", { class: "settings-card" });
  const problems = h("div", { class: "settings-card" });
  const text = (t: string | HTMLElement) => h("span", { class: "setting-value" }, t);
  async function show() {
    const [a, log] = await Promise.all([
      msg.attempt(() => run<{ version: string; schema_version: number; device: string }>("app.info")),
      run<{ enabled: boolean }>("problems.status").catch(() => null),
    ]);
    if (a) clear(info,
      settingRow("Version", undefined, text(a.version)),
      settingRow("Library schema", undefined, text(String(a.schema_version))),
      settingRow("This device", "The name shown in sync and history.", text(h("code", {}, a.device))),
      settingRow("Licence", undefined, text("AGPL-3.0-only, with a plugin exception")));
    clear(problems,
      toggleSwitch({
        label: document.documentElement.dataset.phone ? "Keep a problem log on this phone" : "Keep a problem log on this computer", checked: !!log?.enabled,
        hint: "Nothing is sent by itself. Turning it off stops the log and deletes it.",
        onChange: async (on) => {
          await msg.attempt(() => run("problems.settings", { enabled: on }));
          void show();
        },
      }),
      settingRow("Report a problem", "A report opens in your browser as a public GitHub issue, and you press Submit yourself.",
        h("div", { class: "row wrap" },
          inPhoneApp() ? null : button("Open the log folder", () => void openLogFolder(msg)),
          button("Report a problem…", () => void reportProblem()))));
  }
  const updates = part("updates", updatesSection());
  const advanced = h("div", { class: "settings-part" },
    h("h3", {}, "Advanced"),
    h("div", { class: "settings-card" },
      goRow("Commands", "Everything OpenGlossa does, to run by name.", () => host.open("commands"))));
  const el = pageEl("About OpenGlossa", "A free, open-source Bible study app that works offline.", info, updates.el, h("h3", {}, "Problems"), problems, advanced, msg.el);
  el.querySelector("h2")!.prepend(nibMark());
  return { el, show: () => { updates.show?.(); void show(); } };
}
