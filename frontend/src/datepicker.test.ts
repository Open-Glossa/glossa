import { describe, expect, it } from "vitest";
import { parseDate } from "./datepicker";

describe("parseDate", () => {
  it("reads the ways a date is typed, and refuses what is not one", () => {
    const today = "2026-12-31";
    for (const [text, want] of [
      ["2027-02-14", "2027-02-14"], ["14 Feb 2027", "2027-02-14"], ["Sunday, February 14th, 2027", "2027-02-14"],
      ["14 February", "2027-02-14"], ["Dec 31", "2026-12-31"], ["2/14/27", "2027-02-14"], ["31 February 2027", ""], ["soon", ""],
    ]) expect(parseDate(text, today, false), text).toBe(want);
    expect(parseDate("3/4/2027", today, true)).toBe("2027-04-03");
    expect(parseDate("3/4/2027", today, false)).toBe("2027-03-04");
  });
});
