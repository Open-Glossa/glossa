# Audio Bibles

Turn it on in Settings → Plugins, and the Bible reader gets "Listen to a recording". Turned off, that is gone.

Recordings stream while you listen; nothing is saved.

## Where the recordings come from

- **Berean Standard Bible** (public domain), from the Free Use Bible API. Needs nothing.
- **[Bible Brain](https://www.faithcomesbyhearing.com/audio-bible-resources/bible-brain)** (Faith Comes By Hearing), with
  your own key from <https://4.dbt.io/api_key/request>. Paste it in the plugin's settings and set a language code. Their
  [licence](https://www.faithcomesbyhearing.com/bible-brain/license) applies to you: the content must stay free and you
  may not share your key.

The Bible Brain part is written from the API description at <https://4.dbt.io/open-api-4.json>, which calls the chapter
answer only "an object". Its reading of that answer, and the hosts the recordings come from, still need checking with a
real key.

## Adding another source

Write a catalogue like `src/bsb.ts` (see `src/catalogue.ts`), add it to the list in `src/main.ts`, and add its hosts to
the permissions in `plugin.json`. A separate plugin can add recordings to the same player too: see "Recordings for the
audio player" in `docs/plugins.md`.
