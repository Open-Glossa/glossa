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
  // The list is drawn again as each search as you type answers, so a tap waits until it has stopped changing.
  let before = "", same = 0;
  await page.until("the list to stop changing", async () => {
    const now = await page.seen(bibles);
    same = now === before ? same + 1 : 0;
    before = now;
    return same >= 10;
  }, 60000);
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
    name: "5. Read two translations side by side, and turn the phone on its side",
    async run(s) {
      const { page, host } = s;
      await goTo(page, "Romans 8");
      await page.tap(".topbar button", { text: "BSB" });
      await page.tap(".bible-add", { text: `^Show ${host.second.toUpperCase()} side by side$`, exact: true });
      await host.back(page);
      await page.wait(verse(host.second, 29));
      await page.wait(verse("bsb", 29));
      // Compared Bibles follow the screen's longer side: stacked upright, in columns on its side.
      const cells = (want) => page.until(`compared Bibles drawn as ${want}`, () => page.ev((d) => {
        const td = document.querySelector("table.parallel td");
        return !!td && getComputedStyle(td).display === d;
      }, want));
      await cells("block");
      await host.shot("stacked");
      await host.rotate(true);
      await page.wait(verse(host.second, 29));
      await cells("table-cell");
      await host.shot("landscape");
      await host.rotate(false);
    },
  },
  {
    name: "6. Study a word: the Greek behind it, its lexicon entry, where else it is used",
    async run(s) {
      const { page, host } = s;
      await page.tap(`${verse(host.second, 29)} [data-strongs*=G4309]`);
      await page.tap(".card-link", { text: "Word tool" });
      await page.wait("#rightbar", { text: "foreordain" });
      await host.shot("word-tool");
      await page.tap("#rightbar a.ref", { text: "^Ephesians 1:5$", exact: true });
      await page.until("Ephesians 1:5", () => page.ev(() => /^Ephesians 1:5/.test(document.querySelector(".place-input").value)));
      // The phone's Back closes the study tools and then returns to the passage being studied.
      await host.back(page);
      await host.back(page);
      await page.until("Back to return to Romans 8", () => page.ev(() => document.querySelector(".place-input").value === "Romans 8"));
      // A word in a Bible without Strong's numbers has no way to the Greek yet, on any system (journey.mjs, KNOWN).
    },
  },
  {
    name: "7. Search the Bible and the books, with a misspelling",
    async run(s) {
      const { page, host } = s;
      await page.tap(".phone-tab", { text: "^Menu$", exact: true });
      await page.tap(".phone-tab", { text: "^Search$", exact: true });
      const box = "input[aria-label=Search]";
      await page.tap(box);
      await page.type("seperate us from the love of Christ");
      await page.key("Enter");
      await page.wait("main, .view, body", { text: "Romans 8:35" });
      await host.shot("search-bible");
      await page.tap("button", { text: "^Books$", exact: true });
      await page.tap(box);
      await page.ev(() => document.activeElement.select());
      await page.type("courtrom accuser");
      await page.key("Enter");
      await page.until("the book's sentence", () => page.ev(() => document.body.innerText.includes("courtroom")));
      await host.shot("search-books");
    },
  },
  {
    name: "8. Highlight by long press, write a note on a verse with a tag, and find it",
    async run(s) {
      const { page, host } = s;
      await page.tap(".phone-tab", { text: "^Reader$", exact: true });
      await page.press(verse("bsb", 28), { words: "works" });
      await page.tap(".mark-btn", { text: "^Highlight yellow$" });
      await page.wait(".doc-bible .hl-yellow", { text: "works" });
      await page.press(verse("bsb", 30), { words: "glorified" });
      await page.tap(".mark-btn", { text: "^Add a note$" });
      await page.wait("#rightbar button", { text: "Remove Romans 8:30" });
      await page.type("Golden chain");
      await page.key("Enter");
      await page.type("Every verb has God as its subject.");
      await page.tap("#rightbar .chip-add");
      await page.type("assurance");
      await page.key("Enter");
      await host.shot("note");
      await page.tap(".phone-close");
      await page.until("the note with its verse and tag", async () =>
        (await page.run("note.list", { limit: 20 })).some((n) => n.title === "Golden chain" && n.ref?.display === "Romans 8:30" && n.tags.join() === "assurance" && n.body.includes("Every verb")));
    },
  },
  {
    name: "9. Read the book and copy a quotation with its credit",
    async run(s) {
      const { page, host } = s;
      await page.go("#library");
      await page.tap(".book-tile", { text: "Short Commentary" });
      await page.tap("button.primary", { text: "^Read$", exact: true });
      await page.press(".doc-book .book-text p", { words: "bends" });
      await host.shot("book-selection");
      await page.tap(".mark-btn", { text: "^Copy" });
    },
  },
  {
    name: "10. Write the paper with a verse, a citation and a bibliography, and save it as Word",
    async run(s) {
      const { page, host } = s;
      const slash = async (typed, name) => {
        await page.type(typed);
        await page.tap(".slash-name", { text: `^${name}$`, exact: true });
      };
      await page.tap(".phone-tab", { text: "^Menu$", exact: true });
      await page.tap(".phone-tab", { text: "^Documents$", exact: true });
      await page.tap(".new-btn", { text: "New" });
      await page.tap(".popover button", { text: "^Note$", exact: true });
      await page.until("the title box", () => page.ev(() => document.activeElement?.getAttribute("aria-label") === "Title"));
      await page.type("Exegesis of Romans 8");
      await page.key("Enter");
      await page.type("# Introduction");
      await page.key("Enter");
      await page.type("Paul ends the chapter with assurance.");
      await page.key("Enter");
      await slash("/verse", "Verse text");
      await page.until("the box for the verses", () => page.ev(() => document.activeElement?.getAttribute("aria-label") === "Verses to quote"));
      await page.type("Romans 8:28");
      await page.key("Enter");
      await page.wait(".verse-quote");
      await page.type("# Providence");
      await page.key("Enter");
      await page.type("Whitfield writes: ");
      await host.paste(page);
      await page.until("the pasted quotation and its credit", () => page.ev(() => ["bends", "Whitfield"].every((w) => document.querySelector(".rich-text").innerText.includes(w))));
      await slash(" /citation", "Citation");
      await page.tap(".cite-pop input[type=search]");
      await page.type("Short Commentary");
      await page.tap(".cite-pop .cite-row", { text: "Short Commentary" });
      await page.tap(".cite-pop input[type=text]");
      await page.type("12");
      await page.tap(".cite-pop button", { text: "^Insert citation$", exact: true });
      await page.wait(".cite-pop", { gone: true });
      await page.key("Enter");
      await slash("/bibliography", "Bibliography");
      await page.wait(".cite-bib-entry", { text: "Whitfield" });
      await host.shot("paper");
      await page.tap(".page-more");
      await page.tap(".popover button", { text: "^Print or save" });
      await page.tap("dialog[open] button", { text: "^Word$", exact: true });
      await host.save(page);
      await page.wait("dialog[open]", { text: "Saved Word" });
      await page.tap("dialog[open] button", { text: "^Close$", exact: true });
    },
  },
  {
    name: "11. Turn the paper into a sermon",
    async run(s) {
      const { page, host } = s;
      await page.tap(".page-more");
      await page.tap(".popover button", { text: "^Turn into" });
      await page.tap(".popover button", { text: "^Sermon$", exact: true });
      await page.wait(".sermon-page .verse-quote");
      await host.shot("sermon");
    },
  },
  {
    name: "12. Close the app and open it again: everything is there",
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
      const notes = (await page.run("note.list", { limit: 20 })).map((n) => n.title);
      for (const title of ["Golden chain", "Exegesis of Romans 8"]) if (!notes.includes(title)) throw new Error(`the note "${title}" is gone after the restart`);
      if (!(await page.run("document.list", {})).length) throw new Error("the sermon is gone after the restart");
      // Reader shows whichever tab was open last, here the book: the Bible is one tap away under Tabs.
      await page.tap(".phone-tab", { text: "^Reader$", exact: true });
      await page.wait(".doc-book .book-text p");
      await page.tap(".phone-tab", { text: "Tabs" });
      await page.tap(".phone-row", { text: "BSB" });
      await goTo(page, "Romans 8");
      await page.wait(".doc-bible .hl-yellow", { text: "works" });
      await page.wait(verse(host.second, 1));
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
