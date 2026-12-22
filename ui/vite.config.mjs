import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { writeFileSync } from "node:fs";

export default defineConfig({
    plugins: [
        svelte(),
        {
            name: "notice-module-list",
            generateBundle(_options, bundle)
            {
                if (!process.env.AGENTMUTEX_NOTICE_MODULES) return;
                const modules = Object.values(bundle).flatMap((item) =>
                    item.type === "chunk" ? Object.keys(item.modules) : [],
                );
                writeFileSync(process.env.AGENTMUTEX_NOTICE_MODULES, JSON.stringify(modules));
            },
        },
    ],
    clearScreen: false,
    server: { port: 1420, strictPort: true },
    envPrefix: ["VITE_", "TAURI_"],
    build: { target: "chrome105", assetsInlineLimit: 0 },
});
