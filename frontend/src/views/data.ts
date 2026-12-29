// Your library: backups and their schedule, export in open formats, and import.

import { ask } from "../ask";
import { Message, pick, run, saveFile, shownPath } from "../api";
import { inPhoneApp } from "../phone";
import { size } from "./bibles";
import { chip, segmented, segmentedValue, setSegmented, settingRow, switchInput } from "../controls";
import { button, h } from "../dom";

const TYPES: [string, string][] = [
  ["note", "Notes"], ["highlight", "Highlights"], ["list", "Lists"], ["collection", "Collections"],
  ["reading_plan", "Reading plans"], ["document", "Documents and sermons"],
];

interface BackupInfo { path: string; bytes: number; scheduled?: boolean; time?: string }
interface Schedule { every: string; keep: number; dir?: string }

function counts(c: Record<string, number> | undefined): string {
  const parts = Object.entries(c ?? {}).filter(([, n]) => n > 0).map(([t, n]) => `${n} ${t.replace("_", " ")}`);
  return parts.length ? parts.join(", ") : "nothing";
}


type Part = { el: HTMLElement; show: () => void };

export function exportSection(): Part {
  const msg = new Message();
  const phone = inPhoneApp(); // a phone chooses files, not folders
  const boxes = TYPES.map(([value, label]) => chip({ label, value, checked: true }));
  const history = switchInput(false, () => {});
  const chosen = () => boxes.map((b) => b.querySelector("input") as HTMLInputElement).filter((b) => b.checked).map((b) => b.value);

  async function exportTo(kind: "folder" | "zip") {
    const name = `glossa-export-${new Date().toISOString().slice(0, 10)}.zip`;
    const chosenPath = await msg.attempt(() => phone ? saveFile("Save the export", name, "zip") : pick("folder", kind === "zip" ? "Folder for the .zip file" : "Folder for the export"));
    if (!chosenPath) return;
    const path = kind === "zip" && !phone ? `${chosenPath}/${name}` : chosenPath;
    msg.info("Exporting…");
    const r = await msg.attempt(() => run<{ path: string; counts: Record<string, number> }>("export.data",
      { path, types: chosen(), history: history.checked }));
    if (r) msg.ok(`Exported ${counts(r.counts)} to ${shownPath(r.path)}.`);
  }

  const el = h("div", { class: "data-page" },
    h("div", { class: "settings-card" },
      h("fieldset", { class: "setting-block" }, h("legend", {}, "What to export"), h("div", { class: "chip-row" }, boxes)),
      settingRow("Include the change history", undefined, history),
      settingRow("Export", phone ? "One .zip file, saved where you choose." : "To a folder, or as one .zip file.",
        h("div", { class: "row wrap" }, phone ? null : button("Export to a folder", () => exportTo("folder"), { class: "primary" }), button("Export as .zip", () => exportTo("zip"), phone ? { class: "primary" } : {})), undefined, true)),
    msg.el);
  return { el, show: () => {} };
}

export function importSection(): Part {
  const msg = new Message();
  const phone = inPhoneApp();

  async function importFrom(kind: "file" | "folder") {
    const path = await msg.attempt(() => pick(kind, kind === "file" ? "Choose an export .zip" : "Choose an export folder"));
    if (!path) return;
    if (!(await ask("Merge this export into your library?", "Anything that is already here and also in the export is replaced by the export's copy. Every change is recorded in the history.", "Merge", false))) return;
    msg.info("Importing…");
    const r = await msg.attempt(() => run<{ created: Record<string, number>; updated: Record<string, number> }>("import.data", { path }));
    if (r) msg.ok(`Imported: created ${counts(r.created)}; updated ${counts(r.updated)}.`);
  }

  const el = h("div", { class: "data-page" },
    h("div", { class: "settings-card" },
      settingRow("Import", "Merge an export into this library. OpenGlossa asks first.",
        h("div", { class: "row wrap" }, button("Import a .zip", () => importFrom("file"), { class: "primary" }), phone ? null : button("Import a folder", () => importFrom("folder"))), undefined, true)),
    msg.el);
  return { el, show: () => {} };
}

export function backupsSection(): Part {
  const msg = new Message();
  const every = segmented<string>({ label: "Automatic backups", options: [["off", "Off"], ["daily", "Daily"], ["weekly", "Weekly"]], value: "off", onChange: () => void saveSchedule() });
  const keep = h("input", { type: "number", min: "1", max: "100", value: "7", id: "backup-keep" }) as HTMLInputElement;
  keep.addEventListener("change", () => void saveSchedule());
  const keepRow = settingRow("Copies to keep", "Older automatic copies are deleted.", keep, "backup-keep", true);
  const last = h("small", { class: "hint backup-last" }, "No backups yet.");
  const lastRow = settingRow("Last backup", undefined, button("Back up now", () => void backupNow(), { class: "primary" }));
  lastRow.querySelector(".setting-text")!.append(last);

  async function backupNow() {
    msg.info("Backing up…");
    const r = await msg.attempt(() => run<{ path: string; bytes: number }>("backup.create"));
    if (r) {
      msg.ok(`Backed up ${size(r.bytes)} to ${shownPath(r.path)}.`);
      refresh();
    }
  }

  async function saveSchedule() {
    const n = Number(keep.value);
    const on = segmentedValue(every);
    if (await msg.attempt(() => run("backup.settings.set", { every: on, keep: n >= 1 && n <= 100 ? n : 7 }))) {
      msg.ok(on === "off" ? "Automatic backups are off." : `Backing up ${on}, keeping ${keep.value} copies.`);
      await msg.attempt(() => run("backup.auto"));
      refresh();
    }
  }

  async function refresh() {
    const s = await msg.attempt(() => run<Schedule>("backup.settings.get"));
    if (s) {
      setSegmented(every, s.every || "off");
      if (s.keep) keep.value = String(s.keep);
      keepRow.hidden = !s.every || s.every === "off";
    }
    const copies = await msg.attempt(() => run<BackupInfo[]>("backup.list"));
    const c = copies?.[0];
    if (c) last.textContent = [c.time ? new Date(c.time).toLocaleString() : "", size(c.bytes), shownPath(c.path)].filter(Boolean).join(" · ");
  }

  const el = h("div", { class: "settings-part" },
    h("h3", {}, "Backups"),
    h("div", { class: "settings-card" },
      settingRow("Automatic backups", "Complete copies of your library, made while OpenGlossa runs.", every, undefined, true),
      keepRow, lastRow),
    msg.el);
  return { el, show: () => void refresh() };
}
