# Design spec

For every screen, desktop and phone. Follow Apple's Human Interface Guidelines. Where Apple gives no number,
use the ones here. If two rules clash, pick the one that is easier to use and read.

The design lead (`.claude/agents/design-lead.md`) applies these rules and decides what they don't cover.

## Judgement

Drawn from the books the owner chose (see Sources), in our own words. The specific rules further down win where
they say something different.

**Start from the task**

- Say what the person is there to do in one sentence before drawing the screen. Put that first and make it the
  most prominent thing.
- Design for someone in a hurry who is interrupted and reads nothing: they scan, take the first thing that looks
  right, and learn by trying.
- Design for the ordinary reader. The expert's precise control sits one step away.
- Include the steps before and after the main one: how they got here, and what they want next.
- Ask why something exists before changing it. A fix goes where the fault is: a wrong feature, a wrong order of
  steps, a wrong layout or only wrong paint.
- Arrange things by how readers think of them, never by how the code or a file stores them.

**Make it simpler, in this order**

1. Remove: words, choices, controls and decoration that don't help the task. A request for a feature is not yet
   a reason to show it. Removing a feature is the owner's call.
2. Group: a few groups with clear edges, by what people do, not by how the code stores it.
3. Tuck away: rare things go behind one well-named step, in the same place every time. The app never rearranges
   itself to guess what someone wants.
4. Move the work to the app: pick a good default, remember the last choice, accept input however it is typed.

Anything new should also take something away if it can. The phone can still do everything the computer can:
what is used often or in a hurry is close, the rest a few clear taps away.

**Make it obvious**

- Nothing leaves the person wondering where they are, what can be tapped or what a word means. The chosen thing
  is clearly chosen. A page's title matches what was tapped to get there.
- What can be tapped looks it without hovering. Don't remove the edge or fill that shows it just to look clean.
- Size, weight and space show importance. Only one thing stands out. If everything is highlighted, nothing is.
- Related things sit close and look alike; different things look clearly different, not slightly. Line things up.
- Use the usual control and place. Invent only when the new way is clearly better.
- Let people see choices rather than remember them. Label an icon unless everyone knows it.
- One word for one thing, the reader's word. Put the telling word first in a label or list row.
- A control sits by what it changes and is laid out the same way round. One control does one job; a mode looks
  different from normal.
- A list has one clear order a reader would expect: Bible order, name, date or most used. The most important
  choice goes first, or last.
- Each step should make sense from the one before. That matters more than counting taps.

**Keep people safe and in control**

- Prevent the mistake rather than explain it: offer only what can work.
- Prefer undo to "Are you sure?". Confirm only what can't be undone, and say what will happen.
- Every action shows it worked, at once, where the person is looking.
- Don't interrupt. A notice waits for a quiet moment and never covers what someone is using.
- A default is what most people want. Warnings are rare, or nobody reads them.
- A finished task says what happened and offers the next step, such as opening what was just made.
- Dragging and swiping are shortcuts. The same thing can also be done with a button or menu and the keyboard.

**Judge the built screen**

- Squint at it: the eye should land on the main thing, then move in one clear path. If it bounces, it's busy.
- Looks matter: a tidy, attractive screen is felt to be easier. Ugly is a fault.
- Watching a person try it beats arguing about it.

## Spacing

4px grid. Use only these for padding, margin and gap. Borders and small nudges may use 1px or 2px.

| Token | px | Use |
|---|---|---|
| `--space-1` | 4 | icon to caption |
| `--space-2` | 8 | between controls, inside small ones |
| `--space-3` | 12 | inside buttons, fields, rows |
| `--space-4` | 16 | inside cards, sides of a phone page |
| `--space-5` | 20 | beside Bible text on a phone |
| `--space-6` | 24 | between groups, top of a desktop page |
| `--space-8` | 32 | between sections, sides of a desktop page |
| `--space-10`, `-12`, `-16` | 40, 48, 64 | page ends, empty screens |

- Put related things closer together.
- Separate groups with space or a background before adding a line.

