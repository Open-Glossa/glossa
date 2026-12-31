// The week's appointed readings at the top of Sermons (lectionary.week): each day with its readings to
// open, and one button that starts a sermon with those passages attached. Plugins give the readings; with
// none turned on there is no card.

import { Message, Ref, run } from "./api";
import { button, clear, h } from "./dom";
import { icon } from "./icons";
import { friendlyDate } from "./planwords";
import { loadPref, navigate, savePref, setPassage } from "./state";

interface Reading { text: string; passages?: Ref[] }
interface Day { date: string; name: string; sunday: boolean; readings: Reading[] }
interface Week { source: string; label?: string; start: string; end: string; days: Day[] }
interface Sources { on: boolean; sources: { key: string; name: string }[]; problems?: string[] }

const SOURCE_KEY = "glossa.lectionary";

export function lectionaryCard(msg: Message, startSermon: (title: string, passages: string[]) => void) {
  const el = h("section", { class: "lectionary", "aria-label": "Readings for the week" });
  let date = ""; // a day of the week shown; "" is this week
  let seq = 0;

  async function refresh() {
    const n = ++seq;
    const got = await msg.attempt(() => run<Sources>("lectionary.sources"));
    if (!got || n !== seq) return;
    el.hidden = !got.on;
    if (!got.on) return clear(el);
    const source = got.sources.find((x) => x.key === loadPref(SOURCE_KEY, "")) ?? got.sources[0];
    const problems = (got.problems ?? []).map((p) => h("p", { class: "hint" }, p));
    if (!source) {
      return clear(el, problems, h("p", { class: "hint" }, "No lectionary yet. ",
        button("Choose your lectionary folder…", () => navigate("plugins"), { class: "link" })));
    }
    const w = await msg.attempt(() => run<Week>("lectionary.week", { source: source.key, ...(date ? { date } : {}) }));
    if (!w || n !== seq) return;
    draw(w, got, problems);
  }

  // step moves a week back or on from the one shown; the focus stays on the button used.
  async function step(w: Week, days: number, name: string) {
    const d = new Date(`${w.end}T12:00:00Z`);
    d.setUTCDate(d.getUTCDate() + days);
    date = d.toISOString().slice(0, 10);
    await refresh();
    el.querySelector<HTMLElement>(`[data-step="${name}"]`)?.focus();
  }

  function draw(w: Week, got: Sources, problems: HTMLElement[]) {
    const arrow = (name: "prev" | "next", label: string, days: number) => {
      const b = button("", () => void step(w, days, name), { class: "ghost-btn", "aria-label": label, title: label, "data-step": name });
      b.append(icon(name));
      return b;
    };
    // The Sunday first: it is what most people come for.
    const days = [...w.days.filter((d) => d.sunday), ...w.days.filter((d) => !d.sunday)];
    const many = got.sources.length > 1;
    const which = h("select", { "aria-label": "Lectionary" }, got.sources.map((x) => h("option", { value: x.key, selected: x.key === w.source }, x.name)));
    which.addEventListener("change", () => { savePref(SOURCE_KEY, which.value); void refresh(); });
    clear(el,
      h("div", { class: "lectionary-head" }, arrow("prev", "The week before", -7),
        h("h2", { "aria-live": "polite" }, [`Week to ${friendlyDate(w.end)}`, w.label].filter(Boolean).join(" · ")),
        arrow("next", "The week after", 7),
        date ? button("This week", () => { date = ""; void refresh(); }, { class: "link" }) : null,
        many ? which : h("span", { class: "hint" }, got.sources[0].name)),
      problems,
      days.length ? h("ul", {}, days.map(day)) : h("p", { class: "hint" }, "No readings for this week."));
  }

  function day(d: Day): HTMLElement {
    const passages = d.readings.flatMap((r) => r.passages?.map((p) => p.display) ?? []);
    return h("li", { class: d.sunday ? "lectionary-sunday" : "" },
      h("div", { class: "lectionary-day" }, h("strong", {}, d.name), h("span", { class: "hint" }, friendlyDate(d.date))),
      h("div", { class: "lectionary-readings" }, d.readings.map((r) => {
        const first = r.passages?.[0];
        return first
          ? button(r.text, () => { setPassage(first.display, first); navigate("reader"); }, { class: "link", title: `Open ${first.display}` })
          : h("span", {}, r.text);
      })),
      button("Start sermon", () => startSermon(d.name, passages), { "aria-label": `Start a sermon for ${d.name}` }));
  }

  return { el, refresh };
}
