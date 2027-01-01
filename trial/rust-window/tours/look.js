(async () => {
  const inv = (c, a) => window.__TAURI_INTERNALS__.invoke(c, a);
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  await wait(4000);
  await inv("report", { text: `origin ${location.origin}` });
  await inv("report", { text: `marker ${localStorage.getItem("glossa.trial.marker")}` });
  await inv("report", { text: `theme ${localStorage.getItem("glossa.theme")} pen ${localStorage.getItem("glossa.ink.pen")}` });
  await inv("report", { text: `all keys ${Object.keys(localStorage).sort().join(" ")}` });
  await inv("report", { text: "buttons " + [...document.querySelectorAll("button")].map((b) => (b.getAttribute("aria-label") || b.textContent).trim()).filter(Boolean).slice(0, 60).join(" | ") });
  await inv("report", { text: await inv("shot", { name: "1-first" }) });
  await inv("quit");
})();
