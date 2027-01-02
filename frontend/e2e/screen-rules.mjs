// The rules of docs/design.md that a machine can judge, run inside the page by screens.mjs. It returns
// { problems: [[rule, element]], looks: [what the elements look like] }. Elements are named by their tag and classes,
// never by the person's own words, so a finding keeps its name from one run to the next.

export function audit({ phone }) {
  const problems = [];
  const looks = new Set();
  const shown = (e) => {
    const r = e.getBoundingClientRect();
    if (!r.width || !r.height) return false;
    const s = getComputedStyle(e);
    return s.visibility !== "hidden" && s.opacity !== "0" && !e.closest("[inert], .sr-only, [aria-hidden=true]");
  };
  const name = (e) => {
    const own = (x) => x.tagName.toLowerCase() + (typeof x.className === "string" && x.className.trim() ? "." + x.className.trim().split(/\s+/).slice(0, 2).join(".") : "");
    const up = e.parentElement?.closest("[class]");
    return up ? `${own(up)} > ${own(e)}` : own(e);
  };
  const say = (rule, e, extra = "") => problems.push([rule, name(e) + extra]);
  const rgb = (c) => { const m = c.match(/[\d.]+/g)?.map(Number) ?? [0, 0, 0, 0]; return { r: m[0], g: m[1], b: m[2], a: m[3] ?? 1 }; };
  const lum = ({ r, g, b }) => [r, g, b].map((v) => (v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4).reduce((a, v, i) => a + v * [0.2126, 0.7152, 0.0722][i], 0);
  const behind = (e) => {
    for (let x = e; x; x = x.parentElement) {
      const s = getComputedStyle(x);
      if (s.backgroundImage !== "none") return null; // a picture behind: judged by eye
      const c = rgb(s.backgroundColor);
      if (c.a > 0.95) return c;
      if (c.a > 0.05) return null;
    }
    return rgb(getComputedStyle(document.documentElement).backgroundColor);
  };

  if (document.documentElement.scrollWidth > innerWidth + 1) problems.push(["the page scrolls sideways", "page"]);

  for (const e of document.body.querySelectorAll("*")) {
    if (!shown(e) || e.closest("svg, .book-text, .doc-book, .pdf-page, .cover, .book-cover")) continue;
    const s = getComputedStyle(e);
    const own = [...e.childNodes].filter((n) => n.nodeType === 3).map((n) => n.textContent).join("").trim();
    const r = e.getBoundingClientRect();
    looks.add(`${name(e)} ${s.fontSize} ${s.fontWeight} ${s.padding} ${s.display} ${s.color} ${s.backgroundColor}${e.matches("button, summary, h1, h2, h3, label, legend, option") ? " " + e.textContent.replace(/\b(January|February|March|April|May|June|July|August|September|October|November|December|Jan|Feb|Mar|Apr|Jun|Jul|Aug|Sept?|Oct|Nov|Dec|(Sun|Mon|Tues|Wednes|Thurs|Fri|Satur)day)\b/g, "M").replace(/\d+/g, "0").trim().slice(0, 40) : ""}`);

    if (own) {
      const size = parseFloat(s.fontSize), weight = Number(s.fontWeight);
      if (size < 11 && !e.closest("sup, sub")) say("text under 11px", e);
      if (weight < 400) say("text lighter than 400", e);
      if (s.textTransform === "uppercase") say("capitals", e);
      if (own === "?") say("a ? help mark", e);
      if (!e.closest("code, pre, kbd, .mono, [contenteditable=true], input, textarea") && /\bundefined\b|\[object |\bbad_params\b|\bnot_found\b|\bNaN\b|\b[a-z]{3,}_[a-z_]{2,}\b/.test(own)) say("a code where words are expected", e, ` "${own.match(/\bundefined\b|\[object |bad_params|not_found|NaN|[a-z]+_[a-z_]+/)?.[0]}"`);
      const bg = behind(e), fg = rgb(s.color);
      if (bg && fg.a > 0.95 && !e.closest(":disabled, [aria-disabled=true]")) {
        const [hi, lo] = [lum(fg), lum(bg)].sort((a, b) => b - a);
        const need = size >= 24 || (size >= 19 && weight >= 700) ? 3 : 4.5;
        if ((hi + 0.05) / (lo + 0.05) < need) say(`contrast under ${need}:1`, e);
      }
      // Text cut off with no way to see the rest (no tooltip, not a field or scroller).
      if (e.scrollWidth > e.clientWidth + 1 && s.overflowX === "hidden" && s.display !== "inline" && !e.closest("[title]")) say("text cut off", e);
    }

    if (e.matches("button, a[href], input, select, summary, [role=button], [role=menuitem], [role=tab]") && e.type !== "hidden") {
      const inSentence = e.tagName === "A" && e.parentElement && e.parentElement.textContent.trim().length > e.textContent.trim().length + 10;
      const box = e.type === "checkbox" || e.type === "radio";
      const min = box ? 18 : phone ? 44 : 28;
      // A tick box or radio is pressed by its label too.
      const b = box && e.closest("label") ? e.closest("label").getBoundingClientRect() : r;
      if (!inSentence && (b.height < min - 0.5 || b.width < min - 0.5)) say(phone ? "touch target under 44px" : "mouse target under 28px", e);
      if (s.textDecorationLine.includes("underline") && e.closest("dialog, .popover, .menu, [role=menu], .sheet")) say("underlined link in a popover or sheet", e);
    }
  }

  for (const e of document.querySelectorAll("[role=menu] [aria-haspopup], .popover [aria-haspopup]")) if (shown(e)) say("a menu that opens another menu", e);

  const views = [...document.querySelectorAll("dialog[open], .view")].filter(shown);
  for (const v of views) {
    const main = [...v.querySelectorAll("button.primary")].filter((b) => shown(b) && (v.matches("dialog") || !b.closest("dialog")));
    if (main.length > 1) say("more than one main button", v);
  }
  return { problems, looks: [...looks] };
}
