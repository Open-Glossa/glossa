// A lectionary words a reading as it is read in church: "Psalm 80 or 80:1-7", "Isaiah 1:1-9, 16-20",
// "Romans 8:1-11(12-17)". This lists the passages to attach: the first choice, without verses in brackets.
// A reading it can't follow gives nothing, and is still shown as the lectionary words it.
export function passages(text: string): string[] {
  const t = text.replace(/[–—]/g, "-").split(" or ")[0]
    // Optional verses: straight after the book's name, or among its verses.
    .replace(/([A-Za-z]\.?) *(?:\([^)]*\)|\[[^\]]*\])/g, "$1 ")
    .replace(/\([^)]*\)|\[[^\]]*\]/g, ",")
    .replace(/:[ ,]+/g, ":");
  const out: string[] = [];
  let book = "", chapter = "";
  for (let part of t.split(/[,;]/).map((p) => p.trim()).filter(Boolean)) {
    const m = /^((?:[1-3] )?[A-Za-z][A-Za-z ]*?)\.? +(\d.*)$/.exec(part);
    if (m) [book, part, chapter] = [m[1], m[2], ""];
    else if (!book) return [];
    // "16-20" after "1:1-9" means verses of the same chapter.
    if (!part.split("-")[0].includes(":") && chapter) part = `${chapter}:${part}`;
    part = part.replace(/(\d)[abc]/g, "$1"); // half verses are attached whole
    out.push(`${book} ${part}`);
    const colon = part.split("-");
    const last = colon[colon.length - 1];
    if (part.includes(":")) chapter = last.includes(":") ? last.split(":")[0] : part.split(":")[0];
  }
  return out;
}
