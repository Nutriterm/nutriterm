// Build only local assets. No Next server, environment files, API keys or
// running backend are required to open the installed application.
/* eslint-disable @typescript-eslint/no-require-imports -- CommonJS build script */
const fs = require("node:fs");
const path = require("node:path");
const esbuild = require("esbuild");
const postcss = require("postcss");
const tailwind = require("@tailwindcss/postcss");

const root = path.resolve(__dirname, "..");
const local = name => path.join(__dirname, name);
const output = name => local("dist/" + name);

async function build() {
  fs.mkdirSync(output(""), { recursive: true });
  const options = {
    absWorkingDir: root, bundle: true, platform: "browser", target: "es2022", format: "iife", minify: true,
    define: { "process.env.NODE_ENV": '"production"' },
  };
  const bundle = await esbuild.build({
    ...options, entryPoints: [local("main.tsx")], outfile: output("app.js"),
    jsx: "automatic", loader: { ".module.css": "local-css" }, metafile: true,
    tsconfig: path.join(root, "tsconfig.json"),
    // Bind calls in shared views only. Leave the webview's native fetch
    // untouched because Tauri uses it for IPC.
    inject: [local("requests.ts")],
    define: {
      ...options.define,
      NUTRITERM_LOCAL_DIARY: "true",
      NUTRITERM_VERSION: JSON.stringify(require("../package.json").version),
    },
    plugins: [{
      name: "standalone",
      setup(builder) {
        builder.onResolve({ filter: /^next\/(link|navigation)$|\/LogoutButton$/ },
          () => ({ path: local("router.tsx") }));
        builder.onResolve({ filter: /[/-]actions$|posthog-client$/ },
          () => ({ path: local("actions.ts") }));
        builder.onResolve({ filter: /^recharts$/ }, () => ({ path: local("recharts.ts") }));
      },
    }],
  });
  // Recharts itself, drawing with the page's own React.
  await esbuild.build({
    ...options, outfile: output("charts.js"), globalName: "nutritermCharts",
    stdin: {
      contents: 'export { CartesianGrid, Line, LineChart, ReferenceDot, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts"',
      resolveDir: root,
    },
    plugins: [{
      name: "shared-react",
      setup(builder) {
        builder.onResolve({ filter: /^react(-dom)?(\/|$)/ }, ({ path }) => ({ path, namespace: "shared" }));
        builder.onLoad({ filter: /.*/, namespace: "shared" }, ({ path }) => {
          if (!["react", "react-dom", "react/jsx-runtime"].includes(path)) throw Error("Share " + path + " in recharts.ts");
          return { contents: "module.exports = window.nutritermReact[" + JSON.stringify(path) + "]" };
        });
      },
    }],
  });

  for (const file of Object.keys(bundle.metafile.inputs)) {
    if (file !== "local-desktop/actions.ts" &&
        /src\/lib\/supabase\/|node_modules\/(next|@supabase|posthog-js)\/|[/-]actions\.ts$/.test(file)) {
      throw Error("Unexpected hosted dependency " + file);
    }
  }

  // Ship runtime licenses, including the generated CSS and indirect dependencies.
  const locked = JSON.parse(fs.readFileSync(path.join(root, "package-lock.json"), "utf8")).packages;
  const notices = [];
  for (const name of Object.keys(locked).sort()) {
    const pkg = locked[name];
    if (!name || (pkg.dev && name !== "node_modules/tailwindcss")) continue;
    const folder = path.join(root, name);
    const licenses = fs.readdirSync(folder, { withFileTypes: true })
      .filter(f => f.isFile() && /^(licen[cs]e|notice|copyright|unlicense|copying)([._-]|$)/i.test(f.name))
      .map(f => f.name).sort();
    if (!licenses.length) throw Error("Missing dependency license for " + name);
    notices.push("=".repeat(72), name.split("node_modules/").at(-1) + " " + pkg.version, pkg.license, pkg.resolved);
    for (const file of licenses) notices.push(file, fs.readFileSync(path.join(folder, file), "utf8"));
  }
  fs.writeFileSync(output("RENDERER-LICENSES.txt"), notices.join("\n") + "\n");

  const globals = path.join(root, "src/app/globals.css");
  const { css } = await postcss([tailwind({ base: root })])
    .process(fs.readFileSync(globals, "utf8"), { from: globals });
  const themes = fs.readFileSync(path.join(root, "src/app/app/appearance/themes.css"), "utf8");
  fs.writeFileSync(output("base.css"), [css, themes, fs.readFileSync(local("base.css"), "utf8")].join("\n"));
  fs.cpSync(path.join(root, "public/fonts"), output("fonts"), { recursive: true });
  fs.cpSync(local("media"), output("media"), { recursive: true });
  fs.copyFileSync(path.join(root, "branding/icon-wide.svg"), output("brand.svg"));
  fs.copyFileSync(local("index.html"), output("index.html"));
  const sync = process.env.NUTRITERM_SYNC_JS || path.join(root, "../desktop/sync.js");
  fs.copyFileSync(sync, output("sync.js"));
  console.log("Built Nutriterm desktop and web assets in", output(""));
}

build().catch(error => { console.error(error); process.exitCode = 1; });
