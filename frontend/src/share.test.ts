import { describe, expect, it } from "vitest";
import { saveShared } from "./share";

describe("what other apps share", () => {
  it("becomes a note for text and library books for files", async () => {
    const calls: [string, unknown][] = [];
    const call = async <T>(id: string, params?: unknown) => {
      calls.push([id, params]);
      return (id === "note.create" ? { id: "n1" } : { summary: "1 book added.", added: 1, errors: null }) as T;
    };
    const saved = await saveShared([{ kind: "text", title: "", text: "https://example.org" }, { kind: "file", name: "a.epub", path: "/c/a.epub" }], call);
    expect(calls).toEqual([["note.create", { body: "https://example.org" }], ["library.add", { paths: ["/c/a.epub"] }]]);
    expect(saved).toMatchObject({ view: "library", count: 2 });
  });
});
