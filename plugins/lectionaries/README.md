# Lectionaries

Turn it on in Settings → Plugins. It comes with the Sunday Epistle and Gospel of the 1928 Book of Common Prayer and
the daily office of the 1979 book. For any other
lectionary, choose the folder that holds your lectionary files. Then:

- **Reading plans**: New, and pick a lectionary. It becomes a plan with each day's readings on its date.
- **Reader and Study**: the verses your lectionary plans appoint are tinted.
- **Sermons**: "From the lectionary" in a sermon adds a date's readings to it.

Each has its own switch in the plugin's settings.

The 1979 daily office has each day's psalms for morning and evening and its three lessons, in the book's two-year
cycle; holy days take the day's place. The lessons are one list, to share between morning and evening as you like.
The readings are from [reubenlillie/daily-office](https://github.com/reubenlillie/daily-office) (MIT).

The 1928 list is the book's Epistle and Gospel for each Sunday and holy day, one year's cycle. Its references were
worked out from the printed propers, whose text is the King James Version. A holy day that falls on a Sunday is
listed beside the Sunday. It does not include the book's table of psalms and lessons for Morning and Evening Prayer.

## A lectionary file

A `.json` file in the folder:

```json
{
  "format": "openglossa-lectionary",
  "calendar": "bcp2019",
  "name": "My lectionary",
  "source": "Where the list came from",
  "days": {
    "advent-1": { "name": "First Sunday of Advent", "A": ["Psalm 1"], "B": ["Psalm 2"], "C": ["Psalm 3"] },
    "andrew": { "name": "Andrew", "all": ["Psalm 4"] },
    "christmas-day/2": { "name": "Christmas Day, second service", "all": ["Psalm 5"] }
  }
}
```

`calendar` is one of:

- `bcp2019`, the Anglican Church in North America's 2019 prayer book. Years are `A`, `B` and `C`. A daily lectionary
  lists its days by month and day, such as `"01-09/1"` for morning and `"01-09/2"` for evening. The names of the
  other days are in [src/calendar.ts](src/calendar.ts).
- `bcp1928`, the Sundays and holy days of the 1928 book. Every entry is under `all`; the names are in
  [src/calendar1928.ts](src/calendar1928.ts).
- `bcp1979`, the Episcopal Church's 1979 daily office. Years are `one` and `two`, and the days are named as in
  [src/calendar1979.ts](src/calendar1979.ts), such as `"lent-1-mon/1"`.
