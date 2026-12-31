# ADR 0039: Plugins give the appointed readings; OpenGlossa bundles none

Status: Proposed (2026-12-31)

## Context

Preachers who follow a lectionary want the week's readings beside their sermons, and to start a sermon from them.
There are many lectionaries (prayer books old and new, the Revised Common Lectionary, Catholic, Orthodox), each
with its own calendar and its own terms of use. Jesse asked for a plugin that can hold several.

## Decision

- A plugin with the `lectionary` permission answers a `lectionary` handler: which lectionaries it has, and one
  week of one of them. It works out the church calendar itself, so each tradition brings its own.
- OpenGlossa draws the card above the sermons and reads the passages each reference names. The plugin draws nothing.
  With no such plugin on there is no card.
- The built-in Lectionaries plugin reads lectionary files from a folder the person picks, and knows the calendar of
  the 2019 Book of Common Prayer. It ships no readings.
- A list of readings goes into the public repository only after its terms have been checked and recorded.
