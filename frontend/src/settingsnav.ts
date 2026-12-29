// The logic behind the Settings page list: the pages listed, the pages reached from one of them, and where the
// addresses of pages that have since been merged now lead. Pure, so it is tested without the interface.

// The list, in order. Every other page is reached from one of these.
export const NAV: [string, string][] = [
  ["appearance", "Appearance"], ["reading", "Reading"], ["books", "Books and Bibles"], ["library", "Your library"],
  ["sync", "Sync"], ["model", "Assistant"], ["privacy", "Privacy"], ["plugins", "Plugins"], ["about", "About"],
];

// A page reached from a row on another page: it keeps that entry marked and leads back to it.
export const PARENT: Record<string, string> = {
  online: "books",
  storage: "library", export: "library", import: "library", logos: "library",
  commands: "about",
  "plugins-browse": "plugins", apps: "plugins",
};

// Addresses that used to be pages of their own. Each is now a section of another page.
export const MERGED: Record<string, string> = {
  writing: "reading", sidebar: "reading",
  search: "books", freebooks: "books", citations: "books",
  data: "library",
  updates: "about",
};

// parentOf: the listed page a page belongs to; a listed page is its own. Each plugin's page is under Plugins.
export function parentOf(page: string): string {
  if (page.startsWith("plugin-")) return "plugins";
  return PARENT[page] ?? page;
}

// target: the page an address opens, and the section of it to show. "connections" is a page removed long ago.
export function target(address: string): { page: string; section?: string } {
  if (address === "connections") return { page: "plugins" };
  const page = MERGED[address];
  return page ? { page, section: address } : { page: address };
}
