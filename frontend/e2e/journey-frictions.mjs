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

    // Every Settings page, one screenshot each. Where Settings is narrow, its list of pages is one menu.
    await page.keyboard.press("Control+,");
    const menu = page.locator(".settings-select:visible");
    const link = (name) => page.locator(`.settings-nav a[href="#settings/${name}"]:visible`);
    await menu.or(page.locator(".settings-nav:visible")).first().waitFor({ timeout: 5000 });
    const listed = async (name) => (await menu.count() ? menu.locator(`option[value="${name}"]`) : link(name)).count();
    const openPage = async (name) => (await menu.count() ? menu.selectOption(name) : link(name).click());
    for (const name of ["appearance", "reading", "books", "library", "sync", "model", "privacy", "plugins", "about"]) {
      if (!j.see(`settings-page-${name}`, await listed(name) > 0, `Settings lists its ${name} page`)) continue;
      await openPage(name);
      await page.waitForTimeout(400);
      await j.look(`settings-${name}`);
    }
    // A plugin's own page.
    await openPage("plugins");
    await page.locator("a.plugin-open:visible").first().click();
    await page.waitForTimeout(400);
    await j.look("settings-a-plugin");

    // Library upkeep lives in the Filter panel.
    await rail(page, "Library").click();
    await page.getByRole("button", { name: "Filter", exact: true }).locator("visible=true").first().click();
    await page.waitForTimeout(400);
    await j.look("library-upkeep");
    await page.keyboard.press("Escape");

    // Tabs: + opens a new tab and sits beside the last one, and tabs can be dragged: along their row, into a pane
    // of their own, and from one pane's row to another's.
    await rail(page, "Study").click();
    const panes = page.locator(".grid-pane:visible");
    const pane = (i) => panes.nth(i);
    const ids = (i) => pane(i).locator(".grid-tab-btn").evaluateAll((all) => all.map((b) => b.dataset.tab));
    const tab = (id) => page.locator(`.grid-tab-btn[data-tab="${id}"]:visible`);
    const middle = async (at) => { const b = await at.boundingBox(); return { x: b.x + b.width / 2, y: b.y + b.height / 2 }; };
    const plus = pane(0).locator(".grid-plus");
    await plus.waitFor({ timeout: 5000 });
    const before = (await ids(0)).length;
    await plus.click();
    await page.waitForTimeout(400);
    j.see("plus-and-ctrl-t", (await ids(0)).length === before + 1, "the + button opens a new tab, as Ctrl+T does");
    const last = await pane(0).locator(".grid-tab").last().boundingBox();
    const at = await plus.boundingBox();
    j.see("plus-near-tabs", !!last && !!at && at.x - (last.x + last.width) <= 120, "the + button is beside the last tab");
    while ((await ids(0)).length < 3) await plus.click();

    // A row with more tabs than fit is scrolled; its start is where these drags happen.
    const start = () => panes.evaluateAll((all) => all.forEach((p) => { p.querySelector(".grid-tabstrip").scrollLeft = 0; }));
    await start();
    let row = await ids(0);
    const first = await pane(0).locator(".grid-tab").first().boundingBox();
    await j.drag(await middle(tab(row[2])), { x: first.x + 4, y: first.y + first.height / 2 });
    j.see("tab-reorder", (await ids(0))[0] === row[2], "a tab dragged to the front of its row goes there");

    await start();
    if (await panes.count() === 1) {
      row = await ids(0);
      const body = await pane(0).boundingBox();
      await j.drag(await middle(tab(row[1])), { x: body.x + body.width - 12, y: body.y + body.height / 2 });
      j.see("tab-to-new-pane", await panes.count() === 2, "a tab dragged to the side of its pane gets a pane of its own");
    }
    await start();
    if (await panes.count() > 1) {
      row = await ids(0);
      const moved = row[1]; // near the front, so it is not scrolled out of sight
      await j.drag(await middle(tab(moved)), await middle(pane(1).locator(".grid-tab").first()));
      j.see("tab-to-other-pane", (await ids(1)).includes(moved), "a tab dragged to another pane's row moves there");
    }
    await j.look("study-tabs");
  },
};
