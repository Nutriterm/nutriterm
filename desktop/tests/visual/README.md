# Compare synthetic desktop screenshots

Keep a separate reviewed reference set for each operating system, webview, scale and window size. Match the fixture, clock, fonts, theme, zoom and animation settings between runs. Only use generated test diaries. Each directory must contain `diary.png`, `nutrients.png`, `trends.png`, `profile.png` and `settings.png`. Other files are ignored.

The script needs Node and FFmpeg. Put the two sets in directories named `reference` and `candidate`.

```bash
node --test desktop/tests/visual/compare.test.mjs
node desktop/tests/visual/compare.mjs reference candidate
```

The comparator writes JSON to stdout. A pixel counts as changed if any RGBA channel differs by more than 12 out of 255. Each screen allows up to 0.2% changed pixels by default. A third argument sets that percentage, for example `0` for no changed pixels beyond channel tolerance. Bounds are inclusive pixel coordinates from the upper left.

Exit 0 means every screen met the threshold. Exit 1 means a screen failed, was missing, could not be decoded or changed dimensions. Exit 2 means invalid arguments, an unavailable directory or missing FFmpeg. Review meaningful differences, even when small. The command never updates or approves references.
