// Presses every button on every main screen, one at a time, as someone poking around would, and fails when a press
// throws an error, puts an error on screen, breaks the layout or stops the app answering. It knows nothing about what
// each button is for, so it covers new screens without being told about them. The file is named to run last, as pressing
// switches changes settings the other checks rely on.

import { audit } from "./layout-sanity.e2e.mjs";

// Not pressed: these open Windows' own dialogs or another program (nothing here can answer them), end the app, or
// reach the internet.
const LEFT_ALONE = /quit|exit|restart|uninstall|delete|remove|erase|reset|sign|connect|download|install|update|check for|choose|browse|import|export|print|add book|add folder|add files|move|open folder|open in|website|github|report|turn on|send|read aloud|listen|record/i;
const BUTTONS = "button, [role=button], [role=tab], [role=switch], input[type=checkbox], summary";

const SCREENS = [
  ["Reader", "#reader"],
  ["Library", "#library"],
  ["Search", "#search"],
  ["Documents", "#notes"],
  ...["appearance", "reading", "books", "online", "library", "storage", "export", "import", "sync", "privacy", "model", "plugins", "about"].map((s) => [`Settings, ${s}`, `#settings/${s}`]),
];

export default SCREENS.map(([screen, hash]) => ({
  row: `Sweep: every button on ${screen} can be pressed without an error`,
  shot: `sweep-${screen.replaceAll(/\W+/g, "-").toLowerCase()}.png`,
  timeout: 600000,
  async run(t) {
    const { page } = t;
    const errors = [];
    const onError = (e) => errors.push(`uncaught: ${e.message}`);
    const onConsole = (m) => { if (m.type() === "error") errors.push(`console: ${m.text().slice(0, 200)}`); };
    page.on("pageerror", onError);
    page.on("console", onConsole);
    const open = async () => {
      await t.reset();
      await page.evaluate((h) => { location.hash = h; }, hash);
      await t.settled();
    };
    // The buttons on screen, outside the rails (every screen has the same ones, and they are places of their own).
    const list = () => page.evaluate((selector) => [...document.querySelectorAll(selector)].map((e, i) => ({
      i,
      name: (e.getAttribute("aria-label") || e.labels?.[0]?.textContent || e.textContent || e.title || "").trim().replaceAll(/\s+/g, " ").slice(0, 60),
      press: !!e.getClientRects().length && e.checkVisibility() && !e.disabled && !e.closest(".rail, .right-rail, input[type=file]"),
    })).filter((b) => b.press), BUTTONS);
    const problems = [];
    try {
      await open();
      const seen = new Set();
      const todo = (await list()).filter((b) => !LEFT_ALONE.test(b.name) && !seen.has(b.name) && seen.add(b.name)).slice(0, 40);
      for (const b of todo) {
        await open();
        const now = (await list()).find((x) => x.name === b.name);
        if (!now) continue;
        errors.length = 0;
        const label = `"${b.name || `button ${b.i}`}"`;
        // A button that something else covers cannot be pressed by a person either.
        // A switch is drawn over its own box, so a person presses its label; so does this.
        const at = page.locator(BUTTONS).nth(now.i);
        const target = (await at.evaluate((e) => e.tagName === "INPUT" && !!e.closest("label"))) ? at.locator("xpath=ancestor::label[1]") : at;
        try { await target.click({ timeout: 5000 }); } catch (e) { problems.push(`${label} cannot be pressed: ${String(e.message).split("\n")[0]}`); continue; }
        await page.waitForTimeout(400);
        const said = await page.locator(".msg.error:visible").allInnerTexts();
        // The checks have no internet; a screen that says so is doing its job.
        for (const s of said.filter((x) => !x.includes("could not reach the internet"))) problems.push(`${label} shows an error: ${s.slice(0, 160)}`);
        for (const e of errors) problems.push(`${label}: ${e}`);
        // "Hide automatically" puts the rail away on purpose.
        for (const p of (await page.evaluate(audit)).filter((p) => !(b.name.startsWith("Hide automatically") && /rail.*off-screen/.test(p)))) problems.push(`${label} breaks the layout: ${p}`);
        await page.keyboard.press("Escape");
      }
      t.note = `${todo.length} buttons pressed`;
    } finally {
      page.off("pageerror", onError);
      page.off("console", onConsole);
    }
    t.assert.deepEqual(problems, [], `${problems.length} problems on ${screen}:\n  ${problems.join("\n  ")}`);
  },
}));
