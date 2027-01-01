// Walks the real screens in the trial window, takes a picture of each, and tries Dock to side.
(async () => {
  const inv = (c, a) => window.__TAURI_INTERNALS__.invoke(c, a);
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  const say = (text) => inv("report", { text: String(text) });
  const label = (b) => (b.getAttribute("aria-label") || b.textContent || "").trim();
  const click = async (name) => {
    const b = [...document.querySelectorAll("button, a, [role=menuitem], [role=tab]")].find((x) => x.offsetParent !== null && (label(x) === name || label(x).startsWith(name + " (")));
    if (!b) return say(`no button ${name}`);
    b.click();
    await wait(2500);
  };
  const shot = async (name) => say(`${name}: ${await inv("shot", { name })}`);
  try {
    await wait(5000);
    await say(`origin ${location.origin}`);
    await say(`marker ${localStorage.getItem("glossa.trial.marker")}, theme ${localStorage.getItem("glossa.theme")}`);
    await shot("1-reader");
    await click("Search");
    const box = document.activeElement;
    if (box && "value" in box) {
      box.value = "light of the world";
      box.dispatchEvent(new Event("input", { bubbles: true }));
      box.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
      box.form?.requestSubmit?.();
      await wait(3000);
    }
    await shot("2-search");
    await click("Library");
    await shot("3-library");
    await click("Settings");
    await shot("4-settings");
    await click("Reader");
    await say(`full window: ${await inv("shot", { name: "5-before-dock" })}`);
    await click("Menu");
    await say("menu: " + [...document.querySelectorAll("[role^=menuitem]")].map(label).join(" | "));
    await click("Window and view▸");
    await say("view menu: " + [...document.querySelectorAll("[role^=menuitem]")].map(label).join(" | "));
    await click("Dock to side▸");
    await say("dock menu: " + [...document.querySelectorAll("[role^=menuitem]")].map(label).join(" | "));
    const right = [...document.querySelectorAll("[role^=menuitem]")].find((x) => /right/i.test(label(x)));
    right?.click();
    await wait(3000);
    await say(`docked ${await inv("docked")}`);
    await shot("6-docked-right");
    const undo = [...document.querySelectorAll("button")].find((x) => label(x) === "Back to the full window");
    undo?.click();
    await wait(2500);
    await shot("7-undocked");
    await click("Docs");
    await say("docs buttons: " + [...document.querySelectorAll("main button")].filter((x) => x.offsetParent !== null).map(label).slice(0, 20).join(" | "));
    const ta = document.createElement("textarea");
    ta.setAttribute("spellcheck", "true");
    ta.style.cssText = "position:fixed;left:200px;top:200px;width:560px;height:90px;z-index:99999;font-size:22px";
    document.body.append(ta);
    ta.focus();
    document.execCommand("insertText", false, "Gracce and peece be with yuo all. ");
    await wait(2500);
    await shot("8-spelling");
  } catch (e) {
    await say(`tour failed: ${e}`);
  }
  await inv("quit");
})();
