import { describe, expect, it } from "vitest";
import { keyboardUp, mobileBridge } from "./mobile";

describe("the phone bridge", () => {
  it("gives each answer to the call that asked, in any order", async () => {
    const sent: number[] = [];
    const b = mobileBridge({ call: (n) => sent.push(n), openURL: () => {}, pick: () => {}, savePath: () => "", saveOut: () => false });
    const first = b.App.Run("a", "{}");
    const second = b.App.Run("b", "{}");
    b.done(sent[1], false, "not_found: no b");
    b.done(sent[0], true, "1");
    await expect(first).resolves.toBe("1");
    await expect(second).rejects.toBe("not_found: no b");
  });

  it("chooses files, and hands over a saved file once a command has written it", async () => {
    let written = false;
    const out: string[] = [];
    const b = mobileBridge({
      call: (n, id) => { written = id === "export.data"; b.done(n, true, "{}"); }, openURL: () => {},
      pick: (n, many) => b.done(n, true, many ? '["/c/a.epub","/c/b.pdf"]' : "[]"),
      savePath: (name) => `/c/${name}`, saveOut: (path) => written && !!out.push(path),
    });
    expect(await b.App.PickFiles()).toEqual(["/c/a.epub", "/c/b.pdf"]);
    expect(await b.App.PickFile()).toBe(""); // cancelled
    expect(await b.App.SaveFile("Save", "x.zip")).toBe("/c/x.zip");
    await b.App.Run("app.info", "{}");
    expect(out).toEqual([]);
    await b.App.Run("export.data", "{}");
    await b.App.Run("export.data", "{}");
    expect(out).toEqual(["/c/x.zip"]);
  });
});

it("counts the keyboard as up only while something is typed into", () => {
  expect(keyboardUp(842, 500, true)).toBe(true);
  expect(keyboardUp(842, 500, false)).toBe(false);
  expect(keyboardUp(842, 790, true)).toBe(false);
});

it("opens a plugin's sign-in page in the phone's browser", () => {
  const opened: string[] = [];
  const b = mobileBridge({ call: () => {}, openURL: (u) => opened.push(u), pick: () => {}, savePath: () => "", saveOut: () => false });
  b.emit("browser:open", JSON.stringify("https://accounts.google.com/o/oauth2/v2/auth?x=1"));
  expect(opened).toEqual(["https://accounts.google.com/o/oauth2/v2/auth?x=1"]);
});
