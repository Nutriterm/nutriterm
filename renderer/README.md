# Desktop And Web Renderer

Install [Node.js 22 and npm](../BUILDING.md#extra-tools-by-task). In the full source folder containing `renderer` and `Cargo.toml`, run the following commands.

```sh
npm --prefix renderer ci --ignore-scripts --no-fund --no-audit
npm --prefix renderer run build
```

The output lives in `renderer/local-desktop/dist/`. The [desktop](../desktop/README.md) app embeds these files. [Nutriterm Web](../web/README.md) serves the same interface from a host you control.

## Appearance

Desktop, web and mobile share eight themes. Sakura Glass is the default, with a subtle gradient and Texture set to Off. Change the theme under **Settings → Appearance**.

Keep the display names and order in `src/app/app/appearance/options.ts` aligned with the phone picker. Classic Dark keeps the saved key `classic`. Use `resolveTheme` for retired keys so existing diaries keep their other appearance settings.

## Build And Test Details

The bundle uses the views imported by `local-desktop/main.tsx`. The builder substitutes a local router, actions and request adapter, then copies the sync panel from `desktop/sync.js`.

Cover changes to these views with the browser tests in `local-desktop/tests/`. They drive the built page over the real Rust commands and a synthetic diary. `speed.mjs` there prints timings over a five-year diary.
