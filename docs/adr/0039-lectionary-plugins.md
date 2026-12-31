# ADR 0039: Lectionaries are a plugin that reads lectionary files; OpenGlossa bundles no readings

Status: accepted (2026-12-31)

## Context

Preachers who follow a lectionary want the readings for a date and a sermon started from them, usually weeks
ahead. There are many lectionaries (prayer books old and new, Catholic, Orthodox), and several belong to
publishers who limit reuse.

## Decision

- A built-in plugin, Lectionaries, does the whole job with the plugin API as it is: a menu entry, forms, one
  chosen folder to read, and `items.create` for the sermon. The app has no lectionary code.
- Readings come from JSON files the person puts in that folder. None ship with OpenGlossa.
- The plugin works out the church calendar. The only calendar so far is the 2019 Book of Common Prayer's.
- The date is chosen with the app's own date box (type it, or pick from a drop-down calendar), which every
  plugin gets from a form's `date` field.

## Consequences

Another calendar is a change to the plugin, not to the app. A readings page in the app itself, such as a
season at a glance, would need more than forms give.
