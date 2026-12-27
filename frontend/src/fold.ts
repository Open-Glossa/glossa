// A phone with a hinge: two screens, or one folded half open. Android says where the hinge is (MainActivity), the page is
// kept to one side of it and the study tools take the other (fold.css).

export interface Fold {
  dir: "v" | "h"; // the hinge runs down the screen, or across it
  start: number; // the hinge's near and far edges, in page pixels from the left or the top
  end: number;
}

// Less than this on either side is no room for a page: with the keyboard up, say.
const MIN_SIDE = 240;

export function splitAt(fold: Fold | null, width: number, height: number): Fold | null {
  if (!fold) return null;
  const size = fold.dir === "v" ? width : height;
  return fold.start >= MIN_SIDE && size - fold.end >= MIN_SIDE && fold.end >= fold.start ? fold : null;
}

let hinge: Fold | null = null;

function apply(): void {
  const root = document.documentElement;
  const at = splitAt(hinge, window.innerWidth, window.innerHeight);
  if (!at) {
    delete root.dataset.fold;
    return;
  }
  root.dataset.fold = at.dir;
  root.style.setProperty("--fold-start", `${at.start}px`);
  root.style.setProperty("--fold-end", `${at.end}px`);
}

// setFold takes what Android says, as JSON; an empty string means there is no hinge to keep clear of.
export function setFold(json: string): void {
  const was = !!hinge;
  hinge = json ? (JSON.parse(json) as Fold) : null;
  apply();
  // Told only when the phone itself changes: the keyboard taking the second side for a moment is neither.
  if (!!hinge !== was) document.dispatchEvent(new CustomEvent(hinge ? "glossa:spanned" : "glossa:joined"));
}

export function watchFold(now: string): void {
  window.addEventListener("resize", apply);
  setFold(now);
}
