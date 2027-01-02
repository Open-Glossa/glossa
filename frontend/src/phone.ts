// onPhone says whether the page is at phone width, where phone.css lays it out and shell/phonebar.ts is the navigation.

// A folding phone opened out is still a phone: a touch screen whose shape is near square, up to 900 px. The screen's shape is
// asked about, not the page's, so the keyboard coming up does not change the layout. A phone held sideways is wider than
// 700 px and no more than 500 px high.
export const PHONE = "(max-width: 700px), (max-device-width: 900px) and (min-device-aspect-ratio: 79/100) and (max-device-aspect-ratio: 5/4) and (pointer: coarse), (max-device-height: 500px) and (pointer: coarse)";

export function onPhone(): boolean {
  return typeof matchMedia === "function" && matchMedia(PHONE).matches;
}

// inPhoneApp says whether this is the Android app (mobile.ts) or the web version (web.ts), which can choose files but not
// folders, and have no other programs beside them to talk to.
export function inPhoneApp(): boolean {
  if (typeof document === "undefined") return false;
  const { phone, web } = document.documentElement.dataset;
  return !!(phone || web);
}

// saveLabel names the export command: a phone and the web version cannot print, so they only offer to save.
export function saveLabel(): string {
  return inPhoneApp() ? "Save as…" : "Print or save…";
}

// inWebApp says whether this is the web version (web.ts).
export function inWebApp(): boolean {
  return typeof document !== "undefined" && !!document.documentElement.dataset.web;
}
