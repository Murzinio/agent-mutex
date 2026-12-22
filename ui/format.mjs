import { readFile, writeFile } from "node:fs/promises";
import { execFileSync } from "node:child_process";
import { ESLint } from "eslint";
import { format } from "prettier";
import { parse } from "svelte/compiler";
import path from "node:path";

const check = process.argv.includes("--check");
const files = execFileSync("git", ["ls-files", "-z", "*.ts", "*.js", "*.mjs", "*.svelte"], {
    encoding: "utf8",
    cwd: "..",
})
    .split("\0")
    .filter(
        (file) =>
            file &&
            !/^(?:docs\/design|ui\/dist|node_modules|target)(?:\/|$)/.test(file) &&
            !file.includes("/node_modules/"),
    );
const eslint = new ESLint({ fix: true });
let changed = false;
async function code(source, filename)
{
    const pretty = await format(source, {
        parser: filename.endsWith(".mjs") || filename.endsWith(".js") ? "babel" : "typescript",
        tabWidth: 4,
        printWidth: 100,
    });
    const [result] = await eslint.lintText(pretty, {
        filePath:
            filename.endsWith(".svelte") || filename.endsWith(".ts")
                ? "component.ts"
                : "component.js",
    });
    if (result.errorCount) throw new Error(JSON.stringify(result.messages));
    return result.output ?? pretty;
}
for (const file of files)
{
    const local = path.relative("ui", file);
    const raw = await readFile(local, "utf8");
    const eol = raw.includes("\r\n") ? "\r\n" : "\n";
    const original = raw.replaceAll("\r\n", "\n");
    let output;
    if (file.endsWith(".svelte"))
    {
        const component = parse(original);
        output = original;
        for (const script of [component.module, component.instance]
            .filter(Boolean)
            .sort((a, b) => b.content.start - a.content.start))
        {
            const formatted = await code(
                original.slice(script.content.start, script.content.end),
                file,
            );
            output =
                output.slice(0, script.content.start) +
                "\n" +
                formatted +
                output.slice(script.content.end);
        }
    }
    else output = await code(original, file);
    if (output !== original)
    {
        changed = true;
        if (check) console.log(file);
        else await writeFile(local, output.replaceAll("\n", eol));
    }
}
if (check && changed) process.exitCode = 1;
