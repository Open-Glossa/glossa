# Lectionaries

Turn it on in Settings → Plugins, then choose the folder that holds your lectionary files. In the New menu
under Sermons, choose "From the lectionary": pick or type a date, see its readings, and start a sermon dated
that day with the passages attached.

No readings come with it. The church calendar does: which day each Sunday and holy day is.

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

`calendar` is `bcp2019` (the Anglican Church in North America's 2019 prayer book), the only one so far. The names of
the days are in [src/calendar.ts](src/calendar.ts).
