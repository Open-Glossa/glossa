# 0038: The store lists closed source plugins

Status: Accepted, 29 December 2026. Replaces the "OSI-approved only" rule for the store in ADR 0017.

## Decision

The user's words: "I'd like there to be closed source plugins, that's kinda the point. If Logos every decided to play ball with us, I imagine they'd not be willing to opensource their plugin." and "I want folks to be able to own the work they put into their plugins."

- The store accepts `LicenseRef-Proprietary` (the SPDX form for a licence of one's own) beside the open source licences. It stands alone, not inside an expression. The author's terms go in a `LICENSE` file in the zip.
- OpenGlossa labels such a plugin **Closed source** in Find new plugins, on the install screen and on the plugin's page. Versions before this one show the licence name as it is.
- It is reviewed like any other plugin. A maintainer must be able to read what it does: the shipped JavaScript is readable, or the author gives the source privately with the steps that build the same zip.
- The store still takes no payments, and a plugin still cannot carry books inside its zip. A seller's plugin signs the person in to the seller's server and adds what they bought with `books.add`.

## Reasons

- The plugin exception (ADR 0027) already lets a plugin have any licence, so the store was stricter than the licence.
- Publishers and sellers who will not publish their source can still offer a plugin.
- The review and the permission screen are what protect people, and they do not depend on the licence.
