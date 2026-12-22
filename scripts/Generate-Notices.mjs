import { execFileSync } from "node:child_process";
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import path from "node:path";

const root = path.resolve(import.meta.dirname, "..");
const modules = JSON.parse(readFileSync(path.join(root, "target/frontend-modules.json"), "utf8"));
const lock = JSON.parse(readFileSync(path.join(root, "ui/package-lock.json"), "utf8"));
const names = new Set();
for (const module of modules)
{
    const match = module.replaceAll("\\", "/").match(/\/node_modules\/((?:@[^/]+\/)?[^/]+)/);
    if (match) names.add(match[1]);
}
const result = [
    "# Third-party notices",
    "",
    "Generated from the Rust dependency graph and bundled frontend modules.",
    "",
];
const aboutFile = path.join(root, "target/about.json");
execFileSync(
    "cargo",
    [
        "about",
        "generate",
        "--locked",
        "--workspace",
        "--target",
        "x86_64-pc-windows-msvc",
        "--offline",
        "--format",
        "json",
        "-o",
        aboutFile,
    ],
    { cwd: root, stdio: "inherit" },
);
const about = JSON.parse(readFileSync(aboutFile, "utf8"));
for (const license of about.licenses)
{
    const crates = license.used_by.map((x) => `${x.crate.name} ${x.crate.version}`).sort();
    result.push(
        `## ${license.name} (${license.id})`,
        "",
        crates.join(", "),
        "",
        license.text.trim(),
        "",
    );
}
for (const name of [...names].sort())
{
    const key = `node_modules/${name}`;
    const pkg = lock.packages[key];
    if (!pkg || pkg.dev)
        throw new Error(`Bundled package is missing from production dependencies: ${name}`);
    const dir = path.join(root, "ui", key);
    const files = readdirSync(dir)
        .filter((x) => /^licen[cs]e(?:[.-]|$)/i.test(x))
        .sort();
    if (!files.length) throw new Error(`No license text for ${name}`);
    result.push(`## ${name} ${pkg.version}`, "");
    for (const file of files) result.push(readFileSync(path.join(dir, file), "utf8").trim(), "");
}
writeFileSync(path.join(root, "THIRD-PARTY-NOTICES.md"), result.join("\n") + "\n");
