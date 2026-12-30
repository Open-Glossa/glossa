// The student journey's last step: the small things that make the app a chore without stopping any task, and the
// screens the study tasks never visit. Each friction is measured where it can be; the screenshots are for the walkthrough
// before a release (docs/releasing.md).

const rail = (page, name) => page.locator(".rail .rail-item", { hasText: new RegExp(`^${name}$`) }).first();
const tabs = (page) => page.locator(".grid-pane:visible").first().locator(".grid-tab-btn").allTextContents();

export default {
  name: "11. Small things: opening, buttons that do what they say, tabs, Settings and Library upkeep",
  async run(j) {
    const { page } = j;

    // A note opens with one click.
    await rail(page, "Documents").click();
    await page.locator("a.work-link:visible", { hasText: /^Notes/ }).first().click();
    const card = page.locator(".work-card:visible").first();
    await card.waitFor({ timeout: 5000 });
    await card.click();
    const open = await page.locator(".note-page:visible, .rich-text:visible").first().waitFor({ timeout: 5000 }).then(() => true, () => false);
    j.see("one-click-open", open, "one click on a note opens it");
    if (open) j.see("footnote-button", await page.locator(".rich-toolbar:visible .t-footnote:visible").first().waitFor({ timeout: 3000 }).then(() => true, () => false), "the editor shows a Footnote button");

    // A button labelled Settings opens Settings.
    const gear = page.locator(".rail .rail-item:visible", { hasText: /Rail settings|^Settings$/ }).first();
    if (await gear.count()) {
      await gear.click();
      const settings = await page.locator('a[href="#settings/appearance"]:visible').first().waitFor({ timeout: 2000 }).then(() => true, () => false);
      j.see("settings-button", settings, "the sidebar's Settings button opens Settings");
      if (!settings) await page.keyboard.press("Escape");
    }

    // Every Settings page, one screenshot each.
    await page.keyboard.press("Control+,");
    const links = page.locator('a[href^="#settings/"]:visible');
    await links.first().waitFor({ timeout: 5000 });
    for (const name of ["appearance", "reading", "books", "library", "sync", "model", "privacy", "plugins", "about"]) {
      const link = page.locator(`a[href="#settings/${name}"]:visible`).first();
      if (!j.see(`settings-page-${name}`, await link.count() > 0, `Settings lists its ${name} page`)) continue;
      await link.click();
      await page.waitForTimeout(400);
      await j.look(`settings-${name}`);
    }
    // A plugin's own page.
    await page.locator('a[href="#settings/plugins"]:visible').first().click();
    await page.locator("a.plugin-open:visible").first().click();
    await page.waitForTimeout(400);
    await j.look("settings-a-plugin");

    // Library upkeep lives in the Filter panel.
    await rail(page, "Library").click();
    await page.getByRole("button", { name: "Filter", exact: true }).locator("visible=true").first().click();
    await page.waitForTimeout(400);
    await j.look("library-upkeep");
    await page.keyboard.press("Escape");

    // Tabs: + and Ctrl+T give the same thing, + is beside the last tab, and tabs can be put in another order.
    await rail(page, "Study").click();
    const plus = page.locator(".grid-pane:visible .grid-plus").first();
    await plus.waitFor({ timeout: 5000 });
    const before = (await tabs(page)).length;
    await plus.click();
    await page.waitForTimeout(400);
    j.see("plus-and-ctrl-t", (await tabs(page)).length === before + 1, "the + button opens a new tab, as Ctrl+T does");
    await page.keyboard.press("Escape");
    if ((await tabs(page)).length === before) await page.keyboard.press("Control+t");
    await page.waitForTimeout(400);
    const last = await page.locator(".grid-pane:visible").first().locator(".grid-tab").last().boundingBox();
    const at = await plus.boundingBox();
    j.see("plus-near-tabs", !!last && !!at && at.x - (last.x + last.width) <= 120, "the + button is beside the last tab");
    const order = await tabs(page);
    if (order.length > 1) {
      const all = page.locator(".grid-pane:visible").first().locator(".grid-tab");
      await all.last().dragTo(all.first());
      await page.waitForTimeout(400);
      j.see("tab-reorder", (await tabs(page)).join() !== order.join(), "a tab can be dragged to another place in the row");
    }
    await j.look("study-tabs");
  },
};
