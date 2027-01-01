// What a student reaches for on a passage: who said it, where else the Gospels tell it, and notes from a .leaf file.
// Runs in the real app on the scratch library.

import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const LEAF = 'v11n eng\nby source:tester\ntitle "E2E leaf notes"\n@JHN.3.16\n  note:\n    Loved.\n';

export default [
  {
    row: "Search by speaker, then open the same story in another Gospel",
    shot: "gospels.png",
    async run(t) {
      const { page } = t;
      await page.evaluate(() => { location.hash = "#search"; });
      await page.locator("#search-q:visible").fill("light");
      await page.locator(".view.sq:visible button[aria-expanded]").first().click();
      const who = page.getByPlaceholder("e.g. Jesus, Paul, Ruth").first();
      await who.fill("Jesus");
      await who.press("Enter");
      await page.getByText(/where Jesus speaks/).first().waitFor({ timeout: 15000 });

      await who.fill("");
      await who.press("Enter");
      await page.locator("#search-q:visible").fill("Mark 6:30-44");
      await page.locator("#search-q:visible").press("Enter");
      await page.getByText("Mark 6:30-44", { exact: true }).last().click();
      const gospels = page.locator("[data-part=gospels]:visible");
      await page.waitForFunction(() => location.hash.startsWith("#reader"), null, { timeout: 10000 });
      if (!await gospels.count()) await page.evaluate(() => document.dispatchEvent(new Event("glossa:study-tools")));
      await gospels.getByRole("button", { name: "Matthew 14:13-21" }).click();
      await gospels.getByRole("button", { name: "Mark 6:30-44" }).waitFor({ timeout: 10000 });
      await t.shot("gospels.png");
    },
  },
  {
    row: "A .leaf file chosen with Add books is installed as notes on its passages, not refused as a book",
    shot: "leaf-add.png",
    async run(t) {
      const { page, app } = t;
      const path = join(mkdtempSync(join(tmpdir(), "leaf-")), "john.leaf");
      writeFileSync(path, LEAF);
      const ids = async () => (await app.run("bible.modules", { kind: "commentary" })).map((m) => m.id);
      const before = await ids();
      try {
        await page.evaluate((p) => {
          window.go.main.App.PickFiles = async () => [p];
          location.hash = "#library";
        }, path);
        await page.getByRole("button", { name: "Add books" }).first().click();
        // On a computer the button opens a menu of Files or Folder.
        const files = page.getByRole("menuitem", { name: /files/i });
        if (await files.count()) await files.first().click();
        await page.getByText("Installed E2E leaf notes").waitFor({ timeout: 30000 });
        await t.shot("leaf-add.png");
      } finally {
        for (const id of (await ids()).filter((x) => !before.includes(x))) await app.run("bible.remove", { module: id });
      }
    },
  },
];
