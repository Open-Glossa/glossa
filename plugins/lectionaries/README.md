# Lectionaries

Turn it on in Settings → Plugins, then choose the folder that holds your lectionary files. Then:

- **Reading plans**: New, and pick a lectionary. It becomes a plan with each day's readings on its date.
- **Reader and Study**: the verses your lectionary plans appoint are tinted.
- **Sermons**: "From the lectionary" in a sermon adds a date's readings to it.

Each has its own switch in the plugin's settings.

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

`calendar` is `bcp2019` (the Anglican Church in North America's 2019 prayer book), the only one so far. A daily
lectionary lists its days by month and day, such as `"01-09/1"` for morning and `"01-09/2"` for evening. The names of
the other days are in [src/calendar.ts](src/calendar.ts).