## Type

- Interface: system font. Bible and book text: reading font, at the size the reader picks.
- Sizes in rem, so text scaling works.
- Weights: 400, 600, 700. Nothing lighter.
- Headings and labels in sentence case, not capitals. Book covers are pictures and can do what they like.

| Token | px | Use |
|---|---|---|
| `--text-xs` | 12 | captions, rail names |
| `--text-s` | 13 | hints, table headings, badges |
| `--text-m` | 15 | body, controls |
| `--text-l` | 17 | section headings, phone rows |
| `--text-xl` | 20 | subheadings |
| `--text-2xl` | 24 | page titles |
| `--text-3xl` | 28 | phone page titles, title on an empty page |

Never go below 10px on Mac or 11px on iOS.

## Dark colours

Dark uses the logo's navy (`#14213d`) and gold (`#f1d023`). Night navy is the default. Ink and navy, with a near-black
page, is a choice in Settings → Appearance. Every theme, built in or installed, is picked there, under Theme.

| Use | Night navy | Ink and navy |
|---|---|---|
| Page | `#0c1427` | `#0e1014` |
| Panels, bars, side bar | `#14213d` | `#171b24` |
| Lines | `#263659` | `#272d3b` |
| Text | `#eef1f7` | `#eceef2` |
| Quiet text | `#a5b0c8` | `#a6abb8` |
| Buttons, links, verse numbers | `#f1d023` | `#f1d023` |
| Text on gold | `#14213d` | `#14213d` |

Don't write dark colours out in a screen; use the tokens at the top of `style.css`.

## Corners

| Token | px | Use |
|---|---|---|
| `--radius-xs` | 4 | marks in text, small swatches |
| `--radius-s` | 8 | chips in tight places |
| `--radius-m` | 12 | fields, rows, menu items |
| `--radius-l` | 16 | cards, sheets, popovers |
| `--radius-xl` | 24 | phone bottom sheets |
| `--radius-full` | round | buttons, tabs, search box |

## Popovers

- A popover or sheet that leads somewhere else ("All settings…") does it with a full-width row and an arrow, under a
  line (`popRow`). Never an underlined link.
- Underlined links are only for words inside a sentence.

## Names and places

- A button does what its name says: one called Settings opens Settings.
- A control that works on one pane sits with that pane (Find), not on the rail.
- A phone never opens a menu from a menu: what a computer keeps under More is rows in the phone's Menu.
- A card for something done daily shows today's part first; what is done rarely sits under its ⋯.

## Explanations

- Usability comes before looks. Nothing that makes a screen look cleaner may make it harder to use.
- No ? marks. The name itself carries the explanation (`named`): hovering the words shows it. Where the name is a
  control's label, pressing it still works the control, and the line shows on keyboard focus and on touch screens.
  Other names show the line when pressed.

## Control sizes

| Token | px | Use |
|---|---|---|
| `--control-s` | 28 | smallest mouse target |
| `--control-m` | 32 | desktop buttons and rows |
| `--control-l` | 40 | fields, main actions |
| `--control-touch` | 44 | anything tapped on a phone |

Tick boxes and radios may be 18px, because tapping the label works too.

## Layout

| Width | Layout |
|---|---|
| up to 700px | one column, bottom bar, bottom sheets |
| 701 to 1199px | rail and one page, narrow side panels |
| 1200px and up | rail, page and study tools side by side |

- The break is at 700px because the rail and panels don't fit below it.
- A phone held sideways (a touch screen up to 500px high) keeps the phone layout, and so does a folding phone opened out.
- On a phone, Back retraces the screens, two fingers resize the page, and a swipe across a Bible turns the chapter.
- Page padding: 16px on a phone. On desktop, 24px top and 32px sides.
- Reading text: 46rem wide at most, unless the reader picks full width.
- Forms and search: 52rem wide at most.
- Card grids: columns at least 11rem, 16px gaps.
- No 24-column grid. If a dashboard ever needs one, use 16px gaps.

