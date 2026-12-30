import { describe, expect, it } from "vitest";
import { editable, otherSide, paneMenuItems, tabMenuItems } from "./tabmenuwords";

describe("the tab's right-click menu", () => {
  it("offers duplicate, close, reopen and the moves, in order", () => {
    expect(tabMenuItems({ tabs: 3, canReopen: true, canMove: true, canLeft: true, canRight: true }).map((i) => i.id)).toEqual(["duplicate", "close", "close-others", "reopen", "move-left", "move-right", "move-side"]);
  });
  it("turns off what does not apply", () => {
    const off = (s: Parameters<typeof tabMenuItems>[0]) => tabMenuItems(s).filter((i) => i.disabled).map((i) => i.id);
    expect(off({ tabs: 1, canReopen: false, canMove: false, canLeft: false, canRight: false })).toEqual(["close-others", "reopen", "move-left", "move-right", "move-side"]);
    expect(off({ tabs: 2, canReopen: true, canMove: true, canLeft: true, canRight: true })).toEqual([]);
    expect(off({ tabs: 2, canReopen: true, canMove: true, canLeft: true, canRight: true, duplicate: "A New tab page has nothing to copy." })).toEqual(["duplicate"]);
  });
});

describe("the pane's right-click menu", () => {
  it("has a new tab, Duplicate tab and Close tab, with unique ids", () => {
    const items = paneMenuItems();
    expect(items.map((i) => i.id)).toEqual(["new-tab", "duplicate", "close"]);
  });
});

describe("otherSide", () => {
  it("takes the next pane and wraps round", () => {
    expect(otherSide(["a", "b", "c"], "a")).toBe("b");
    expect(otherSide(["a", "b", "c"], "c")).toBe("a");
  });
  it("has none with a single pane", () => {
    expect(otherSide(["a"], "a")).toBeNull();
  });
});

describe("editable", () => {
  it("is false without an element", () => {
    expect(editable(null)).toBe(false);
  });
});
