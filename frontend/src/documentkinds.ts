// The kinds of things in Documents: the list on its home page (views/documents.ts) and in its column (views/work.ts),
// how many of each there are, and the way back to the home page on a phone.

import { Message, run } from "./api";
import { h } from "./dom";
import { icon } from "./icons";
import { navigate } from "./state";

export const DOCUMENT_KINDS = [
  { view: "notes", label: "Notes", icon: "notes" },
  { view: "sermons", label: "Sermons", icon: "sermon" },
  { view: "highlights", label: "Highlights", icon: "highlight" },
  { view: "lists", label: "Lists", icon: "list" },
  { view: "plans", label: "Reading plans", icon: "plan" },
];

export const DOCUMENT_EXTRAS = [
  { view: "reports", label: "Reports", icon: "report" },
  { view: "templates", label: "Templates", icon: "copy" },
  { view: "bin", label: "Bin", icon: "bin" },
];

// highlight.list returns this many at most, so a full answer is shown as "500+".
const MOST_HIGHLIGHTS = 500;

// kindCounts is how many of each kind there are, as shown beside its name. A kind that cannot be read is left blank.
export async function kindCounts(msg: Message): Promise<Record<string, string>> {
  const [notes, sermons, highlights, lists, plans] = await Promise.all([
    msg.attempt(() => run<{ bible_books: { count: number }[]; library_books: { count: number }[]; free: number }>("note.sources")),
    msg.attempt(() => run<unknown[]>("document.list", {})),
    msg.attempt(() => run<unknown[]>("highlight.list", { limit: MOST_HIGHLIGHTS })),
    msg.attempt(() => run<unknown[]>("list.list")),
    msg.attempt(() => run<unknown[]>("plan.list")),
  ]);
  const out: Record<string, string> = {};
  if (notes) out.notes = String(notes.free + [...notes.bible_books, ...notes.library_books].reduce((n, b) => n + b.count, 0));
  if (sermons) out.sermons = String(sermons.length);
  if (highlights) out.highlights = highlights.length >= MOST_HIGHLIGHTS ? `${MOST_HIGHLIGHTS}+` : String(highlights.length);
  if (lists) out.lists = String(lists.length);
  if (plans) out.plans = String(plans.length);
  return out;
}

// documentsBack is the arrow beside a heading on a phone, back to Documents' home page.
export function documentsBack(): HTMLElement {
  return h("button", { type: "button", class: "icon-btn docs-back phone-only", "aria-label": "Back to Documents", onclick: () => navigate("documents") }, icon("prev"));
}
