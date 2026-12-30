// How a footnote is written in the Markdown a note or sermon is saved as: ^[words, *marks* and
// [@citations]], where its mark goes, as in Pandoc and Obsidian. A bracket with no partner is written
// with a backslash before it. internal/export/markdown.go reads the same form.

import { parseCite } from "./citeformat";

const BS = "\x5c";

// parseFootnote reads a footnote at the start of s: its words, and how many characters it took.
export function parseFootnote(s: string): { note: string; len: number } | null {
  if (!s.startsWith("^[")) return null;
  let out = "";
  let depth = 0;
  for (let i = 2; i < s.length; i++) {
    const ch = s[i];
    if (ch === "[") {
      const c = parseCite(s.slice(i));
      if (c) {
        out += s.slice(i, i + c.len);
        i += c.len - 1;
        continue;
      }
      depth++;
    } else if (ch === "]") {
      if (depth === 0) return out.trim() ? { note: out, len: i + 1 } : null;
      depth--;
    } else if (ch === BS && (s[i + 1] === "[" || s[i + 1] === "]")) {
      out += s[++i];
      continue;
    }
    out += ch;
  }
  return null;
}

// footnoteMarkdown writes a footnote as parseFootnote reads it; one with no words is not written.
export function footnoteMarkdown(note: string): string {
  if (!note.trim()) return "";
  const open: number[] = [];
  const lone: number[] = [];
  for (let i = 0; i < note.length; i++) {
    if (note[i] === "[") {
      const c = parseCite(note.slice(i));
      if (c) i += c.len - 1;
      else open.push(i);
    } else if (note[i] === "]" && open.pop() === undefined) lone.push(i);
  }
  let out = "";
  let from = 0;
  for (const i of [...lone, ...open].sort((a, b) => a - b)) {
    out += note.slice(from, i) + BS;
    from = i;
  }
  return `^[${out}${note.slice(from)}]`;
}

// inlineFootnotes turns the other common way of writing footnotes ("[^1]" in the text and "[^1]: words"
// on a line of its own) into this one, for pasted text.
export function inlineFootnotes(text: string): string {
  const defs = new Map<string, string>();
  const rest: string[] = [];
  let id = "";
  for (const line of text.split("\n")) {
    const def = /^\[\^([^\]\s]+)\]:\s*(.*)$/.exec(line);
    if (def) {
      id = def[1];
      defs.set(id, def[2].trim());
    } else if (id && /^(?: {2,}|\t)\S/.test(line)) {
      defs.set(id, `${defs.get(id)} ${line.trim()}`.trim());
    } else {
      id = "";
      rest.push(line);
    }
  }
  if (!defs.size) return text;
  return rest.join("\n").replace(/\[\^([^\]\s]+)\]/g, (all, key: string) => (defs.get(key) ? footnoteMarkdown(defs.get(key)!) : all));
}

// withoutNotes leaves footnotes and citations out of a line, for a card or a list that shows its words.
export function withoutNotes(line: string): string {
  let out = "";
  for (let i = 0; i < line.length; i++) {
    const found = line[i] === "^" ? parseFootnote(line.slice(i)) : line[i] === "[" ? parseCite(line.slice(i)) : null;
    if (found) {
      if (line[i] === "[") out = out.replace(/ $/, "");
      i += found.len - 1;
    } else out += line[i];
  }
  return out;
}
