// Drives a phone page over the DevTools protocol with taps, typing and long presses. Playwright's own Android
// support hangs on the emulator's web view, so this speaks the protocol itself. `gestures` says how a finger
// reaches the screen: the emulator's real touch input, or the protocol's in a desktop browser.
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// within fails a promise that takes too long, so no step can hang the run.
export const within = (ms, what, promise) => {
  let timer;
  return Promise.race([promise, new Promise((_, no) => { timer = setTimeout(() => no(new Error(`${what}: nothing after ${ms / 1000} s`)), ms); })]).finally(() => clearTimeout(timer));
};

async function protocol(url) {
  const ws = new WebSocket(url);
  await within(20000, "connecting to the page", new Promise((ok, no) => { ws.onopen = ok; ws.onerror = () => no(new Error("the page's debugging socket refused")); }));
  let next = 0;
  const waiting = new Map(), problems = [];
  ws.onmessage = (e) => {
    const m = JSON.parse(e.data);
    if (m.id) { waiting.get(m.id)?.(m); waiting.delete(m.id); }
    else if (m.method === "Runtime.exceptionThrown") problems.push(m.params.exceptionDetails.exception?.description ?? m.params.exceptionDetails.text);
  };
  const send = (method, params = {}, ms = 30000) => within(ms, method, new Promise((ok, no) => {
    waiting.set(++next, (m) => (m.error ? no(new Error(`${method}: ${m.error.message}`)) : ok(m.result)));
    ws.send(JSON.stringify({ id: next, method, params }));
  }));
  await send("Runtime.enable");
  return { send, problems, close: () => ws.close() };
}

// What runs in the page to find the element a step means: the first one showing that matches.
function locate(sel, text, exact) {
  const shows = (e) => e.getClientRects().length > 0 && getComputedStyle(e).visibility !== "hidden";
  const re = text ? new RegExp(text, "i") : null;
  const said = (e) => (e.getAttribute("aria-label") || e.innerText || e.value || "").trim().replace(/\s+/g, " ");
  return [...document.querySelectorAll(sel)].find((e) => shows(e) && (!re || (exact ? re.test(said(e)) && said(e).match(re)[0] === said(e) : re.test(e.innerText || "") || re.test(said(e)))));
}

export async function drive(url, gestures) {
  const cdp = await protocol(url);
  const ev = async (fn, ...args) => {
    const r = await cdp.send("Runtime.evaluate", { expression: `(${fn})(...${JSON.stringify(args)})`, awaitPromise: true, returnByValue: true, userGesture: true }, 300000);
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
    return r.result.value;
  };
  const args = (sel, o) => JSON.stringify([sel, o.text ?? "", o.exact ?? false]);
  const js = (sel, o, then) => `(() => { const locate = ${locate}; const e = locate(...${args(sel, o)}); ${then} })()`;
  const look = async (expression) => (await cdp.send("Runtime.evaluate", { expression, returnByValue: true })).result.value;
  const name = (sel, o) => `${sel}${o.text ? ` "${o.text}"` : ""}`;

  const page = {
    cdp, ev,
    problems: cdp.problems,
    // seen is the element's text, or null when none shows.
    seen: (sel, o = {}) => look(js(sel, o, "return e ? (e.innerText || e.value || '') : null;")),
    async wait(sel, o = {}) {
      const end = Date.now() + (o.timeout ?? 20000);
      for (;;) {
        const t = await page.seen(sel, o);
        if ((t === null) === !!o.gone) return t;
        if (Date.now() > end) throw new Error(`${o.gone ? "still showing" : "not showing"}: ${name(sel, o)}`);
        await sleep(200);
      }
    },
    async until(what, fn, timeout = 20000) {
      const end = Date.now() + timeout;
      for (;;) {
        const v = await fn();
        if (v) return v;
        if (Date.now() > end) throw new Error(`waited for ${what}`);
        await sleep(300);
      }
    },
    // point is where a finger goes for an element, or for these words inside it. It fails when something else
    // covers that spot, which a student would meet as a button that does not work.
    async point(sel, o = {}) {
      await page.wait(sel, o);
      const find = js(sel, o, `if (!e) return { why: "gone" };
        const words = ${JSON.stringify(o.words ?? "")};
        let target = e, box;
        if (words) {
          const walk = document.createTreeWalker(e, NodeFilter.SHOW_TEXT);
          let n; while ((n = walk.nextNode()) && !n.data.includes(words));
          if (!n) return { why: "the words are not there" };
          const r = document.createRange(); r.setStart(n, n.data.indexOf(words)); r.setEnd(n, n.data.indexOf(words) + words.length);
          box = () => r.getClientRects()[0]; target = n.parentElement;
        } else box = () => e.getBoundingClientRect();
        let b = box();
        if (b.top < 70 || b.bottom > innerHeight - 100 || b.left < 0 || b.right > innerWidth) { target.scrollIntoView({ block: "center", inline: "nearest" }); b = box(); }
        const x = b.left + b.width / 2, y = b.top + b.height / 2;
        const at = document.elementFromPoint(x, y);
        if (!at || !(target.contains(at) || at.contains(target) || at.closest("label")?.contains(target))) return { why: "covered by " + (at ? at.tagName.toLowerCase() + "." + at.className : "nothing (off screen)") };
        return { x, y };`);
      // Twice in the same place: a sheet or menu still sliding in would be missed.
      let p, last = "";
      for (let i = 0; i < 30; i++) {
        p = await look(find);
        const now = p.why ? "" : `${Math.round(p.x)},${Math.round(p.y)}`;
        if (now && now === last) return p;
        last = now;
        await sleep(200);
      }
      throw new Error(`cannot tap ${name(sel, o)}${o.words ? ` at "${o.words}"` : ""}: ${p.why}`);
    },
    async tap(sel, o = {}) {
      const p = await page.point(sel, o);
      await gestures.tap(page, p);
      await sleep(o.after ?? 400);
    },
    async press(sel, o = {}) {
      const p = await page.point(sel, o);
      await gestures.longPress(page, p);
      await sleep(o.after ?? 800);
    },
    async type(text) {
      // One letter at a time, as a keyboard sends them: the editor's shortcuts ("# ", "/verse") watch for that.
      for (const ch of text) await cdp.send("Input.insertText", { text: ch });
      await sleep(200);
    },
    async key(key) {
      const code = { Enter: 13, Escape: 27, Backspace: 8 }[key];
      const e = { key, code: key, windowsVirtualKeyCode: code, ...(key === "Enter" ? { text: "\r" } : {}) };
      await cdp.send("Input.dispatchKeyEvent", { type: "keyDown", ...e });
      await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", ...e });
      await sleep(400);
    },
    run: (id, params = {}) => ev(async (id, params) => JSON.parse(await window.go.main.App.Run(id, params)), id, JSON.stringify(params)),
    go: (hash) => ev((h) => { location.hash = h; }, hash).then(() => sleep(500)),
  };
  return page;
}
