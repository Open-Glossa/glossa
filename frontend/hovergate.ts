// A phone keeps :hover on whatever was last tapped, so a highlighted button turned pale, or invisible,
// after it was used. This moves hover paint into @media (hover: hover), where only a mouse or pen
// sees it. Rules that show or hide a control on hover are left alone: on a phone a tap is what shows it.
import type { Plugin } from "postcss";

const PAINT = /^(background|color|border|box-shadow|transform|filter|text-decoration|outline)/;
const HOVER = /:hover/;
const hovers = (selector: string) => HOVER.test(selector.replace(/:not\([^()]*\)/g, ""));

export const hoverGate: Plugin = {
  postcssPlugin: "glossa-hover-gate",
  Once(root, { AtRule }) {
    root.walkRules((rule) => {
      if (!HOVER.test(rule.selector)) return;
      // Already gated, including the copies made below, which the walk visits too.
      const parent = rule.parent;
      if (parent?.type === "atrule" && /hover:\s*hover/.test((parent as unknown as { params: string }).params)) return;
      const over = rule.selectors.filter(hovers);
      if (!over.length || !rule.nodes.every((n) => n.type !== "decl" || PAINT.test(n.prop))) return;
      const rest = rule.selectors.filter((s) => !hovers(s));
      const media = new AtRule({ name: "media", params: "(hover: hover)" });
      media.append(rule.clone({ selectors: over }));
      rule.after(media);
      if (rest.length) rule.selectors = rest;
      else rule.remove();
    });
  },
};
