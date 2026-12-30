// The interface's own controls: a switch for on/off, segmented pills for two to four choices,
// chips for filters and Bible pickers, and tick boxes for lists. Each is a native input underneath,
// so the role (switch, radio in a radiogroup, checkbox), the keyboard (Space, arrow keys) and forms
// work as people expect; style.css draws them (see "Controls" there). Views that read their state
// from the page can keep using input:checked.

import { h, id } from "./dom";
import { icon } from "./icons";
import { refitPopover } from "./popover";

type Child = Node | string | null;

// named gives a name (or heading) its explanation, when there is something to explain: a tooltip when the
// pointer is on the words, and the text on the page when they are pressed (for touch and the keyboard).
// It returns the name and that line. hid lets a control point at the line as its description. Settings
// pages write the line out, so there a press on a switch's name works the switch, as any label does.
export function named(name: HTMLElement, text?: string, hid = id("tip")): [HTMLElement, HTMLElement | null] {
  if (!text) return [name, null];
  const line = h("small", { class: "hint tip-text", id: hid, hidden: true }, text);
  const mark = h("button", { type: "button", class: "tip", title: text, "aria-expanded": "false", "aria-controls": hid }, ...name.childNodes);
  mark.addEventListener("pointerenter", () => { if (mark.closest(".settings-section")) mark.removeAttribute("title"); });
  mark.addEventListener("click", () => {
    if (mark.closest(".settings-section")) {
      if (name instanceof HTMLLabelElement) name.control?.click();
      return;
    }
    line.hidden = !line.hidden;
    mark.setAttribute("aria-expanded", String(!line.hidden));
    refitPopover(); // a popover that grew stays on screen
  });
  name.append(mark);
  return [name, line];
}

// settingRow lays out one setting: its name on the left, the control on the right. The explanation is
// behind the name (named), or under it with shown, where the words are the point (Privacy, Commands).
// labelFor ties the name to an input so clicking it works the control.
export function settingRow(label: string, hint: string | undefined, control: HTMLElement, labelFor?: string, shown = false): HTMLElement {
  const lid = id("setting");
  const hid = hint ? lid + "-hint" : undefined;
  const name = labelFor
    ? h("label", { class: "setting-label", id: lid, for: labelFor }, label)
    : h("span", { class: "setting-label", id: lid }, label);
  const target = control.matches("input, [role=radiogroup]") ? control : control.querySelector("input, [role=radiogroup]");
  if (target && !labelFor) target.setAttribute("aria-labelledby", lid);
  if (target && hid) target.setAttribute("aria-describedby", hid);
  const [, line] = hint && !shown ? named(name, hint, hid) : [name, hint ? h("small", { class: "hint", id: hid }, hint) : null];
  return h("div", { class: "setting" },
    h("div", { class: "setting-text" }, name, line),
    h("div", { class: "setting-control" }, control));
}

// goRow is a setting that opens on its own page: the whole row is the button.
export function goRow(label: string, hint: string | undefined, onClick: () => void, value?: HTMLElement | string): HTMLButtonElement {
  return h("button", { type: "button", class: "setting setting-go", onclick: onClick },
    h("span", { class: "setting-text" }, h("span", { class: "setting-label" }, label), hint ? h("small", { class: "hint" }, hint) : null),
    h("span", { class: "setting-control" }, value ? h("span", { class: "setting-value" }, value) : null, icon("next"))) as HTMLButtonElement;
}

export interface SwitchOptions {
  label: string;
  checked: boolean;
  onChange(on: boolean): void;
  hint?: string;
}

// switchInput is the bare switch, for places that give it their own label.
export function switchInput(checked: boolean, onChange: (on: boolean) => void, attrs: Record<string, unknown> = {}): HTMLInputElement {
  const input = h("input", { type: "checkbox", role: "switch", class: "switch", checked, ...attrs });
  input.addEventListener("change", () => {
    input.setAttribute("aria-checked", String(input.checked));
    onChange(input.checked);
  });
  input.setAttribute("aria-checked", String(checked));
  return input;
}

// toggleSwitch is a setting row with a switch: on the right, with its name and hint on the left.
export function toggleSwitch(o: SwitchOptions): HTMLElement {
  const sid = id("switch");
  return settingRow(o.label, o.hint, switchInput(o.checked, o.onChange, { id: sid }), sid);
}

export interface SegmentedOptions<V extends string> {
  label: string; // the group's accessible name
  options: [V, string][];
  value: V;
  onChange(v: V): void;
  small?: boolean;
}

// segmented is a row of pills, one of which is chosen: a radiogroup of native radios.
export function segmented<V extends string>(o: SegmentedOptions<V>): HTMLElement {
  const name = id("seg");
  return h("div", { class: `seg${o.small ? " small" : ""}`, role: "radiogroup", "aria-label": o.label },
    o.options.map(([v, label]) => {
      const input = h("input", { type: "radio", class: "seg-input", name, value: v, checked: v === o.value });
      input.addEventListener("change", () => { if (input.checked) o.onChange(v); });
      return h("label", { class: "seg-opt" }, input, h("span", {}, label));
    }));
}

// segmentedValue reads a segmented control's current choice.
export function segmentedValue(el: HTMLElement): string {
  return el.querySelector<HTMLInputElement>("input:checked")?.value ?? "";
}

// setSegmented chooses v without telling the listener.
export function setSegmented(el: HTMLElement, v: string): void {
  for (const r of el.querySelectorAll<HTMLInputElement>("input")) r.checked = r.value === v;
}

export interface ChipOptions {
  label: string;
  checked: boolean;
  onChange?(on: boolean): void;
  value?: string;
  title?: string;
}

// chip is a rounded toggle for filters and pickers, ticked when on.
export function chip(o: ChipOptions): HTMLLabelElement {
  const input = h("input", { type: "checkbox", class: "chip-input", value: o.value ?? "", checked: o.checked });
  if (o.onChange) input.addEventListener("change", () => o.onChange!(input.checked));
  return h("label", { class: "chip-toggle", title: o.title }, input, h("span", { class: "chip-mark", "aria-hidden": "true" }), h("span", {}, o.label));
}

export interface TickOptions {
  label: string | Child[];
  checked: boolean;
  onChange?(on: boolean): void;
  value?: string;
  hint?: string;
  attrs?: Record<string, unknown>;
}

// tick is a tick box with its label, for choosing several items from a list.
export function tick(o: TickOptions): HTMLLabelElement {
  const input = h("input", { type: "checkbox", class: "tick-input", value: o.value ?? "", checked: o.checked, ...(o.attrs ?? {}) });
  if (o.onChange) input.addEventListener("change", () => o.onChange!(input.checked));
  return h("label", { class: "tick" }, input,
    h("span", { class: "tick-text" }, h("span", {}, o.label), o.hint ? h("small", { class: "hint" }, o.hint) : null));
}