## First run and empty screens

- With no Bible installed, one screen: Pick a Bible. No tour.
- One tip at a time, closed for good once used.
- Getting started is one line at the top of the Menu until opened, never over the text. Only new users see it.
- Menus put what is used most first. Settings and Help stay together. Window and rail choices sit one step in.
- A new tab offers Bible, Library, Search, Documents and New note. The Bible button shows the passage it opens at.
- Search is one box over Bibles, books, notes and Greek and Hebrew words. Results are grouped under the same names as the chips, Bibles first.
- The phone's bottom bar marks Reader only. Menu opens a sheet and is never marked.
- Study tools are the right sidebar on every width. A phone slides them in from the right, from the button at the top of the Reader or of a note; they are not in the Menu.
- A phone's page titles are one size, with or without a ? beside them.
- Documents lists what you made by kind: Notes, Sermons, Highlights, Lists, Reading plans, with Reports, Templates and Bin set apart. A computer has the list in a column; a phone has it as a page.
- New offers Note, Sermon, List, Reading plan, Handwritten note, then From a template. Inside a kind, New makes that kind. While a form for a new thing is open, its button is the main one.
- The Library page shows search, Filter, Add books and the books. Everything else is in the Filter panel (a sheet on a phone).
- An empty screen has an icon, a title, one line and at most one main button (`emptyState`).

## Before a screen change merges

Do the task it serves as someone using the app for the first time, from where they would start, and look at the screen
at each step. A screen is not done if:

- the way in is not visible from where the task starts, or a label does not match what opens;
- it needs a sentence to explain a control: change the control;
- it takes a step, a choice or a long pointer trip the app could have saved;
- it shows an id, a code or an error where a person expects words.

Fix what you find before merging. The design lead gives the verdict; the owner is asked only about what the app
is or does.

## Accessibility

- Text contrast: 4.5:1. Large text (24px, or 19px bold): 3:1. Light and dark.
- Tick box and switch edges: 3:1.
- Don't rely on colour alone. A chosen chip gets a tick. The current page gets a filled shape.
- Every keyboard control shows a focus ring.
- Everything works by keyboard. Every field has a label, headings are real headings in order, and a picture that
  carries meaning has text for screen readers.
- Every button reacts when it is tapped or pressed.
- Hover looks are for a mouse only. A phone keeps them on whatever was last tapped (the build does this, `hovergate.ts`).
- Try each screen with very long names, long web addresses, large text and a 320px screen. Nothing runs off the side or is cut short without a way to see it.
- Say what went wrong in plain words, next to where it happened, with what to do. No program codes.
- An action keeps the same name everywhere.
- A choice is named, not described. No line of text under each theme or option; put anything that must be said behind the name.
- A page title has no line of explanation under it. A count may sit there; anything else goes behind the title.
- Reduce motion turns off animation and sliding.
- Increase contrast darkens faint text and lines.

## Phone exceptions

The owner chose these. Keep them even where they're off the scale.

- Bottom bar: 60px, three items.
- Navigation menu: tight rows, 6px gaps, 14px group corners.
- Settings: 1.18rem list rows, 1.1rem page text, 1rem hints.
- No extra padding around Bible text.

## Sources

- Steve Krug, *Don't Make Me Think, Revisited*
- Giles Colborne, *Simple and Usable*
- Jesse James Garrett, *The Elements of User Experience*
- Lidwell, Holden and Butler, *Universal Principles of Design*
- [Apple HIG](https://developer.apple.com/design/human-interface-guidelines)
- [Fluent 2 layout](https://fluent2.microsoft.design/layout)
- [Ant Design grid](https://ant.design/components/grid)
- [Material 3 window sizes](https://developer.android.com/develop/adaptive-apps/guides/use-window-size-classes)
- [Atlassian spacing](https://atlassian.design/foundations/spacing)
- [Carbon spacing](https://carbondesignsystem.com/elements/spacing/overview/) and
  [grid](https://carbondesignsystem.com/elements/2x-grid/overview/)
