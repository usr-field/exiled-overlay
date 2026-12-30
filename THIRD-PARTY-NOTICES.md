# Third-party notices — Exiled Overlay

This project stands on the shoulders of the Path of Exile tooling
community. The following notices record whose work we studied, under
what license, and how.

---

## Exiled Exchange 2

**Project:** Exiled Exchange 2 (https://github.com/Kvan7/Exiled-Exchange-2)
**Author:** Kvan7
**License:** MIT (below)

Portions of this project's *behavior* were informed by study of the
open-source Exiled Exchange 2 project — including its price-check filter
default states, its stat-range seed looseness (factory `searchStatRange`
of 10), its Normal-rarity percent-100 handling, and its general
price-check UX patterns. All such behavior was re-derived from public
source and observation, then **reimplemented in Rust from scratch
for a GTK4 layer-shell environment**. No TypeScript source code from the
project appears in this codebase.

**One small piece is copied as-is:** the list of weapon categories for
which physical DPS matters (EE2's `isPdpsImportant`: OneHandedAxe,
TwoHandedAxe, OneHandedSword, TwoHandedSword, OneHandedMace,
TwoHandedMace, Bow, Warstaff, Crossbow, Spear, Flail), kept verbatim as
`PDPS_IMPORTANT` in `src/panel_item.rs`. It is used under the MIT
license below.

### Lineage note

Exiled Exchange 2 is a fork of **Awakened PoE Trade** by SnosMe
(Alexander Drozdov); the LICENSE file in the EE2 repository carries the
original pre-fork copyright. Credit is owed to *both* origins:

- **Awakened PoE Trade** — SnosMe (Alexander Drozdov), MIT — the
  ancestral price-check implementation whose filter-creation logic
  EE2 inherited.
- **Exiled Exchange 2** — Kvan7, MIT — the PoE2 adaptation we studied.

### MIT License

> Copyright (c) 2020 Alexander Drozdov
>
> Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

Checked 2026-11-22: this text matches the LICENSE file of Exiled Exchange
2 and of Awakened PoE Trade word for word (both carry the same copyright
line, from the original project).

---

## Reference trade-site deep-link specimens

The deep-link URL envelope shipped by this project's "Open on Trade"
feature was reverse-engineered by decoding working search URLs produced
by an existing trade-site-linked price-check tool used as a reference
specimen. No code was obtained from that tool; only the structure of its
publicly-generated URLs was studied.

---

## Interface icons

The small interface icons in `assets/icons/ui/` are unchanged copies,
built into the program so it looks the same on every desktop:

- **Adwaita icon theme** 51.0 (https://gitlab.gnome.org/GNOME/adwaita-icon-theme),
  GNOME Project: CC-BY-SA-3.0 or LGPL-3.0-only, used under LGPL-3.0.
- **GTK** 4.24 built-in icons (https://gitlab.gnome.org/GNOME/gtk),
  The GTK Team: LGPL-2.1-or-later.
- **adw-gtk3** 6.5 tick mark (https://github.com/lassekongo83/adw-gtk3):
  LGPL-2.1-only.

Which file comes from where is listed in `assets/icons/ui/README.md`.

---

*Our approach: ideas aren't copyrightable; their code text is. We
reimplement in Rust rather than copy, and credit each origin.*