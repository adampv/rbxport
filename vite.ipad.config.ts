// The iPad build: upstream's config, with one entry file and one module swapped.
import { defineConfig, mergeConfig } from "vite";
import { fileURLToPath, URL } from "node:url";
import upstream from "./vite.config";

const here = (p: string) => fileURLToPath(new URL(p, import.meta.url));

export default defineConfig(async (env) => {
  const base = await (upstream as (e: typeof env) => unknown)(env);
  return mergeConfig(base as object, {
    // The iPad's own versions of upstream modules. Upstream's files stay as they are.
    resolve: { alias: [
      { find: /^@\/ipc\/client$/, replacement: here("./src/ipad/client.ts") },
      { find: /^@\/store\/useAnalysis$/, replacement: here("./src/ipad/analysis.ts") },
      { find: /^@\/lib\/shortcuts$/, replacement: here("./src/ipad/shortcuts.ts") },
    ] },
    // Readable, stable class names, so ipad.css can restyle upstream's components.
    css: { modules: { generateScopedName: "[name]__[local]" } },
    plugins: [{
      name: "ipad-entry",
      transformIndexHtml: {
        order: "pre" as const,
        handler: (html: string) => {
          if (!html.includes("/src/main.tsx")) throw new Error("upstream's entry moved: update vite.ipad.config.ts");
          return html
            .replace("/src/main.tsx", "/src/ipad/main.ts")
            .replace("initial-scale=1.0", "initial-scale=1.0, viewport-fit=cover");
        },
      },
    }, {
      // Folder picking is not implemented on iOS in tauri-plugin-dialog; ours is.
      name: "ipad-dialog",
      enforce: "pre" as const,
      resolveId(id: string, importer?: string) {
        if (id === "@tauri-apps/plugin-dialog" && !importer?.includes("/src/ipad/")) return here("./src/ipad/dialog.ts");
      },
    }],
  });
});
