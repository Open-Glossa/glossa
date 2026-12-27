// Documents' New menu, the same on its home page and above the notes: the things made most often first.

import { onPhone } from "./phone";
import { Message, run } from "./api";
import { button, h } from "./dom";
import { icon } from "./icons";
import { entriesFor, refreshConnections, signature, watchMenu } from "./connectionentries";
import { closePopover, openPopover } from "./popover";
import { navigate } from "./state";
import { templateEntry } from "./templates";
import { workChanged } from "./work";
import { NewKind, newChoices } from "./workwords";

const ICON: Record<NewKind, string> = { note: "notes", sermon: "sermon", list: "list", plan: "plan", handwritten: "pen" };

export interface NewActions {
  note(body?: string): void;
  sermon(body?: string): void;
  handwritten(): void;
  folder?: string; // the folder being shown, which new notes and sermons go into
}

// newSermon makes a sermon and opens it.
export async function newSermon(msg: Message, body = "", folderId?: string): Promise<void> {
  const d = await msg.attempt(() => run<{ id: string }>("document.create", { kind: "sermon", body, ...(folderId ? { folder_id: folderId } : {}) }));
  if (!d) return;
  workChanged();
  navigate(`sermons/${d.id}?new`);
}

function open(anchor: HTMLElement, msg: Message, act: NewActions) {
  const run = (kind: NewKind) => {
    closePopover();
    if (kind === "note") act.note();
    else if (kind === "sermon") act.sermon();
    else if (kind === "handwritten") act.handwritten();
    else navigate(kind === "list" ? "lists/new" : "plans/new");
  };
  const body = h("div", { class: "menu-list" }, newChoices(act.folder).map((c) => {
    const b = button("", () => run(c.kind), {});
    b.append(icon(ICON[c.kind]), h("span", {}, c.label));
    return b;
  }));
  if (onPhone()) body.prepend(h("h2", { class: "pop-title" }, "New"));
  body.append(h("div", { class: "menu-sep", role: "separator" }),
    templateEntry(anchor, msg, ["note", "sermon"], (kind, text) => (kind === "note" ? act.note(text) : act.sermon(text))));
  const imports = entriesFor("work", { msg });
  if (imports.length) body.append(h("div", { class: "menu-sep", role: "separator" }));
  for (const [label, fn] of imports) {
    const b = button("", fn, { class: "plugin-entry" });
    b.append(icon("link"), h("span", {}, label));
    body.append(b);
  }
  openPopover(anchor, body, { label: "New", menu: true });
}

// openNewMenu offers imports only from connections that can be used now; it asks again after opening, so
// a connection turned on meanwhile shows up at once.
export function openNewMenu(anchor: HTMLElement, msg: Message, act: NewActions): void {
  const before = signature("work", null);
  open(anchor, msg, act);
  watchMenu("work", null, () => open(anchor, msg, act));
  void refreshConnections().then(() => {
    if (signature("work", null) !== before && document.querySelector(".popover")) { closePopover(true); open(anchor, msg, act); }
  });
}
