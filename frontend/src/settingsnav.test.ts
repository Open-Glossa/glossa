import { describe, expect, it } from "vitest";
import { MERGED, NAV, PARENT, parentOf, target } from "./settingsnav";

const listed = NAV.map(([id]) => id);

describe("Settings pages", () => {
  it("keeps every other page, and every plugin's own page, under a listed one", () => {
    for (const parent of Object.values(PARENT)) expect(listed).toContain(parent);
    expect(parentOf("storage")).toBe("library");
    expect(parentOf("plugin-any")).toBe("plugins");
    expect(parentOf("privacy")).toBe("privacy");
  });

  it("sends the address of a merged page to its section", () => {
    for (const page of Object.values(MERGED)) expect(listed).toContain(page);
    expect(target("freebooks")).toEqual({ page: "books", section: "freebooks" });
    expect(target("data")).toEqual({ page: "library", section: "data" });
    expect(target("sync")).toEqual({ page: "sync" });
    expect(target("connections")).toEqual({ page: "plugins" });
  });
});
