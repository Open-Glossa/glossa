import { describe, expect, it } from "vitest";
import { nearestSize, swipeOf } from "./touchgestures";

const p = (x: number, y = 300, t = 0) => ({ x, y, t });

describe("touch gestures", () => {
  it("turns on a quick swipe across, and leaves scrolling, selecting and Android's Back alone", () => {
    expect(swipeOf(p(300), p(150, 320, 200), 400)).toBe("next");
    expect(swipeOf(p(100), p(250, 300, 200), 400)).toBe("prev");
    expect(swipeOf(p(10), p(250, 300, 200), 400)).toBeNull(); // from the edge
    expect(swipeOf(p(300), p(150, 450, 200), 400)).toBeNull(); // mostly down
    expect(swipeOf(p(300), p(150, 300, 900), 400)).toBeNull(); // slow
    expect(swipeOf(p(300), p(260, 300, 100), 400)).toBeNull(); // short
  });

  it("steps a pinch through the reading sizes", () => {
    expect([nearestSize(60), nearestSize(112), nearestSize(400)]).toEqual([85, 115, 150]);
  });
});
