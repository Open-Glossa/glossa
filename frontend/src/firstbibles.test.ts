import { expect, test } from "vitest";
import { downloadEach } from "./firstbibles";

test("one Bible that fails does not stop the others", async () => {
  const got: string[] = [];
  const failed = await downloadEach(["a", "b", "c"], async () => {}, async (item) => {
    if (item === "a") throw new Error("offline");
    got.push(item);
  });
  expect({ got, failed }).toEqual({ got: ["b", "c"], failed: ["a"] });
});
