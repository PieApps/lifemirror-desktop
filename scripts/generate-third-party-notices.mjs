#!/usr/bin/env node
/**
 * Generates THIRD_PARTY_NOTICES.md deterministically from Cargo metadata,
 * npm package-lock.json + node_modules license files, and tools/tauri-mcp/LICENSE.
 *
 * Usage: node scripts/generate-third-party-notices.mjs
 */

import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(__dirname, "..");

function readIfExists(filePath) {
  try {
    return fs.readFileSync(filePath, "utf8").trim();
  } catch {
    return null;
  }
}

function findLicenseFile(dirPath, preferredNames = ["LICENSE", "LICENSE.md", "LICENSE.txt", "LICENSE-MIT", "LICENSE-APACHE", "COPYING"]) {
  for (const name of preferredNames) {
    const candidate = path.join(dirPath, name);
    if (fs.existsSync(candidate) && fs.statSync(candidate).isFile()) {
      return fs.readFileSync(candidate, "utf8").trim();
    }
  }
  return null;
}

// 1. Collect Rust dependencies via `cargo metadata`
const cargoRaw = execFileSync(
  "cargo",
  ["metadata", "--manifest-path", path.join(ROOT, "src-tauri/Cargo.toml"), "--format-version", "1"],
  { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 }
);
const cargoMeta = JSON.parse(cargoRaw);
const rustPackages = cargoMeta.packages
  .filter((pkg) => pkg.name !== "lifemirror-desktop")
  .sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));

const rustCopyleftWarnings = [];
const rustRows = [];
let sqlcipherLicenseText = null;
let opensslLicenseText = null;
const mplCrates = [];

for (const pkg of rustPackages) {
  const lic = pkg.license || pkg.license_file || "UNSPECIFIED";
  const low = lic.toLowerCase();
  // Flag strict copyleft unless dual/multi-licensed with a permissive option (like r-efi: MIT OR Apache-2.0 OR LGPL-2.1-or-later)
  const hasPermissiveAlt = /\b(mit|apache-2\.0|bsd-|isc|0bsd|zlib|unlicense)\b/i.test(lic);
  if (/\b(agpl|gpl|lgpl)\b/i.test(low) && !hasPermissiveAlt) {
    rustCopyleftWarnings.push(`${pkg.name}@${pkg.version} (${lic})`);
  }
  if (/\bmpl-2\.0\b/i.test(low)) {
    mplCrates.push({ name: pkg.name, version: pkg.version, repository: pkg.repository || "" });
  }
  const crateDir = path.dirname(pkg.manifest_path);
  if (pkg.name === "libsqlite3-sys" && !sqlcipherLicenseText) {
    sqlcipherLicenseText = readIfExists(path.join(crateDir, "sqlcipher/LICENSE"));
  }
  if (pkg.name === "openssl-src" && !opensslLicenseText) {
    opensslLicenseText = readIfExists(path.join(crateDir, "openssl/LICENSE.txt"));
  }
  rustRows.push({
    name: pkg.name,
    version: pkg.version,
    license: lic,
    repository: pkg.repository || "",
  });
}

if (rustCopyleftWarnings.length > 0) {
  console.error("ERROR: Disallowed copyleft Rust crates found:", rustCopyleftWarnings);
  process.exit(1);
}

// 2. Collect production npm dependencies from package-lock.json
const pkgLock = JSON.parse(fs.readFileSync(path.join(ROOT, "package-lock.json"), "utf8"));
const npmRows = [];
for (const [pkgPath, meta] of Object.entries(pkgLock.packages || {})) {
  if (!pkgPath || meta.dev) continue;
  const name = pkgPath.replace(/^node_modules\//, "");
  npmRows.push({
    name,
    version: meta.version || "",
    license: meta.license || "UNSPECIFIED",
  });
}
npmRows.sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));

const lucideLicenseText = findLicenseFile(path.join(ROOT, "node_modules/lucide-react"));
const tauriMcpLicenseText = readIfExists(path.join(ROOT, "tools/tauri-mcp/LICENSE"));

// 3. Build Markdown output
const lines = [
  "# Third-Party Open-Source Notices",
  "",
  "This file is auto-generated from `src-tauri/Cargo.toml` (`cargo metadata`), `package-lock.json`, and bundled tool licenses via `scripts/generate-third-party-notices.mjs`.",
  "",
  "LifeMirror Desktop incorporates the following third-party open-source components. Their respective copyright notices and license terms apply to those components.",
  "",
  "---",
  "",
  "## 1. Key Bundled Native & Cryptographic Notices",
  "",
  "### SQLCipher (`libsqlite3-sys` — BSD-style License)",
  "",
  "```text",
  sqlcipherLicenseText || "SQLCipher license text not found in local cargo cache.",
  "```",
  "",
  "### OpenSSL (`openssl-src` — Apache License 2.0)",
  "",
  "```text",
  opensslLicenseText || "OpenSSL license text not found in local cargo cache.",
  "```",
  "",
  "### Lucide Icons & Feather Icons (`lucide-react` — ISC & MIT)",
  "",
  "```text",
  lucideLicenseText || "Lucide license text not found in node_modules/lucide-react.",
  "```",
  "",
  "### Tauri MCP Development Tooling (`tools/tauri-mcp` — MIT)",
  "",
  "```text",
  tauriMcpLicenseText || "tools/tauri-mcp/LICENSE not found.",
  "```",
  "",
  "---",
  "",
  "## 2. MPL-2.0 Weak-Copyleft Rust Dependencies",
  "",
  "The following Rust crates are licensed under the **Mozilla Public License 2.0 (MPL-2.0)**. Per MPL-2.0 Section 3.3, they are combined into a Larger Work; unmodified upstream source code for each crate is available at its repository below:",
  "",
  "| Crate | Version | Repository |",
  "|---|---|---|",
  ...mplCrates.map((c) => `| \`${c.name}\` | \`${c.version}\` | ${c.repository || "crates.io"} |`),
  "",
  "---",
  "",
  `## 3. All Resolved Rust Crates (${rustRows.length})`,
  "",
  "| Crate | Version | License |",
  "|---|---|---|",
  ...rustRows.map((r) => `| \`${r.name}\` | \`${r.version}\` | \`${r.license}\` |`),
  "",
  "---",
  "",
  `## 4. Production Frontend & Build Dependencies (${npmRows.length})`,
  "",
  "| Package | Version | License |",
  "|---|---|---|",
  ...npmRows.map((r) => `| \`${r.name}\` | \`${r.version}\` | \`${r.license}\` |`),
  "",
];

const outPath = path.join(ROOT, "THIRD_PARTY_NOTICES.md");
fs.writeFileSync(outPath, lines.join("\n"), "utf8");
console.log(
  `Generated ${path.relative(ROOT, outPath)}: ${rustRows.length} Rust crates (${mplCrates.length} MPL-2.0), ${npmRows.length} production npm packages.`
);
