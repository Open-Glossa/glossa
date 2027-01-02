// Plans: the reading plans you follow (today's reading, catching up, progress), and a short form to
// start a new one. Everything beyond the plan and the start date is under More options.

import { saveLabel } from "../phone";
import { documentsBack } from "../documentkinds";
import { icon } from "../icons";
import { actionMenu, emptyState, moreButton } from "../work";
import { openExport } from "../printexport";
import { closePopover } from "../popover";
import { ItemSummary, Message, run } from "../api";
import { button, clear, field, h, select } from "../dom";
import { binned } from "../deletenotice";
import { chip } from "../controls";
import { todayBlock, openReading } from "../plancard";
import { followLectionary, lectionaries, planDays } from "../lectionary";
import {
  DayInfo, PlanInfo, TemplateInfo, TodayInfo, WEEKDAYS, finishText, friendlyDate, handDays, isoDate, progressText,
  readingText, splitList,
} from "../planwords";

const OWN = "own";
const LECTIONARY = "lectionary:"; // the value of a lectionary in the list of plans
const TURN_ON = "lectionaries-off"; // offered while there is none to follow

interface BookPart {
  item_id: string;
  title: string;
  from: number;
  to: number;
}

export function plansView() {
  const msg = new Message();
  const list = h("div", { class: "plan-list" });
  const startBox = h("div", {});
  let templates: TemplateInfo[] = [];
  let books: ItemSummary[] = [];
  let readings: { key: string; name: string }[] = []; // the lectionaries a plan can follow
  let open: string | null = null; // the plan whose days are listed
  let none = false; // there are no plans yet

  const newBtn = h("button", { type: "button", class: "new-btn" }, icon("plus"), h("span", {}, "New"));
  const startSection = h("section", { "aria-label": "Start a plan", hidden: true }, h("h2", {}, "Start a plan"), startBox);
  const el = h("div", { class: "view work-view plans-view" },
    h("div", { class: "work-head" }, documentsBack(), h("div", { class: "work-heading" }, h("h1", { class: "work-h1" }, "Reading plans")), newBtn),
    msg.el, startSection, h("section", { "aria-label": "Your plans" }, list));

  // The form for a new plan shows when New is pressed; its button is then the main one.
  function showForm(on: boolean) {
    startSection.hidden = !on;
    newBtn.hidden = on || none;
    void refresh(); // while the form is open, its button is the main one
  }
  function startNew() {
    showForm(true);
    startBox.querySelector("select")?.focus();
  }
  newBtn.addEventListener("click", startNew);

  async function show() {
    if (templates.length === 0) templates = (await msg.attempt(() => run<TemplateInfo[]>("plan.templates"))) ?? [];
    const l = await lectionaries();
    const offered = l.plans ? l.sources : [];
    // The form is drawn again when the lectionaries on offer change, unless it is being filled in.
    if (startBox.childElementCount === 0 || (startSection.hidden && JSON.stringify(offered) !== JSON.stringify(readings))) {
      readings = offered;
      renderStart();
    }
    await refresh();
    // #plans/new, from Documents' New menu.
    if (location.hash === "#plans/new") {
      history.replaceState(null, "", "#plans");
      startNew();
    }
  }

  // Marking or unmarking a day changes the finish date, so the green "Started … finishing …" line is cleared.
  function dayChanged() {
    if (msg.el.classList.contains("ok")) msg.clear();
    void refresh();
  }

  async function refresh() {
    const [plans, today] = await Promise.all([
      msg.attempt(() => run<PlanInfo[]>("plan.list")),
      msg.attempt(() => run<TodayInfo[]>("plan.today", {})),
    ]);
    if (!plans) return;
    const stands = new Map((today ?? []).map((t) => [t.plan.id, t]));
    none = plans.length === 0;
    newBtn.hidden = none || !startSection.hidden; // with no plans, the empty page has the one button
    // One button stands out: "Mark done" on the first plan with today still to read.
    const first = plans.find((p) => { const d = stands.get(p.id)?.today; return d && !d.done; });
    clear(list, plans.length === 0
      ? emptyState("plan", "No reading plans yet", "Pick one and read a little each day.", button("Start a plan", startNew, { class: "primary" }))
      : plans.map((p) => planCard(p, stands.get(p.id), p === first)));
  }

  function planCard(p: PlanInfo, t: TodayInfo | undefined, lead: boolean): HTMLElement {
    const days = h("div", {});
    const menu = moreButton(`More for ${p.name}`, (anchor) => actionMenu(anchor, `More for ${p.name}`, [
      [open === p.id ? "Hide days" : "Show all days", () => { closePopover(); void toggleDays(p); }],
      p.behind === 0 && !p.finished && p.template !== "dated" ? ["Reschedule from today", () => { closePopover(); void reschedule(p); }] : null,
      [saveLabel(), () => { closePopover(); openExport({ title: p.name, sources: [{ kind: "plan", id: p.id }] }); }],
      "-",
      ["Delete", () => { closePopover(); void remove(p); }, "danger"],
    ]));
    // Today comes first; how far along the plan is follows it; everything else is under ⋯.
    const card = h("article", { class: "card plan", "aria-label": p.name },
      h("div", { class: "plan-head" },
        h("h3", {}, p.name),
        p.behind > 0 ? h("span", { class: "badge warn" }, `${p.behind} behind`) : p.finished ? h("span", { class: "badge ok" }, "Finished") : null,
        menu),
      t ? todayBlock(t, { msg, changed: dayChanged, headline: false, quiet: !lead || !startSection.hidden }) : null,
      h("progress", { max: p.days, value: p.days_done, "aria-label": `${p.name}: ${progressText(p)}` }),
      h("p", { class: "hint" }, progressText(p), p.finish || p.finished ? " · " : "", finishText(p),
        p.weekdays.length < 7 ? ` · reads ${p.weekdays.join(", ")}` : ""),
      open === p.id ? button("Hide days", () => toggleDays(p), { "aria-expanded": "true" }) : null,
      days);
    if (open === p.id) void fillDays(p, days);
    return card;
  }

  async function toggleDays(p: PlanInfo) {
    open = open === p.id ? null : p.id;
    await refresh();
  }

  async function fillDays(p: PlanInfo, into: HTMLElement) {
    const ds = await msg.attempt(() => run<DayInfo[]>("plan.days", { plan_id: p.id }));
    if (!ds) return;
    clear(into, h("table", { class: "plan-days" },
      h("caption", { class: "sr-only" }, `Days of ${p.name}`),
      h("thead", {}, h("tr", {}, ["Day", "Date", "Reading", "Done"].map((c) => h("th", { scope: "col" }, c)))),
      h("tbody", {}, ds.map((d) => h("tr", { class: d.done ? "done" : "" },
        h("td", {}, String(d.day)), h("td", { class: "plan-date" }, friendlyDate(d.date)),
        h("td", {}, d.readings.map((r) => button(r.ref, () => void msg.attempt(() => openReading(r)), { class: "link", title: `Open ${readingText(d)}` }))),
        h("td", {}, h("input", {
          type: "checkbox", class: "tick-input", checked: d.done, "aria-label": `Day ${d.day}, ${readingText(d)}: read`,
          onchange: async (e: Event) => {
            const on = (e.target as HTMLInputElement).checked;
            const ok = await msg.attempt(() => on ? run("plan.mark", { plan_id: p.id, days: [d.day] }) : run("plan.unmark", { plan_id: p.id, day: d.day }));
            if (ok !== undefined) dayChanged();
          },
        })))))));
  }

  async function reschedule(p: PlanInfo) {
    if ((await msg.attempt(() => run("plan.reschedule", { plan_id: p.id }))) !== undefined) {
      msg.ok(`${p.name}: the days left now start today.`);
      refresh();
    }
  }

  async function remove(p: PlanInfo) {
    if ((await msg.attempt(() => run("plan.delete", { id: p.id }))) !== undefined) {
      if (open === p.id) open = null;
      refresh();
      binned(msg, p.name, () => run("bin.restore", { kind: "plan", id: p.id }), refresh);
    }
  }

  // Starting a plan ---------------------------------------------------------------------------------

  function renderStart() {
    const choice = select([...templates.map((t): [string, string] => [t.id, t.name]), ...readings.map((r): [string, string] => [LECTIONARY + r.key, `Lectionary: ${r.name}`]),
      ...(readings.length ? [] : [[TURN_ON, "Follow a church lectionary…"] as [string, string]]), [OWN, "Your own plan…"]],
      templates[0]?.id ?? OWN, { "aria-describedby": "plan-about" });
    const about = h("p", { class: "hint", id: "plan-about", "aria-live": "polite" });
    const start = h("input", { type: "date", value: isoDate(new Date()), required: true });

    const own = h("textarea", { rows: 3, placeholder: "e.g. Mark, Romans 1-8, Psalm 23" });
    const ownField = field("What to read", own, "Books or passages, in order, separated by commas.");
    const name = h("input", { type: "text", placeholder: "Plan name" });
    const days = h("input", { type: "number", min: 1, max: 3660, placeholder: "e.g. 30" });
    const end = h("input", { type: "date" });
    const weekdays = WEEKDAYS.map(([v, label]) => ({ v, label, el: chip({ label, value: v, checked: true }) }));
    const byHand = h("textarea", { rows: 4, placeholder: "John 1; Psalm 23\nJohn 2\nRomans 8" });
    const parts: BookPart[] = [];
    const partList = h("ul", { class: "book-parts" });
    const bookSel = select([["", "Choose a library book…"]], "", { "aria-label": "Library book" });
    const from = h("input", { type: "number", min: 1, placeholder: "first section", "aria-label": "First section" });
    const to = h("input", { type: "number", min: 1, placeholder: "last section", "aria-label": "Last section" });

    const form = h("form", { class: "card plan-start", "aria-label": "Start a plan" });
    const mine = () => choice.value === OWN;

    function layout() {
      if (choice.value === TURN_ON) { // lectionaries are a plugin, off until wanted
        choice.value = templates[0]?.id ?? OWN;
        showForm(false);
        location.hash = "#settings/plugin-lectionaries";
      }
      const t = templates.find((x) => x.id === choice.value);
      const follows = choice.value.startsWith(LECTIONARY);
      about.textContent = follows ? "A year of its appointed readings, each on its own date."
        : t ? `${t.days} days. ${t.description}` : "Choose books or passages, and how long you want to take.";
      more.hidden = follows; // the lectionary sets the days
      ownField.hidden = !mine();
      byHandField.hidden = !mine();
      bookBox.hidden = !mine();
      nameField.hidden = false;
    }
    const byHandField = field("Or list the days by hand", byHand, "One day a line; separate readings with a semicolon. Used instead of the box above.");
    const nameField = field("Name (optional)", name);
    const bookBox = h("div", { class: "field" },
      h("strong", {}, "Library books"),
      h("div", { class: "row wrap" }, bookSel, from, to, button("Add", addPart)),
      h("small", { class: "hint" }, "Sections are read after the passages, not when you list the days by hand. Leave the numbers empty for the whole book."), partList);

    async function loadBooks() {
      const r = await msg.attempt(() => run<{ items: ItemSummary[] }>("library.items", { limit: 200 }));
      books = (r?.items ?? []).filter((it) => it.kind !== "bible" && it.status === "online");
      clear(bookSel, h("option", { value: "" }, books.length ? "Choose a library book…" : "No library books"),
        books.map((b) => h("option", { value: b.id }, b.title || "Untitled")));
    }
    function addPart() {
      const b = books.find((x) => x.id === bookSel.value);
      if (!b) return;
      parts.push({ item_id: b.id, title: b.title, from: Number(from.value) || 0, to: Number(to.value) || 0 });
      from.value = to.value = "";
      renderParts();
    }
    function renderParts() {
      clear(partList, parts.map((p, i) => h("li", {}, `${p.title || "Untitled"}`,
        p.from || p.to ? ` (sections ${p.from || 1}–${p.to || "end"})` : " (whole book)", " ",
        button("Remove", () => { parts.splice(i, 1); renderParts(); }, { "aria-label": `Remove ${p.title}` }))));
    }

    const more = h("details", { class: "more" }, h("summary", {}, "More options"),
      nameField,
      h("div", { class: "row wrap end" },
        field("Number of days", days, mine() ? "Default: one chapter a day." : "Changes the length of the plan."),
        field("Or finish on", end)),
      h("fieldset", { class: "weekdays" }, h("legend", {}, "Days to read"),
        h("div", { class: "row wrap" }, weekdays.map((w) => w.el))),
      byHandField, bookBox);

    form.append(field("Plan", choice), about, field("Start date", start), more,
      h("div", { class: "row" }, h("button", { type: "submit", class: "primary" }, "Start plan"), button("Cancel", () => { showForm(false); newBtn.focus(); })));
    clear(startBox, form);
    choice.addEventListener("change", layout);
    layout();
    void loadBooks();

    form.addEventListener("submit", async (e) => {
      e.preventDefault();
      const picked = choice.value.startsWith(LECTIONARY) ? WEEKDAYS.map(([v]) => v) : weekdays.filter((w) => w.el.querySelector("input")!.checked).map((w) => w.v);
      if (picked.length === 0) {
        msg.error(new Error("bad_params: choose at least one day of the week to read on"));
        return;
      }
      const p: Record<string, unknown> = { start: start.value };
      let left = 0; // lectionary readings a plan cannot hold
      if (name.value.trim()) p.name = name.value.trim();
      if (picked.length < 7) p.weekdays = picked;
      if (days.value) p.days = Number(days.value);
      if (end.value) p.end = end.value;
      if (mine()) {
        const hand = handDays(byHand.value);
        if (hand.length > 0) {
          p.manual = hand;
          delete p.days;
          delete p.end;
        } else {
          p.ranges = splitList(own.value);
          if (parts.length) p.books = parts.map(partParams);
        }
      } else if (choice.value.startsWith(LECTIONARY)) {
        const key = choice.value.slice(LECTIONARY.length);
        const found = await msg.attempt(() => planDays(key, start.value));
        if (!found) return;
        const manual = found.days;
        left = found.left;
        if (!manual.length) return msg.info("That lectionary lists no readings for the year from that date.");
        for (const k of Object.keys(p)) if (k !== "start" && k !== "name") delete p[k];
        p.manual = manual;
        p.name = p.name ?? readings.find((r) => r.key === key)?.name;
      } else {
        p.template = choice.value;
      }
      const made = await msg.attempt(() => run<PlanInfo>("plan.create", p));
      if (made) {
        if (choice.value.startsWith(LECTIONARY)) followLectionary(choice.value.slice(LECTIONARY.length));
        msg.ok(`Started ${made.name}: ${made.days} days, finishing ${friendlyDate(made.finish ?? "")}.${left ? " Readings from the Apocrypha are not in it: plans can't hold those yet." : ""}`);
        open = null;
        showForm(false);
        refresh();
      }
    });
  }

  return { el, show };
}

function partParams(p: BookPart) {
  return { item_id: p.item_id, ...(p.from ? { from: p.from } : {}), ...(p.to ? { to: p.to } : {}) };
}
