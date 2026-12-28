<!-- Modified for Nutriterm 1.0 from v0.6.1 on 2026-12-20. -->
# Credits

nutriterm stands on the shoulders of an enormous amount of freely available data and open source software. Thank you to everyone who has contributed to the resources below.

## Food and nutrition data

### USDA FoodData Central

- **SR Legacy** (embedded in the binary) — [fdc.nal.usda.gov](https://fdc.nal.usda.gov/)
- **Branded Foods** (optional import) — [fdc.nal.usda.gov](https://fdc.nal.usda.gov/)
- **FNDDS** (embedded in the binary) — Food and Nutrient Database for Dietary Studies — [fdc.nal.usda.gov](https://fdc.nal.usda.gov/download-datasets/)

Published by the United States Department of Agriculture. As a work of the U.S. government, this data is in the public domain within the United States. Redistribution by nutriterm is permitted without restriction, but we credit USDA here out of respect for the decades of work this data represents.

### NIH Dietary Supplement Label Database (DSLD)

- [dsld.od.nih.gov](https://dsld.od.nih.gov/)

Published by the National Institutes of Health Office of Dietary Supplements. Also a work of the U.S. government and in the public domain within the United States.

### Open Food Facts

- [world.openfoodfacts.org](https://world.openfoodfacts.org/)
- License: **Open Database License (ODbL) v1.0** — [opendatacommons.org/licenses/odbl/1-0](https://opendatacommons.org/licenses/odbl/1-0/)

Open Food Facts is a community-maintained global database of food products. Nutriterm can import Open Food Facts data and look up a barcode or search there when you ask, but does **not** bundle or redistribute it. If you add Open Food Facts data into your local nutriterm database, any derivative database you then redistribute remains subject to the ODbL, including its share-alike and attribution requirements.

### Built-in supplements dataset

The ~200 generic supplement records embedded in nutriterm (`data/supplements.json`) are a curated dataset authored by Richly Labs Inc. Nutrient identifiers reference the USDA FoodData Central nutrient-code system, which is public-domain reference data.

## Physical activities

The 294 activities use metabolic equivalent (MET) estimates drawn from the [Compendium of Physical Activities](https://pacompendium.com/). Some values reflect the [2011 edition](https://doi.org/10.1249/MSS.0b013e31821ece12) and differ from the [current tables](https://pacompendium.com/running/). The catalog gives estimates for groups of people. Your energy expenditure can vary.

## Software

nutriterm is written in Rust and is built on the following open source projects. See [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) for the complete list of crates and their licenses.

Key dependencies include the following projects.

- [**Ratatui**](https://ratatui.rs/) — terminal user interface framework
- [**Crossterm**](https://github.com/crossterm-rs/crossterm) — cross-platform terminal manipulation
- [**rusqlite**](https://github.com/rusqlite/rusqlite) + [**SQLite**](https://sqlite.org/) — embedded database
- [**serde**](https://serde.rs/), [**clap**](https://clap.rs/), [**sad-chrono**](https://github.com/sadco-io/sad-chrono) (the Chrono fork used for dates and times), [**anyhow**](https://github.com/dtolnay/anyhow) — the Rust essentials
- [**ureq**](https://github.com/algesten/ureq) — HTTP client for database downloads
- [**zip**](https://github.com/zip-rs/zip2) — archive handling for USDA data bundles

## Inspiration

Nutriterm exists because the terminal is underserved by nutrition tooling, and because projects like [Cronometer](https://cronometer.com), [MyFitnessPal](https://www.myfitnesspal.com), and the broader quantified-self community proved that this kind of data can genuinely change how people eat. We are grateful to them for mapping the territory — even when we disagree about where the tools should live.

## README artwork and desktop

The examples use fictional diaries. The terminal screenshots show Nutriterm running in Kitty on Ubuntu. Other captures show the shared desktop and web interface in Chromium and the phone app in mobile WebKit and Chromium. The desktop uses i3, Picom, Polybar, CAVA, gVim and JetBrains Mono. The terminal colors follow [Sakura Mochi](https://github.com/OldJobobo/omarchy-sakura-mochi-theme) by OldJobobo. The Shade wallpaper was generated with OpenAI’s image generator for Nutriterm.

The following notice applies to the Sakura Mochi theme.

```text
MIT License

Copyright (c) 2026 OldJobobo

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
