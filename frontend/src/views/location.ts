// Settings → Your library → Where it is: the folder that holds the library, moving it, and the copy a move
// leaves behind (the location.* commands; a move is carried out when OpenGlossa next starts).

import { Message, RunError, pick, run, shownPath } from "../api";
import { ask } from "../ask";
import { settingRow } from "../controls";
import { button, clear, h } from "../dom";
import { inPhoneApp, inWebApp } from "../phone";

interface Info { dir: string; bytes: number; movable: boolean; pending?: string; old?: string; error?: string }

const sizeText = (n: number) => n >= 1 << 20 ? `${Math.round(n / (1 << 20))} MB` : `${Math.max(1, Math.round(n / 1024))} KB`;

export function locationSection(): { el: HTMLElement; show: () => void } {
  const msg = new Message();
  const card = h("div", { class: "settings-card" });
  const el = h("div", { class: "settings-part", hidden: true }, h("h3", {}, "Where it is"), card, msg.el);

  async function change(id: string, params: object = {}) {
    if (await msg.attempt(() => run(id, params))) await show();
  }

  async function move() {
    const path = await msg.attempt(() => pick("folder", "Choose an empty folder for your library"));
    if (!path) return;
    msg.clear();
    try {
      await run("location.move", { path });
    } catch (e) {
      if (!(e instanceof RunError) || e.info.code !== "cloud_folder") return msg.error(e);
      if (!(await ask("Use a synced folder?", e.info.message, "Move it there anyway"))) return;
      await msg.attempt(() => run("location.move", { path, allow_cloud: true }));
    }
    await show();
  }

  async function openFolder() {
    const app = (window as unknown as { go?: { main?: { App?: { OpenDataFolder?: () => Promise<void> } } } }).go?.main?.App;
    try {
      await app?.OpenDataFolder?.();
    } catch (e) {
      msg.error(e);
    }
  }

  async function show() {
    // The web version keeps its library in the browser and cannot say where.
    const info = inWebApp() ? null : await run<Info>("location.get").catch(() => null);
    el.hidden = !info;
    if (!info) return;
    const phone = inPhoneApp();
    const here = settingRow(phone ? "On this phone" : "On this computer",
      `${sizeText(info.bytes)}. Books you added from your own folders stay in those folders.`,
      h("div", { class: "row wrap" },
        phone ? null : button("Open folder", () => void openFolder()),
        phone || !info.movable || info.pending ? null : button("Move…", () => void move())),
      undefined, true);
    if (!phone) here.querySelector(".setting-text")!.append(h("code", { class: "library-path" }, shownPath(info.dir)));
    clear(card, here,
      info.pending ? settingRow("Ready to move",
        `To ${shownPath(info.pending)}. Quit OpenGlossa and open it again to finish. Close AI apps that use your library first.`,
        button("Cancel the move", () => void change("location.cancel")), undefined, true) : null,
      info.error ? settingRow("The move did not happen", `Your library is where it was. ${info.error}`,
        button("Dismiss", () => void change("location.cancel")), undefined, true) : null,
      info.old ? settingRow("Old copy", `Still in ${shownPath(info.old)}.`,
        button("Delete old copy", async () => {
          if (await ask("Delete the old copy?", `The copy of your library in ${shownPath(info.old!)} is deleted. The one you are using is not touched. This cannot be undone.`, "Delete")) {
            await change("location.delete_old");
          }
        }, { class: "danger" }), undefined, true) : null);
  }

  return { el, show: () => void show() };
}
