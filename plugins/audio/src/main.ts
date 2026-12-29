// Audio Bibles: the recordings Glossa's Bible audio player offers. Each catalogue is one place they come from.
// See ../README.md.

import { bibleBrain, language } from "./biblebrain";
import { bsb } from "./bsb";
import { Catalogue, Recording, plain } from "./catalogue";

const catalogues: Catalogue[] = [bsb, bibleBrain];

// One catalogue that fails (a refused key, say) leaves the others listed, with its words beside them.
async function sources(): Promise<{ sources: Recording[]; problem?: string }> {
  const out: Recording[] = [];
  const problems: string[] = [];
  for (const c of catalogues) {
    try {
      for (const r of await c.recordings()) out.push({ id: `${c.id}/${r.id}`, name: r.name });
    } catch (e) {
      problems.push((e as Error).message);
    }
  }
  return { sources: out, problem: problems.join(" ") || undefined };
}

glossa.register({
  async audio(call) {
    if (call.type === "sources") return sources();
    const slash = call.source.indexOf("/");
    const c = catalogues.find((x) => x.id === call.source.slice(0, slash));
    if (slash < 0 || !c) throw plain("There is no such recording.");
    return c.chapter(call.source.slice(slash + 1), call.book, call.chapter);
  },
  async status() {
    return [{ text: "To listen, open a Bible in the Reader and choose Listen.", tone: "ok" as const }];
  },
  async button({ id }) {
    if (id !== "test") return;
    if (!(await glossa.secret.get())) throw plain("Save your Bible Brain key first.");
    const found = await bibleBrain.recordings();
    glossa.ui.notice(found.length
      ? `The key works. ${found.length} recordings in ${await language()}.`
      : `The key works, but Bible Brain lists no recordings in ${await language()} for it.`);
  },
});
