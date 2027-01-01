// Gives today's interface the window.go.main.App and window.runtime that Wails gives it, answered by Rust.
(() => {
  const inv = (cmd, args) => window.__TAURI_INTERNALS__.invoke(cmd, args);
  const listeners = new Map();
  window.__trialEmit = (name, data) => { for (const fn of listeners.get(name) ?? []) fn(data); };
  const pick = (kind, title, name = "", format = "") => inv("pick", { kind, title, name, format });
  window.go = { main: { App: {
    Commands: async () => JSON.parse(await inv("run", { id: "", params: "" })),
    Run: (id, params) => inv("run", { id, params }),
    Mode: async () => "",
    PickFile: (t) => pick("file", t).then((p) => p[0] ?? ""),
    PickPicture: (t) => pick("file", t).then((p) => p[0] ?? ""),
    PickDocument: (t) => pick("file", t).then((p) => p[0] ?? ""),
    PickFiles: (t) => pick("files", t),
    PickFolder: (t) => pick("folder", t).then((p) => p[0] ?? ""),
    SaveFile: (t, n, f) => pick("save", t, n, f).then((p) => p[0] ?? ""),
    OpenReportURL: (url) => inv("open_url", { url }),
    Dock: (side) => inv("dock", { side }),
    Undock: () => inv("undock"),
    SetOnTop: (on) => inv("set_on_top", { on }),
    Docked: () => inv("docked"),
  } } };
  window.runtime = {
    EventsOn: (name, fn) => listeners.set(name, [...(listeners.get(name) ?? []), fn]),
    BrowserOpenURL: (url) => void inv("open_url", { url }),
    WindowFullscreen: () => void inv("fullscreen", { on: true }),
    WindowUnfullscreen: () => void inv("fullscreen", { on: false }),
  };
})();
