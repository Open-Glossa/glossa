// Settings → Sync: keep this library and your other devices level through a folder your own sync
// service (OneDrive, Dropbox, Google Drive, iCloud, Syncthing) already copies, or through a sync
// plugin such as Google Drive. A phone has no such folder, so it offers only the plugins. Setup asks
// where to keep the synced copy (encryption is a switch), shows what will be merged, and changes nothing until you confirm. Afterwards
// the page shows the state, the devices, how books are kept, and any text kept from two edits.
// Everything calls sync.* commands; the core does the syncing (see ADR 0013).

import { ask } from "../ask";
import { Message, checkCloud, pick, run } from "../api";
import { inPhoneApp } from "../phone";
import { CLOUD_GUIDE, CLOUD_GUIDE_NOTE, cloudLine } from "../cloudwords";
import { segmented, settingRow, toggleSwitch } from "../controls";
import { runPluginHandler } from "../connectionentries";
import { badge, button, clear, copyText, field, h } from "../dom";
import { refreshSync, onSync, plain, showProblem as failed, syncNow } from "../syncstate";
import {
  SyncConflict, SyncPreview, SyncStatus, advice, conflictLine, countsText, lastSyncText, pendingText, percent, progressText, sizeText,
} from "../syncwords";

interface SyncResult { pulled: { changes: number; conflicts: number }; pushed: number; blobs: { uploaded: number; downloaded: number; failed?: { name: string; error: string }[] } }

const FOLDER_SYNC = "foldersync";

interface SyncPluginInfo { id: string; name: string }

// syncPlugins lists the sync plugins installed on this device (plugin.list, kind sync).
async function syncPlugins(): Promise<SyncPluginInfo[]> {
  try {
    const r = await run<{ installed: { id: string; name: string; kind: string }[] }>("plugin.list");
    return r.installed.filter((p) => p.kind === "sync").map((p) => ({ id: p.id, name: p.name }));
  } catch {
    return [];
  }
}

// placeName is what a sync plugin is called as a place to keep files: "Google Drive sync" is Google Drive.
export const placeName = (name: string): string => name.replace(/ sync$/i, "");

// syncPlaces lists what setup can offer: "" for a folder (not on a phone), then the sync plugins that need none.
export function syncPlaces(plugins: { id: string; name: string }[], phone: boolean): { id: string; label: string }[] {
  const others = plugins.filter((p) => p.id !== FOLDER_SYNC).map((p) => ({ id: p.id, label: placeName(p.name) }));
  return phone ? others : [{ id: "", label: "A folder" }, ...others];
}

interface PluginCard { fields: unknown[]; status: { text: string; tone?: string }[] }

// oneButton says whether a sync plugin's card asks for nothing, so signing in is all there is to do.
export const oneButton = (c: { fields: unknown[] }): boolean => c.fields.length === 0;

function hasData(counts: Record<string, number>): boolean {
  return countsText(counts) !== "nothing yet";
}

