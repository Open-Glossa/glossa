import { expect, test } from "vitest";
import { wordName } from "./usage";

test("a repeated word with no lemma is still named", () => {
  expect(wordName({ strong: "G1344", lemma: "δικαιόω" })).toBe("δικαιόω");
  expect(wordName({ strong: "G1344", translit: "dikaioō" })).toBe("dikaioō");
  expect(wordName({ strong: "G1344" })).toBe("G1344");
});
