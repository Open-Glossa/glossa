import { expect, test } from "vitest";
import { splitAt } from "./fold";

test("the page splits at a hinge only when both sides have room", () => {
  const duo = { dir: "v" as const, start: 543, end: 571 };
  expect(splitAt(duo, 1114, 705)).toEqual(duo);
  expect(splitAt(duo, 720, 1114)).toBeNull(); // not yet turned with the screen
  expect(splitAt({ dir: "h", start: 420, end: 420 }, 673, 500)).toBeNull(); // the keyboard is up
  expect(splitAt(null, 1114, 705)).toBeNull();
});
