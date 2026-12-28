import { describe, expect, it } from "vitest";
import { Screen, Trail, routeOf } from "./phonetrail";

const at = (route: string, tab = "", jumps = 0): Screen => ({ route, tab, jumps });
const walk = (t: Trail, gone: string[] = []) => {
  const seen: string[] = [];
  while (t.back((s) => (gone.includes(s.tab) ? false : (seen.push(s.route + s.tab), true))));
  return seen;
};

describe("Back on a phone", () => {
  it("returns through the screens, passing over closed tabs", () => {
    const t = new Trail();
    for (const s of [at("#reader", "bible"), at("#documents"), at("#notes"), at("#reader", "note"), at("#reader", "book"), at("#library")]) t.visit(s);
    expect(walk(t, ["book"])).toEqual(["#readernote", "#notes", "#documents", "#readerbible"]);
  });

  it("counts a page's own way back as going back", () => {
    const t = new Trail();
    for (const s of [at("#documents"), at("#notes"), at("#documents")]) t.visit(s);
    expect(walk(t)).toEqual([]);
  });

  it("keeps a passage jump from Search apart from the passage left", () => {
    const t = new Trail();
    for (const s of [at("#reader", "b"), at("#search"), at("#reader", "b", 1)]) t.visit(s);
    expect(walk(t)).toEqual(["#search", "#readerb"]);
  });

  it("names the Reader's addresses as one screen", () => {
    expect([routeOf(""), routeOf("#passage/Rom.8"), routeOf("#settings/model"), routeOf("#notes/x")]).toEqual(["#reader", "#reader", "#settings", "#notes/x"]);
  });
});
