import { describe, expect, it } from "vitest";
import { syncPlaces } from "./sync";

describe("where the synced copy can be kept", () => {
  const plugins = [{ id: "foldersync", name: "Folder sync" }, { id: "googledrive", name: "Google Drive sync" }];
  it("offers a folder or Google Drive on a computer", () => {
    expect(syncPlaces(plugins, false)).toEqual([{ id: "", label: "A folder" }, { id: "googledrive", label: "Google Drive" }]);
  });
  it("offers only what needs no folder on a phone", () => {
    expect(syncPlaces(plugins, true)).toEqual([{ id: "googledrive", label: "Google Drive" }]);
    expect(syncPlaces([plugins[0]], true)).toEqual([]);
  });
});
