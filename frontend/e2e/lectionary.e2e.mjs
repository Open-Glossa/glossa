// Lectionaries, as a first-time user meets them: off until asked for, offered from Reading plans, followed as a plan
// that marks its verses, and the one the sermon writer then starts on. Runs in the real app on the scratch library.

const FIRST = "1979 Prayer Book, Sundays";

export default [
  {
    row: "Lectionaries are offered from a new reading plan, marked in the Bible, and used first in the sermon writer",
    shot: "lectionary.png",
    async run(t) {
      const { page, app } = t;
      // Earlier checks take every plugin out, and a fresh library has none in place yet.
      const { installed } = await app.run("plugin.list");
      if (!installed.some((p) => p.id === "lectionaries")) await app.run("plugin.add_back", { id: "lectionaries" });
      await app.run("plugin.disable", { id: "lectionaries" });
      let plan;
      try {
        await page.evaluate(() => { location.hash = "#plans/new"; });
        const choice = page.locator(".plan-start select").first();
        await choice.selectOption({ label: "Follow a church lectionary…" });
        await page.waitForFunction(() => location.hash === "#settings/plugin-lectionaries", null, { timeout: 10000 });

        await app.run("plugin.enable", { id: "lectionaries" });
        await page.waitForTimeout(5500); // the list of lectionaries is kept for 5 seconds
        await page.evaluate(() => { location.hash = "#plans/new"; });
        const value = await page.waitForFunction((name) => [...document.querySelectorAll(".plan-start option")].find((o) => o.textContent.includes(name))?.value, FIRST, { timeout: 15000 });
        await choice.selectOption(await value.jsonValue());
        await page.locator(".plan-start button[type=submit]").click();
        await page.getByText(/^Started .*1979 Prayer Book/).waitFor({ timeout: 60000 }); // a year of readings takes a while
        plan = (await app.run("plan.list")).find((p) => p.name.includes(FIRST))?.id;

        await t.showMode("Reader"); // the line of today's reading is part of Read mode, not Study
        // The line is there only when the plan has something to read: a Sunday lectionary has nothing on most weekdays.
        const due = (await app.run("plan.today")).some((d) => d.plan.id === plan && ["today", "done_for_today", "behind"].includes(d.status));
        if (due) await page.locator(".today-strip:visible").first().waitFor({ timeout: 15000 });

        await t.openSermon();
        await page.getByRole("button", { name: /From the lectionary/ }).click();
        const source = page.locator("#lect-source");
        t.assert.match(await source.locator("option:checked").textContent(), /1979 Prayer Book, Sundays/, "it starts on the lectionary being followed");
        await page.locator(".lect-reading input:enabled").first().waitFor({ timeout: 15000 });
        await t.shot("lectionary.png");
        await page.locator(".lect-dialog").getByRole("button", { name: "Close" }).click();
      } finally {
        if (plan) await app.run("plan.delete", { id: plan });
        await app.run("plugin.disable", { id: "lectionaries" });
      }
    },
  },
];
