# Design spec

One set of rules for every screen, desktop and phone. Apple's Human Interface Guidelines are the base; where
they give no number, the rule comes from one of the other systems named beside it. When two rules disagree,
the one that is easier to use and to read wins.

## Spacing

One scale, on a 4px grid (Fluent 2 ramp, Carbon and Atlassian tokens). Padding, margin and gap use these and
nothing else. 1px and 2px are allowed for borders and optical nudges.

| Token | px | Use |
|---|---|---|
| `--space-1` | 4 | icon to its caption, tight pairs |
| `--space-2` | 8 | between controls, inside compact controls |
| `--space-3` | 12 | inside buttons, fields and rows |
| `--space-4` | 16 | inside cards, phone page sides |
| `--space-5` | 20 | beside Bible text on a phone |
| `--space-6` | 24 | between groups, desktop page padding |
| `--space-8` | 32 | between sections |
| `--space-10`, `-12`, `-16` | 40, 48, 64 | page ends and empty states |

Rhythm (Atlassian): related things sit closer than unrelated things. Group by surface and space before lines.

## Type

System font for the interface; the reading font only for Bible and book text, which follows the person's own
size setting. Sizes are in rem, so text scaling works. Weights are 400, 600 and 700 (Apple: no light weights).

| Token | px | Use |
|---|---|---|
| `--text-xs` | 12 | captions, rail names (Apple's minimum is 10 on Mac, 11 on iOS) |
| `--text-s` | 13 | hints, table headings, badges |
| `--text-m` | 15 | body and controls |
| `--text-l` | 17 | section headings, phone rows |
| `--text-xl` | 20 | page sub-headings |
| `--text-2xl` | 24 | page titles |
| `--text-3xl` | 28 | phone page titles, and a large title on an otherwise empty page |

Headings and labels are written as sentences, not in capitals. Generated book covers are pictures and keep their
own lettering and spacing.

## Shape

| Token | px | Use |
|---|---|---|
| `--radius-xs` | 4 | marks inside text, small swatches |
| `--radius-s` | 8 | chips in dense places |
| `--radius-m` | 12 | fields, rows, menu items |
| `--radius-l` | 16 | cards, sheets, popovers |
| `--radius-xl` | 24 | bottom sheets on a phone |
| `--radius-full` | round | buttons, tabs, search box |

## Controls and targets

| Token | px | Use |
|---|---|---|
| `--control-s` | 28 | the smallest thing clicked with a mouse (Apple, Mac default) |
| `--control-m` | 32 | desktop buttons and rows |
| `--control-l` | 40 | fields and main actions |
| `--control-touch` | 44 | anything tapped on a phone (Apple, iOS) |

A tick box or radio may be 18px because its label is part of the target.

## Layout and grid

| Width | Class | Layout |
|---|---|---|
| up to 700px | compact | one column, bottom bar, bottom sheets, 16px sides |
| 701 to 1199px | medium | rail and one page; side panels narrow |
| 1200px and up | expanded | rail, page and study tools side by side |

Material 3 puts the compact limit at 600px. Glossa keeps 700px, because the desktop rail and panels do not fit
below it.

- Page padding: 16px compact, 24px above and 32px beside otherwise.
- Reading text: at most 46rem wide unless the person chooses full width. Forms and search: 52rem.
- Card grids fill columns of at least 11rem with 16px gutters (Carbon; Ant Design's gutters of 16 + 8n).
  Glossa has no dashboard, so it needs no fixed 24-column grid. A future one uses 24 columns with 16px gutters.

## Accessibility

- Text contrast at least 4.5:1, or 3:1 for text of 24px or bold 19px and up, in light and dark.
- Edges that are needed to find a control (tick boxes, switches) at least 3:1.
- Never colour alone: a chosen chip has a tick, the current place has a filled shape.
- A visible focus ring on everything reachable by keyboard.
- "Reduce motion" stops animation and sliding. "Increase contrast" darkens quiet text and lines.

## Choices that stand

Made by the owner on the phone, and kept even where the scale would round them: the bottom bar is 60px with
three items; the navigation menu keeps its tighter rows, 6px gaps and 14px group corners; Settings uses larger
text (1.18rem list rows, 1.1rem page text, 1rem hints); no padding is added around Bible text.

## Sources

[Apple HIG](https://developer.apple.com/design/human-interface-guidelines) (layout, typography, accessibility),
[Fluent 2](https://fluent2.microsoft.design/layout), [Ant Design](https://ant.design/components/grid),
[Material 3 window size classes](https://developer.android.com/develop/adaptive-apps/guides/use-window-size-classes),
[Atlassian spacing](https://atlassian.design/foundations/spacing),
[Carbon spacing](https://carbondesignsystem.com/elements/spacing/overview/) and
[2x grid](https://carbondesignsystem.com/elements/2x-grid/overview/).
