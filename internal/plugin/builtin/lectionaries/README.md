# Lectionaries

Turn it on in Settings → Plugins. It comes with these:

- the Sundays and holy days of the 2019 Book of Common Prayer
- the Sunday readings and the daily lessons of the 1928 and 1979 Books of Common Prayer
- the Sundays and great feasts of the 1962 Roman Missal
- the Orthodox daily readings in Slavic use, on the new or the old calendar

For any other lectionary, choose the folder that holds your lectionary files. Then:

- **Reading plans**: New, and pick a lectionary. It becomes a plan with each day's readings on its date.
- **Reader and Study**: the verses your lectionary plans appoint are tinted.
- **Sermons**: "From the lectionary" in a sermon adds a date's readings to it.

Each has its own switch in the plugin's settings.

The 1979 daily office has each day's psalms for morning and evening and its three lessons, in the book's two-year
cycle; holy days take the day's place. The lessons are one list, to share between morning and evening as you like.
The readings are from [reubenlillie/daily-office](https://github.com/reubenlillie/daily-office) (MIT).

The 1928 list is the book's Epistle and Gospel for each Sunday and holy day, one year's cycle. Its references were
worked out from the printed propers, whose text is the King James Version. A holy day that falls on a Sunday is
listed beside the Sunday.

The 1928 psalms and lessons are the tables the book has carried since 1943, for Morning and Evening Prayer on every
day, with the holy days and their eves listed beside the day. Sundays have several appointed choices, given as one
reading with "or" between them; the first is the one attached. Left out: the table's footnotes on changing a holy
day's lesson by season, the autumn Ember Days' optional lessons, and the occasional services. Psalm verses follow
the Prayer Book's numbers, which can differ by a verse from a Bible's. Taken from
[the tables at justus.anglican.org](https://justus.anglican.org/resources/bcp/1928/Lectionary_1945.pdf).

The 1979 Sunday list is the book's own three-year table for Sundays and holy days. The Episcopal Church now reads
the Revised Common Lectionary on Sundays.

The 1962 list is the Epistle and Gospel of the Missal used for the traditional Latin Mass: Sundays, the Triduum and
the greatest feasts, not weekdays or most saints. A feast on a Sunday is listed beside it, except Christ the King,
which takes the Sunday's place. The references are read from
[DivinumOfficium](https://github.com/DivinumOfficium/divinum-officium) (MIT).

It is not the lectionary used at most Catholic Masses since 1970. That one belongs to the Holy See and the bishops'
conferences, and the [US bishops](https://www.usccb.org/offices/new-american-bible/permissions) say licences for
apps are not available, so it is not included.

The Orthodox readings are the Liturgy's Epistle and Gospel for each date, with the Old Testament readings of Lent
and feasts. Matins Gospels and the Hours of the feasts are left out. The rules and tables come from
[orthocal-python](https://github.com/brianglass/orthocal-python) (MIT). They agree with what oca.org listed for
most dates of 2023 to 2027; where they differ it is mostly which saint's readings are added, or a passage starting
a verse apart. Old Testament references follow the Greek Bible, so a few land a little off in an English one. The old
calendar dates are right from 1900 to 2099.

The 2019 list is the Anglican Church in North America's Sunday, holy day and commemoration table. It does not
include that book's daily office.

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
- `bcp1928-office`, the daily lessons of the 1928 book. Every entry is under `all`.
- `missal1962`, the Sundays and great feasts of the 1962 Roman Missal. Every entry is under `all`; the names are in
  [src/calendar1962.ts](src/calendar1962.ts).
- `bcp1979-sunday`, the Sundays and holy days of the 1979 book. Years are `A`, `B` and `C`.
- `bcp1979`, the Episcopal Church's 1979 daily office. Years are `one` and `two`, and the days are named as in
  [src/calendar1979.ts](src/calendar1979.ts), such as `"lent-1-mon/1"`.
