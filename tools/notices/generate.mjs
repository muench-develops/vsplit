// Regenerates THIRD_PARTY_NOTICES.md from `cargo deny list` and ui/package-lock.json.
// Run from the repo root: node tools/notices/generate.mjs
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const byName = (a, b) => a[0].localeCompare(b[0]) || a[1].localeCompare(b[1]);

// `cargo deny list -f json -l crate` keys look like "<name> <version> <source>".
export function rustRows(listings) {
  const rows = new Map();
  for (const listing of listings) {
    for (const [key, { licenses }] of Object.entries(listing)) {
      const [name, version, source] = key.split(" ");
      if (source.startsWith("path+")) continue;
      rows.set(`${name} ${version}`, [name, version, licenses.join(", ")]);
    }
  }
  return [...rows.values()].sort(byName);
}

export function npmRows(lock) {
  return Object.entries(lock.packages)
    .filter(([path, pkg]) => path && !pkg.dev)
    .map(([path, pkg]) => [path.slice(path.lastIndexOf("node_modules/") + 13), pkg.version, pkg.license ?? "UNKNOWN"])
    .sort(byName);
}

export function table(rows) {
  const lines = ["| Package | Version | Licenses |", "| --- | --- | --- |", ...rows.map((r) => `| ${r.join(" | ")} |`)];
  return `${lines.join("\n")}\n`;
}

function denyList(manifest) {
  const out = execFileSync("cargo", ["deny", "--manifest-path", manifest, "list", "-f", "json", "-l", "crate"], {
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
  });
  return JSON.parse(out);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const rust = rustRows([denyList("Cargo.toml"), denyList("ui/src-tauri/Cargo.toml")]);
  const npm = npmRows(JSON.parse(readFileSync("ui/package-lock.json", "utf8")));
  const head = readFileSync(new URL("./header.md", import.meta.url), "utf8");
  writeFileSync(
    "THIRD_PARTY_NOTICES.md",
    `${head}\n## Rust crates\n\n${table(rust)}\n## npm packages (desktop app runtime)\n\n${table(npm)}`,
  );
}
