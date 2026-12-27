// What a seminary student does with Glossa on a phone, by touch, in the order they would: the desktop journey
// (journey-steps.mjs) with the phone's own screens and gestures. android-journey.mjs runs it in the installed app.
// `host` is the phone itself: its file chooser, closing and opening the app, screenshots, and which texts it fetches.

const first = ".first-run";
const bibles = "section[aria-label='Get Bibles']";
export const verse = (module, n, chapter = 8) => `.doc-bible .vt[data-module="${module}"][data-tb="450${String(chapter).padStart(2, "0")}${String(n).padStart(3, "0")}"]`;

// goTo types a passage in the sheet that the passage title opens.
export async function goTo(page, ref) {
  await page.go("#reader");
  await page.tap(".place-input");
  await page.tap(".popover input");
  await page.type(ref);
  await page.key("Enter");
}

// install gets one text from Get Bibles: choose the kind, search its name, Install, agree.
async function install(page, { kind, search, name }) {
  await page.go("#bibles");
  await page.wait(`${bibles} select`);
  await page.ev((bibles, kind) => {
    const s = [...document.querySelectorAll(`${bibles} select`)].find((e) => [...e.options].some((o) => o.value === kind));
    s.value = kind;
    s.dispatchEvent(new Event("change", { bubbles: true }));
  }, bibles, kind);
  await page.tap(`${bibles} input[type=search]`);
  await page.ev(() => document.activeElement.select());
  await page.type(search);
  await page.tap(`${bibles} button`, { text: `^Install ${name.replace(/[()]/g, "\\$&")}$`, exact: true });
  await page.tap(`${bibles} [role=dialog] button`, { text: "^Install$", exact: true });
  const done = `Installed ${name}`;
  await page.until(`"${done}"`, async () => {
    const failed = await page.seen(`${bibles} .msg.error`);
    if (failed) throw new Error(`Installing ${name}: ${failed}`);
    return (await page.seen(`${bibles} .msg`))?.includes("Installed");
  }, 240000);
}

export const steps = [
  {
    name: "1. A fresh install offers Bibles: pick three, one fails and is tried again",
    async run(s) {
      const { page, host } = s;
      await page.wait(first);
      await host.shot("first-start");
      // Stands in for a dropped connection, once: the King James is refused before it reaches the core.
      await page.ev(() => {
        const app = window.go.main.App, real = app.Run;
        let refused = false;
        app.Run = (id, params) => {
          if (id !== "bible.get" || refused || JSON.parse(params).item !== "eng_kjv") return real(id, params);
          refused = true;
          return Promise.reject(JSON.stringify({ code: "failed", message: "refused by the test" }));
        };
      });
      await page.tap(`${first} label`, { text: "King James" });
      await page.tap(`${first} label`, { text: "World English" });
      await page.tap(`${first} button`, { text: "^Download 3 Bibles$" });
      await page.until("the first Bible", async () => {
        const said = await page.seen(".first-status");
        if (said && /did not work/.test(said)) throw new Error(said);
        return (await page.seen(first)) === null;
      }, 240000);
      const count = async () => (await page.run("bible.modules")).length;
      await page.wait(".start-tip", { text: "King James did not download", timeout: 240000 });
      if ((await count()) !== 2) throw new Error(`Bibles after one failed: ${await count()}`);
      await host.shot("one-failed");
      await page.tap(".start-tip button", { text: "^Try again$" });
      await page.until("all three Bibles", async () => (await count()) === 3, 240000);
    },
  },
  {
    name: "2. Read Romans 8",
    async run(s) {
      const { page, host } = s;
      await goTo(page, "Romans 8");
      const text = await page.wait(verse("bsb", 1));
      if (!/condemnation/i.test(text)) throw new Error(`Romans 8:1 reads: ${text}`);
      await host.shot("reading");
    },
  },
  {
    name: "3. Get a second Bible, a Greek lexicon and a commentary",
    async run(s) {
      const { page, host } = s;
      await page.run("bible.sources", { refresh: true });
      for (const text of host.texts) await install(page, text);
      await host.shot("installed");
    },
  },
  {
    name: "4. Add an EPUB and a PDF with the phone's file chooser",
    async run(s) {
      const { page, host } = s;
      await page.go("#library");
      await page.tap("button", { text: "^Add books" });
      await host.choose(page);
      await page.until("both books in the library", async () => (await page.run("library.items", { limit: 5 })).total === 2, 60000);
      await host.shot("library");
    },
  },
  {
    name: "Close the app and open it again: everything is there",
    async run(s) {
      const { host } = s;
      const before = (await s.page.run("bible.modules", { kind: "all" })).map((m) => m.id).sort().join();
      s.page = await host.reopen();
      const { page } = s;
      await page.wait(".shell");
      if (await page.seen(first)) throw new Error("the first screen came back");
      const now = (await page.run("bible.modules", { kind: "all" })).map((m) => m.id).sort().join();
      if (now !== before) throw new Error(`installed texts were ${before}, and after the restart ${now}`);
      if ((await page.run("library.items", { limit: 5 })).total !== 2) throw new Error("a book is gone after the restart");
      await goTo(page, "Romans 8");
      await page.wait(verse("bsb", 1));
      await host.shot("after-restart");
    },
  },
];

// student runs the steps in order and stops at the first that fails, naming it.
export async function student(host, page) {
  const s = { host, page, step: "" };
  for (const step of steps) {
    s.step = step.name;
    console.log(`== ${step.name}`);
    try {
      await step.run(s);
      if (s.page.problems.length) throw new Error(`the page had an error: ${s.page.problems.join("; ")}`);
    } catch (e) {
      e.step = step.name;
      e.page = s.page;
      throw e;
    }
  }
}
