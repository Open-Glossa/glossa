// The Search tab: the Search page (views/search.ts) inside a study pane. A verse found opens as a Bible tab
// beside it, so the results stay where they were.

import { h } from "../dom";
import { run, type Ref } from "../api";
import { setModules, state } from "../state";
import { searchView } from "../views/search";
import type { DocHost, DocView } from "./view";

export function searchDoc(host: DocHost): DocView {
  const view = searchView({
    id: host.tab().id,
    words: host.tab().target ?? "",
    keep: (target) => host.update({ target }),
    async verse(ref, module) {
      const p = await run<Ref>("verse.parse", { ref }).catch(() => null);
      if (!p) return false;
      if (module && !state.modules.includes(module)) setModules([module, ...state.modules]);
      host.go(p.display);
      host.open({ kind: "bible" });
      return true;
    },
    note: (target) => host.open({ kind: "note", target }),
  });
  void view.show();
  return { el: h("div", { class: "doc doc-search" }, view.el), focus: view.focus, destroy() {} };
}
