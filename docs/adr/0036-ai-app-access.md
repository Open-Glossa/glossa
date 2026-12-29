# 0036: What AI apps may do over MCP

## Decision

An app using `glossa mcp` reads but does not change the library until the person turns changes on. The person
can also keep notes, sermons, lessons and studies from such apps. What an AI writes into a note or sermon is
labelled "Written with AI". The server and the built-in assistant give models the same guidance on safety,
personal questions, quoting Scripture and drafting. Chosen by the owner on 29 December 2026, prompted by
https://faith.tools/posts/unofficial-rules-for-ai-apps-for-christians.md.

## Reasons

- An AI app can change many things quickly and may act on text it read, so changing should be a choice.
- Notes and sermons can be private, pastoral writing, and the app sends what it reads to its own model.
- A label keeps AI text from being taken later for the person's own words.

## Consequences

- People whose apps already write notes must turn changes on once.
- The list of commands open while writing is private is an allow list, so a new command stays closed until
  someone has checked it.
- Guidance to a model can be ignored; only reading and changing are enforced.
- The local API keeps its own per-app permissions (ADR 0019) and is not affected.
