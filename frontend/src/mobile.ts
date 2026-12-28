// The phone app's side of api.ts (ADR 0008). The native shell puts GlossaAndroid on the page; this turns it into the
// same window.go.main.App and window.runtime the desktop app provides, so no view knows it is on a phone. It does
// nothing anywhere else.

import { setFold, watchFold } from "./fold";
import { trailBack, watchTrail } from "./phonetrail";

export interface Native {
  // call runs a command ("" lists the commands) and answers later through glossaMobile.done with the same number.
  call(n: number, id: string, params: string): void;
  openURL(url: string): void;
  // fold says where a hinge splits the screen, as JSON (fold.ts), or nothing; changes arrive through glossaMobile.fold.
  fold?(): string;
  // pick opens Android's file chooser and answers through glossaMobile.done with a JSON list of paths to copies.
  pick(n: number, many: boolean): void;
  // savePath is where to write a file the person wants to keep; saveOut then asks them where and copies it there. It is
  // false while the file is not written yet.
  savePath(name: string): string;
  saveOut(path: string): boolean;
}

export function mobileBridge(native: Native) {
  const waiting = new Map<number, { resolve(v: string): void; reject(e: string): void }>();
  const listeners = new Map<string, ((...d: unknown[]) => void)[]>();
  let next = 0;
  const call = (id: string, params: string) =>
    new Promise<string>((resolve, reject) => {
      waiting.set(++next, { resolve, reject });
      native.call(next, id, params);
    });
  const pick = (many: boolean) =>
    new Promise<string>((resolve, reject) => {
      waiting.set(++next, { resolve, reject });
      native.pick(next, many);
    }).then((s) => JSON.parse(s) as string[]);
  const pickOne = async () => (await pick(false))[0] ?? "";
  let saving = ""; // a file the next command writes, to hand over once it is there
  return {
    App: {
      Commands: async () => JSON.parse(await call("", "")),
      Run: async (id: string, params: string) => {
        const out = await call(id, params);
        if (saving && native.saveOut(saving)) saving = "";
        return out;
      },
      PickFile: pickOne,
      PickPicture: pickOne,
      PickDocument: pickOne,
      PickFiles: () => pick(true),
      SaveFile: async (_title: string, name: string) => (saving = native.savePath(name)),
      Mode: async () => "",
      OpenReportURL: async (url: string) => native.openURL(url),
    },
    runtime: {
      EventsOn(name: string, fn: (...d: unknown[]) => void) {
        listeners.set(name, [...(listeners.get(name) ?? []), fn]);
      },
      BrowserOpenURL: (url: string) => native.openURL(url),
    },
    // Called by the shell. A failure carries the same text the desktop app's would.
    done(n: number, ok: boolean, text: string) {
      const w = waiting.get(n);
      waiting.delete(n);
      if (ok) w?.resolve(text);
      else w?.reject(text);
    },
    emit(name: string, data: string) {
      if (name === "browser:open") return native.openURL(JSON.parse(data) as string); // a plugin's sign-in page
      for (const fn of listeners.get(name) ?? []) fn(JSON.parse(data));
    },
  };
}

// back handles the phone's Back button inside the page; false means the page has nothing left to close.
function back(): boolean {
  const dialog = [...document.querySelectorAll("dialog[open]")].pop() as HTMLDialogElement | undefined;
  if (dialog) {
    if (dialog.dispatchEvent(new Event("cancel", { cancelable: true }))) dialog.close();
    return true;
  }
  const popover = document.querySelector(".popover");
  if (popover) {
    // Sent from where the focus is, so a popover with steps (books, then chapters) goes back one step.
    const from = popover.contains(document.activeElement) ? document.activeElement! : popover;
    from.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    return true;
  }
  const detail = document.querySelector<HTMLElement>(".library-view:not([hidden]) .lib-detail:not([hidden]) .lib-detail-top button");
  if (detail) {
    detail.click();
    return true;
  }
  const sidebar = document.getElementById("rightbar");
  if (sidebar && !sidebar.hidden && !document.documentElement.dataset.fold) { // beside the page on two screens, not over it
    document.querySelector<HTMLElement>(".rrail-toggle")?.click();
    return true;
  }
  // A place's own way back: the store's list and Settings' list of pages.
  const step = document.querySelector<HTMLElement>(".settings:not([hidden]) .settings-section:not([hidden]) .store-back") ?? [...document.querySelectorAll<HTMLElement>(".settings-back")].find((b) => b.checkVisibility());
  if (step) {
    step.click();
    return true;
  }
  // The screen before this one; with none kept (the app has just started), the passage a jump came from.
  if (trailBack()) return true;
  const passage = [...document.querySelectorAll<HTMLElement>(".topbar .passage-back:not([hidden])")].find((b) => !b.closest("[hidden]"));
  if (passage) {
    passage.click();
    return true;
  }
  if (location.hash && !/^#reader(\/|$)/.test(location.hash)) {
    location.hash = "#reader";
    return true;
  }
  return false;
}

// keyboardUp says whether the phone's keyboard is on the screen: something is being typed into, and the page is
// much shorter than it has been at this width. The focus test brings the bar back as soon as a field lets go.
export function keyboardUp(full: number, height: number, typing: boolean): boolean {
  return typing && full - height > 150;
}

const FOCUS_WAIT_MS = 300;

// watchKeyboard marks the page while the keyboard is up, so the bottom bar and tips get out of the way (phone.css).
function watchKeyboard(): void {
  let width = 0, full = 0;
  const typing = () => !!document.activeElement?.matches("textarea, [contenteditable]:not([contenteditable=false]), input:not([type=checkbox], [type=radio], [type=range], [type=button])");
  const look = () => {
    if (window.innerWidth !== width) [width, full] = [window.innerWidth, 0]; // turned
    full = Math.max(full, window.innerHeight);
    document.documentElement.toggleAttribute("data-keyboard", keyboardUp(full, window.innerHeight, typing()));
  };
  window.addEventListener("resize", look);
  // A tap on a button takes the focus before its click arrives. Bringing the bar back at once moves the page
  // under the finger and the click misses, so a change of focus is looked at a moment later.
  const later = () => void setTimeout(look, FOCUS_WAIT_MS);
  document.addEventListener("focusin", later);
  document.addEventListener("focusout", later);
  look();
}

const w = typeof window === "undefined" ? undefined : (window as unknown as Record<string, unknown>);
if (w?.GlossaAndroid) {
  const bridge = mobileBridge(w.GlossaAndroid as Native);
  w.go = { main: { App: bridge.App } };
  w.runtime = bridge.runtime;
  w.glossaMobile = { done: bridge.done, emit: bridge.emit, back, fold: setFold };
  document.documentElement.dataset.phone = "android";
  watchKeyboard();
  watchTrail();
  watchFold((w.GlossaAndroid as Native).fold?.() ?? "");
}