export function syncSection(): { el: HTMLElement; show: () => void; focus: () => void } {
  const body = h("div", { class: "sync-page" });
  let busy = false;
  // notice is what to say once the page has been redrawn after an action.
  let notice = "";

  async function show() {
    const s = await refreshSync();
    if (!s) return void clear(body, h("p", { class: "hint" }, "Sync is not available: no library is open."));
    if (!s.configured) return void setup(s, syncPlaces(await syncPlugins(), inPhoneApp()));
    if (!s.last_sync) return void finishSetup(s);
    manage(s, await syncPlugins());
  }

  // Setup -----------------------------------------------------------------------------------------
  // The task is "my library on two devices", so there is as little to do as the place allows: with Google Drive it is one
  // press of "Sign in with Google" on each device. Encryption is a switch, off unless turned on; a key is asked for only
  // when the copy already there is encrypted.

  function setup(s: SyncStatus, places: { id: string; label: string }[]) {
    if (!places.length) {
      return void clear(body, h("p", { class: "hint" }, "Syncing on a phone goes through a sync plugin, and none is on this device. Add Google Drive sync back in Plugins."),
        button("Open Plugins", () => { location.hash = "#settings/plugins"; }));
    }
    const msg = new Message();
    // A phone calls itself "localhost", which says nothing on your other devices.
    const ownName = inPhoneApp() && (!s.device_name || s.device_name === "localhost") ? "Phone" : s.device_name;
    const name = h("input", { type: "text", autocomplete: "off", spellcheck: "false", value: ownName }) as HTMLInputElement;
    const nameField = field("This device's name", name, "Shown on your other devices.");
    // start sets sync up and runs the first sync. A library that already has something in it is backed up first when it joins
    // another device's copy, so nothing needs checking beforehand.
    const start = async (where: { plugin: string } | { folder: string }, pw: string) => {
      msg.info("Setting up sync…");
      const pv = await run<SyncPreview>("sync.preview", { ...where, password: pw });
      const backup = !pv.new_folder && hasData(pv.this_device);
      if (backup) await run("backup.create");
      await run("sync.setup", { ...where, password: pw, device_name: name.value.trim(), remember: !!pw });
      msg.info("Syncing…");
      try {
        await run("sync.now");
        notice = "Sync is on. Do the same on your other device." + (backup ? " A backup of this library was saved first." : "");
      } catch {
        // Set up, but the first sync failed: the page says why and offers Sync now.
      }
      await show();
    };
    const attempt = async (btn: HTMLButtonElement, work: () => Promise<void>) => {
      if (busy) return;
      busy = true;
      btn.disabled = true;
      try {
        await work();
      } catch (e) {
        failed(msg, e, "Nothing was changed.");
        msg.el.scrollIntoView({ block: "nearest" }); // it can sit under a phone's bottom bar
      } finally {
        busy = false;
        btn.disabled = false;
      }
    };

    // setupWay is what follows the one press, wherever the copy is kept: nothing more, unless the person switched
    // encryption on or the copy that is already there is encrypted.
    const setupWay = (where: () => { plugin: string } | { folder: string }, placeLabel: string, action: HTMLElement) => {
      const encrypt = h("input", { type: "checkbox", role: "switch", class: "switch" }) as HTMLInputElement;
      const theirs = h("input", { type: "text", autocomplete: "off", autocapitalize: "off", spellcheck: "false" }) as HTMLInputElement;
      const join = h("button", { type: "submit", class: "primary" }, "Join") as HTMLButtonElement;
      const joinForm = h("form", { class: "sync-join", "aria-label": "Enter the sync key", hidden: true },
        field("This copy is encrypted", theirs, "Enter the key you saved on your first device. A sync password works too."),
        h("div", { class: "row wrap" }, join));
      const keyPanel = h("div", { class: "sync-key", hidden: true });
      const options = h("details", { class: "sync-options" }, h("summary", {}, "Options"),
        settingRow("Encrypt the synced copy", `Off: anyone who can open ${placeLabel} can read it. On: only your devices can, using a key that is made for you.`, encrypt));
      // One name field serves whichever way is used.
      options.addEventListener("toggle", () => { if (options.open) options.append(nameField); });
      const ask = () => {
        msg.clear();
        joinForm.hidden = false;
        action.hidden = true; // one button to press: Join
        theirs.focus();
      };
      // offerKey shows a new key and starts sync only once the person says they have kept it.
      const offerKey = (key: string) => {
        msg.clear();
        action.hidden = true;
        options.hidden = true;
        keyPanel.hidden = false;
        const go = button("I saved it, start syncing", () => void attempt(go, () => start(where(), key)), { class: "primary" }) as HTMLButtonElement;
        clear(keyPanel,
          h("p", {}, h("strong", {}, "Save your key")),
          h("p", { class: "hint" }, "Your other devices need it. Keep it in a password manager or somewhere safe: without it a new device cannot read the copy."),
          h("code", { class: "sync-key-text", "data-sync": "key" }, key),
          h("div", { class: "row wrap" }, go, button("Copy", () => void copyText(key).then(() => msg.ok("Copied.")))));
      };
      const go = async () => {
        if (!encrypt.checked) {
          try {
            await start(where(), "");
          } catch (e) {
            if (plain(e).code !== "password_needed") throw e;
            ask();
          }
          return;
        }
        const { key } = await run<{ key: string }>("sync.new_key");
        try {
          // Looking changes nothing. It says whether there is already a copy there, and of which kind.
          await run("sync.preview", { ...where(), password: key });
          offerKey(key);
        } catch (e) {
          const code = plain(e).code;
          if (code === "wrong_password") return ask();
          if (code === "no_password") throw new Error(`The copy already in ${placeLabel} is not encrypted. To encrypt it, delete the "Glossa Sync" folder there first.`);
          throw e;
        }
      };
      joinForm.addEventListener("submit", (e) => {
        e.preventDefault();
        msg.clear();
        if (theirs.value) void attempt(join, async () => {
          try {
            await start(where(), theirs.value);
          } catch (e2) {
            if (plain(e2).code !== "wrong_password") throw e2;
            theirs.select();
            msg.info("That doesn't match. Check it and try again.");
          }
        });
      });
      return { go, parts: [joinForm, keyPanel, options] };
    };

    // A sync plugin: sign in, and that is all.
    const pluginPart = (place: { id: string; label: string }) => {
      const action = h("div", { class: "row wrap" });
      const way = setupWay(() => ({ plugin: place.id }), `your ${place.label}`, action);
      const offer = async () => {
        const c = await run<PluginCard>("plugin.card", { id: place.id }).catch(() => null);
        if (!c) return;
        const signedIn = c.status.some((l) => l.tone === "ok");
        // oneButton: this build has OpenGlossa's own Google client, so there is nothing to paste.
        if (!signedIn && !(place.id === "googledrive" && oneButton(c))) {
          return void clear(action, button(`Set up ${place.label}`, () => { location.hash = `#settings/plugin-${place.id}`; }, { class: "primary" }));
        }
        const label = signedIn ? `Sync with ${place.label}` : "Sign in with Google";
        const b = button(label, () => void attempt(b, async () => {
          if (!signedIn) {
            const said = new Message();
            msg.info("Finish signing in in your browser, then come back here.");
            await run("plugin.enable", { id: place.id });
            await runPluginHandler(place.id, "button", { id: "signin" }, said);
            if (said.el.classList.contains("error")) throw new Error(said.el.textContent ?? "Sign-in did not finish.");
            await offer(); // signed in now, so a failure from here leaves a button that does not ask again
          }
          await way.go();
        }), { class: "primary", "data-sync": "google-signin" }) as HTMLButtonElement;
        clear(action, b);
      };
      void offer();
      return h("div", { class: "sync-plugin-part" }, action, way.parts);
    };

    // A folder another sync service copies: it cannot be signed in to, so it is chosen.
    const folderPart = () => {
      const folder = h("input", { type: "text", spellcheck: "false", autocomplete: "off", placeholder: "For example D:\\OneDrive\\Glossa", id: "sync-folder" }) as HTMLInputElement;
      const cloudTip = h("small", { class: "hint cloud-tip", role: "status", "data-cloud-tip": "" });
      const showCloud = async () => { cloudTip.textContent = cloudLine(await checkCloud(folder.value.trim())); };
      folder.addEventListener("change", () => void showCloud());
      const choose = button("Choose…", async () => {
        const dir = await msg.attempt(() => pick("folder", "Choose the folder your sync service already copies"));
        if (dir) { folder.value = dir; void showCloud(); }
      });
      const go = h("button", { type: "button", class: "primary" }, "Start syncing") as HTMLButtonElement;
      const action = h("div", { class: "row wrap" }, go);
      const way = setupWay(() => ({ folder: folder.value.trim() }), "that folder", action);
      go.addEventListener("click", () => {
        msg.clear();
        if (!folder.value.trim()) return msg.info("Choose the folder first.");
        void attempt(go, way.go);
      });
      return h("div", { class: "sync-folder-part" },
        h("div", { class: "field" },
          h("label", { for: "sync-folder" }, "Folder your sync service copies"),
          h("div", { class: "row" }, folder, choose),
          cloudTip,
          h("details", { class: "cloud-guide" },
            h("summary", {}, "Using Google Drive, iCloud, OneDrive or Dropbox"),
            h("ul", {}, CLOUD_GUIDE.map((g) => h("li", {}, h("strong", {}, g.name + ": "), g.steps))),
            h("small", { class: "hint" }, CLOUD_GUIDE_NOTE))),
        action, way.parts);
    };

    // Plugins lead, because signing in is the shortest way; a folder is one link away.
    const signIn = places.filter((p) => p.id);
    const parts = signIn.map(pluginPart);
    const folderRoute = places.some((p) => !p.id)
      ? (signIn.length ? h("details", { class: "sync-folder-choice" }, h("summary", {}, "Use a folder instead"), folderPart()) : folderPart())
      : null;
    clear(body,
      h("div", { class: "sync-setup settings-card", "aria-label": "Set up sync" },
        h("p", {}, "Keep your library the same on your computer and phone."),
        parts, folderRoute),
      msg.el);
  }

  // finishSetup is for a device that was set up but has not finished a first sync.
  async function finishSetup(s: SyncStatus) {
    if (!s.unlocked) return void clear(body, unlockForm(s));
    const msg = new Message();
    const go = button("Sync now", async () => {
      if (busy) return;
      busy = true;
      go.disabled = true;
      msg.info("Syncing…");
      try {
        const pv = await run<SyncPreview>("sync.preview");
        if (!pv.new_folder && hasData(pv.this_device)) await run("backup.create");
        await run("sync.now");
        await show();
      } catch (e) {
        failed(msg, e);
      } finally {
        busy = false;
        go.disabled = false;
      }
    }, { class: "primary" }) as HTMLButtonElement;
    clear(body, h("p", { class: "hint" }, "Sync is set up but has not finished its first run."),
      h("div", { class: "row wrap" }, go, button("Turn sync off", () => void stop())), msg.el);
  }

  function unlockForm(s: SyncStatus): HTMLElement {
    const msg = new Message();
    const pw = h("input", { type: "password", autocomplete: "off", spellcheck: "false", "aria-label": "Sync key or password" }) as HTMLInputElement;
    const remember = h("input", { type: "checkbox" }) as HTMLInputElement;
    const form = h("form", { class: "sync-unlock-form", "aria-label": "Enter the sync key" },
      h("p", {}, "Sync is waiting for your key or password."),
      h("div", { class: "row wrap" }, pw, h("button", { type: "submit", class: "primary" }, "Unlock")),
      h("label", { class: "check" }, remember, " Remember on this device"),
      msg.el);
    form.addEventListener("submit", async (e) => {
      e.preventDefault();
      try {
        await run("sync.unlock", { password: pw.value, remember: remember.checked });
        pw.value = "";
        await show();
      } catch (e2) {
        failed(msg, e2, "Nothing was changed.");
      }
    });
    void s;
    return form;
  }

  async function stop() {
    if (!(await ask("Turn sync off on this device?", "The folder and everything on this device are left as they are. The saved password is forgotten.", "Turn off", false))) return;
    const m = new Message();
    try {
      await run("sync.stop");
      await show();
    } catch (e) {
      failed(m, e);
      body.append(m.el);
    }
  }

  // After setup -------------------------------------------------------------------------------------

  // transportCard says which sync plugin keeps the files, lets the person choose another one when there is one, and offers to
  // add folder sync back when the plugin was removed. Switching keeps the password and the history (ADR 0017).
  function transportCard(s: SyncStatus, plugins: SyncPluginInfo[], msg: Message): HTMLElement {
    if (s.plugin_missing) {
      const back = button("Add Folder sync back and choose the folder", async () => {
        if (busy) return;
        busy = true;
        try {
          const id = s.transport || FOLDER_SYNC;
          await run("plugin.add_back", { id });
          const dir = await msg.attempt(() => pick("folder", "Choose the folder your sync service already copies"));
          if (!dir) return;
          await run("plugin.set_setting", { id, key: "folder", value: dir });
          await run("plugin.enable", { id });
          notice = "Folder sync is back on this device, using the folder you chose. Your password and history are kept.";
          await show();
        } catch (e) {
          failed(msg, e);
        } finally {
          busy = false;
        }
      }, { class: "primary", "data-sync": "add-back" });
      return h("div", { class: "settings-card sync-transport", "data-sync-transport": "missing" },
        settingRow("Folder sync is not on this device", "OpenGlossa keeps your sync files through Folder sync, and it was removed. Nothing is lost: your library, password and history are unchanged. Add it back and choose the folder again.", back));
    }
    const current = plugins.find((p) => p.id === s.transport);
    if (inPhoneApp()) plugins = plugins.filter((p) => p.id !== FOLDER_SYNC);
    const sel = h("select", { id: "sync-plugin", "aria-label": "Sync plugin" },
      plugins.map((p) => h("option", { value: p.id, selected: p.id === s.transport }, p.name))) as HTMLSelectElement;
    sel.addEventListener("change", async () => {
      try {
        await run("sync.use_plugin", { plugin: sel.value });
        notice = "Sync now goes through the plugin you chose. Your password and history are kept.";
        await show();
      } catch (e) {
        failed(msg, e);
        void show();
      }
    });
    const folderSettings = button("Open its settings", () => { location.hash = current ? `#settings/plugin-${current.id}` : "#settings/plugins"; });
    return h("div", { class: "settings-card sync-transport", "data-sync-transport": s.transport || "folder" },
      settingRow(current ? `Files kept by ${current.name}` : "Files kept in the folder",
        plugins.length > 1 ? "Choose the sync plugin that keeps your sync files. Switching keeps your sync password and history. To move to a place with no synced copy yet, turn sync off and set it up again." : "The sync plugin keeps the files in the folder you chose. Its folder is set in its own settings.",
        plugins.length > 1 ? sel : folderSettings, "sync-plugin"));
  }

  function manage(s: SyncStatus, plugins: SyncPluginInfo[]) {
    const msg = new Message();
    if (notice) msg.ok(notice);
    notice = "";
    const bar = h("progress", { class: "sync-bar", max: "100", value: "0", "aria-label": "Sync progress" }) as HTMLProgressElement;
    const barText = h("span", { class: "sync-bar-text" });
    const progress = h("div", { class: "sync-progress", hidden: true, role: "status" }, bar, barText);
    const paint = () => {
      const p = syncNow.progress;
      progress.hidden = !p?.active;
      if (p?.active) {
        bar.value = percent(p);
        barText.textContent = `${progressText(p)} ${p.name ? `(${p.name})` : ""}`.trim();
      }
    };
    const unsub = onSync(() => {
      if (!progress.isConnected) return unsub();
      paint();
    });
    paint();

    const now = button("Sync now", async () => {
      if (busy) return;
      busy = true;
      now.disabled = true;
      msg.info("Syncing…");
      try {
        const r = await run<SyncResult>("sync.now");
        notice = resultText(r);
        syncNow.progress = null;
        await show();
      } catch (e) {
        failed(msg, e);
        now.disabled = false;
        void refreshSync();
      } finally {
        busy = false;
      }
    }, { class: "primary sync-now" }) as HTMLButtonElement;

    const val = (attr: string | null, t: string | HTMLElement) => h("span", { class: "setting-value", ...(attr ? { "data-sync": attr } : {}) }, t);
    const status = h("div", { class: "settings-card sync-status" },
      settingRow("Waiting to be sent", undefined, val("pending", pendingText(s.pending_changes))),
      s.transport && s.transport !== FOLDER_SYNC
        ? settingRow("Kept in", undefined, val(null, placeName(s.folder ?? "")))
        : settingRow("Folder", undefined, val(null, h("code", {}, s.folder ?? ""))),
      settingRow("Space used", undefined, val("size", sizeText(s.folder_bytes))),
      settingRow("This device", undefined, val(null, s.device_name || s.device_id)));

    const problem = s.folder_error ? { text: s.folder_error, code: "" } : s.last_error ? { text: s.last_error, code: s.last_error_code ?? "" } : null;
    const auto = toggleSwitch({
      label: "Sync automatically", checked: s.automatic,
      hint: `Syncs when OpenGlossa starts, every few minutes while it is open, and when you ${inPhoneApp() ? "leave it" : "quit"}. Off: only when you press Sync now.`,
      onChange: async (on) => {
        try {
          await run("sync.automatic", { enabled: on });
          msg.ok(on ? "Sync is on." : "Automatic sync is off. Sync now still works.");
        } catch (e) {
          failed(msg, e);
        }
        void refreshSync();
      },
    });

    const devices = h("ul", { class: "plain sync-devices" });
    clear(devices, (s.devices ?? []).map((d) => h("li", { class: "sync-device", "data-device": d.name },
      h("span", { class: "sync-device-name" }, d.name || d.id, d.self ? " " : null, d.self ? badge("This device", "ok") : null),
      h("span", { class: "hint" }, ` ${sizeText(d.bytes)}`),
      d.self ? null : button("Forget this device", async () => {
        if (!(await ask(`Forget ${d.name || "this device"}?`, "Its files are removed from the folder, and it must be set up again to rejoin. Changes it already sent stay.", "Forget"))) return;
        try {
          await run("sync.forget_device", { device_id: d.id });
          notice = `${d.name || "The device"} was removed from the folder.`;
          await show();
        } catch (e) {
          failed(msg, e);
        }
      }, { class: "danger" }))));

    const books = bookSettings(s, msg);
    const conflicts = h("div", { class: "sync-conflicts" });
    void loadConflicts(conflicts, msg);

    // What a person comes here for is at the top: is it up to date, and sync now. Everything else is one press further.
    const headline = s.syncing ? "Syncing…" : problem ? "Sync has a problem" : s.pending_changes ? "Changes waiting to be sent" : "Up to date";
    clear(body,
      s.unlocked ? null : unlockForm(s),
      h("div", { class: "settings-card sync-now-card" },
        settingRow(headline, `Last synced: ${lastSyncText(s.last_sync)}`, now)),
      progress,
      problem ? h("p", { class: "msg error", role: "alert" }, `${problem.text}. `, advice(problem.code)) : null,
      problem?.code === "auth_expired" && s.transport ? h("div", { class: "row wrap" }, button("Sign in again", async () => {
        try {
          await runPluginHandler(s.transport!, "button", { id: "signin" }, msg);
          await run("sync.now");
          await show();
        } catch (e) {
          failed(msg, e);
        }
      }, { class: "primary" })) : null,
      msg.el,
      conflicts,
      h("details", { class: "sync-more" },
        h("summary", {}, "Sync settings"),
        h("div", { class: "settings-card" }, auto),
        transportCard(s, plugins, msg),
        status,
        h("h3", {}, "Devices"),
        h("div", { class: "settings-card" }, devices),
        h("h3", {}, "Books"),
        books,
        h("h3", {}, "Encryption"),
        h("div", { class: "settings-card" }, encryptionRow(s, msg)),
        h("div", { class: "row wrap" }, button("Turn sync off on this device", () => void stop(), { class: "danger" }))));
    if (s.plugin_missing) body.querySelector<HTMLDetailsElement>(".sync-more")!.open = true;
  }

  // encryptionRow says whether the copy is encrypted, and shows a generated key again.
  function encryptionRow(s: SyncStatus, msg: Message): HTMLElement {
    if (s.no_password) {
      return settingRow("Off", `Anyone who can open the place your copy is kept can read it. To encrypt it, turn sync off on every device, delete the "Glossa Sync" folder there, and set sync up again with encryption on.`, h("span", {}));
    }
    if (!s.key_saved) return settingRow("On", "With your sync password or key. Another device needs it to join.", h("span", {}));
    const shown = h("div", { class: "sync-key" });
    const show = button("Show key", async () => {
      try {
        const { key } = await run<{ key: string }>("sync.key");
        clear(shown, h("code", { class: "sync-key-text", "data-sync": "key" }, key),
          button("Copy", () => void copyText(key).then(() => msg.ok("Copied."))));
        show.hidden = true;
      } catch (e) {
        failed(msg, e);
      }
    });
    return h("div", {}, settingRow("On", "Another device needs your key to join. Keep a copy somewhere safe.", show), shown);
  }

  function bookSettings(s: SyncStatus, msg: Message): HTMLElement {
    const b = s.books;
    const dl = button("Download all now", async () => {
      if (busy) return;
      busy = true;
      dl.disabled = true;
      msg.info("Downloading…");
      try {
        const r = await run<{ all?: { downloaded: number; linked: number; failed?: unknown[]; waiting: number } }>("sync.fetch", { all: true });
        const n = (r.all?.downloaded ?? 0) + (r.all?.linked ?? 0);
        notice = `${n} book${n === 1 ? "" : "s"} and module${n === 1 ? "" : "s"} now on this device.${r.all?.waiting ? ` ${r.all.waiting} still on the way from your sync service.` : ""}`;
        syncNow.progress = null;
        await show();
      } catch (e) {
        failed(msg, e);
        dl.disabled = false;
      } finally {
        busy = false;
      }
    }) as HTMLButtonElement;
    dl.disabled = !b || b.remote_only === 0;
    const mode = segmented<"all" | "opened">({
      label: "Keep books on this device", value: b?.mode ?? "all", options: [["all", "All of them"], ["opened", "When opened"]],
      onChange: async (v) => {
        try {
          await run("sync.books", { mode: v });
          notice = v === "all" ? "Every book will be kept on this device." : "Books from other devices download when you open them.";
          void show();
        } catch (e) {
          failed(msg, e);
        }
      },
    });
    return h("div", { class: "settings-card sync-books" },
      settingRow("Keep books on this device", "All: every book downloads at sync time. When opened: a book from another device downloads the first time you open it, which saves space.", mode),
      settingRow("Books and modules in the folder",
        b ? `${b.files} in all (${sizeText(b.bytes)}); ${b.on_device} on this device${b.remote_only ? `, ${b.remote_only} not here yet (${sizeText(b.remote_bytes)})` : ""}.` : "Not known yet.", dl));
  }

  async function loadConflicts(host: HTMLElement, msg: Message) {
    let list: SyncConflict[] = [];
    try {
      list = (await run<SyncConflict[] | null>("sync.conflicts")) ?? [];
    } catch {
      return;
    }
    if (!list.length) return;
    clear(host,
      h("h3", {}, "Changed on two devices"),
      h("p", { class: "hint" }, "These were edited on another device as well. The newer edit is shown; the other version is kept in the item's history."),
      h("ul", { class: "plain sync-conflict-list" }, list.map((c) => {
        const to = c.object_type === "notes" ? `#notes/note/${c.object_id}` : c.object_type === "documents" ? `#sermons/${c.object_id}` : "";
        return h("li", { class: "sync-conflict", "data-conflict": c.object_id },
          h("span", {}, conflictLine(c)), " ",
          h("details", { class: "sync-kept" }, h("summary", {}, "Show the replaced text"), h("pre", {}, c.text)),
          to ? button("Open", () => { location.hash = to; }) : null,
          button("Dismiss", async () => {
            try {
              await run("sync.conflicts.dismiss", { id: c.id });
              notice = "Dismissed. The other version stays in the history.";
              void show();
            } catch (e) {
              failed(msg, e);
            }
          }));
      })));
  }

  return { el: h("div", {}, body), show: () => void show(), focus: () => body.querySelector<HTMLElement>("input, button")?.focus() };
}

function resultText(r: SyncResult): string {
  const got = r.pulled?.changes ?? 0;
  const parts = [`Synced. ${got} change${got === 1 ? "" : "s"} received, ${r.pushed} sent.`];
  if (r.pulled?.conflicts) parts.push(`${r.pulled.conflicts} text edit${r.pulled.conflicts === 1 ? " was" : "s were"} changed on two devices; both versions are kept.`);
  if (r.blobs?.failed?.length) parts.push(`${r.blobs.failed.length} book file${r.blobs.failed.length === 1 ? "" : "s"} could not be copied.`);
  return parts.join(" ");
}
