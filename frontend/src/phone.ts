// onPhone says whether the page is at phone width, where phone.css lays it out and shell/phonebar.ts is the navigation.

export const PHONE = "(max-width: 700px)";

export function onPhone(): boolean {
  return typeof matchMedia === "function" && matchMedia(PHONE).matches;
}

// inPhoneApp says whether this is the Android app (mobile.ts), which can choose files but not folders, and has no other
// programs beside it to talk to.
export function inPhoneApp(): boolean {
  return typeof document !== "undefined" && !!document.documentElement.dataset.phone;
}
