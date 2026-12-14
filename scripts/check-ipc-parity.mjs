#!/usr/bin/env node
/**
 * Verifies static IPC parity across:
 * 1. Frontend Tauri `invoke(...)` calls in `src/` vs `tauri::generate_handler!` in `src-tauri/src/lib.rs`
 * 2. Companion Extension `chrome.runtime.sendMessage({ action: ... })` calls vs `background.js` handlers
 */
import fs from "fs";
import path from "path";
import { fileURLToPath } from "url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const rootDir = path.resolve(__dirname, "..");

function walkFiles(dir, exts) {
  const results = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      results.push(...walkFiles(full, exts));
    } else if (exts.some((ext) => entry.name.endsWith(ext))) {
      results.push(full);
    }
  }
  return results;
}

// 1. Tauri invoke(...) vs generate_handler![...]
const libRsPath = path.join(rootDir, "src-tauri", "src", "lib.rs");
const libRs = fs.readFileSync(libRsPath, "utf8");
const handlerMatch = libRs.match(/tauri::generate_handler!\s*\[([\s\S]*?)\]/);
if (!handlerMatch) {
  console.error("❌ Could not find tauri::generate_handler![...] in src-tauri/src/lib.rs");
  process.exit(1);
}

const registeredCommands = new Set(
  handlerMatch[1]
    .split(",")
    .map((line) => line.replace(/\/\/.*$/gm, "").trim())
    .filter(Boolean)
    .map((entry) => entry.split("::").pop())
);

const frontendFiles = walkFiles(path.join(rootDir, "src"), [".ts", ".tsx"]);
const invokeRegex = /\binvoke\s*(?:<[^>()]*>)?\s*\(\s*["'`]([a-zA-Z0-9_]+)["'`]/g;
const missingTauriCmds = [];
let tauriCallCount = 0;

for (const file of frontendFiles) {
  const content = fs.readFileSync(file, "utf8");
  let m;
  while ((m = invokeRegex.exec(content)) !== null) {
    tauriCallCount++;
    const cmd = m[1];
    if (!registeredCommands.has(cmd)) {
      const rel = path.relative(rootDir, file);
      missingTauriCmds.push({ file: rel, cmd });
    }
  }
}

// 2. Companion extension sendMessage({ action }) vs background.js handlers
const bgPath = path.join(rootDir, "companion-extension", "background.js");
const bgSource = fs.readFileSync(bgPath, "utf8");
const handledActions = new Set();
const actionHandlerRegex = /request\.action\s*===\s*["']([a-zA-Z0-9_]+)["']/g;
let hm;
while ((hm = actionHandlerRegex.exec(bgSource)) !== null) {
  handledActions.add(hm[1]);
}

const extFiles = walkFiles(path.join(rootDir, "companion-extension"), [".js"])
  .filter((f) => path.basename(f) !== "background.js");
const sendMsgRegex = /chrome\.runtime\.sendMessage\s*\(\s*\{[\s\S]*?\baction\s*:\s*["']([a-zA-Z0-9_]+)["']/g;
const missingExtActions = [];
let extCallCount = 0;

for (const file of extFiles) {
  const content = fs.readFileSync(file, "utf8");
  let m;
  while ((m = sendMsgRegex.exec(content)) !== null) {
    extCallCount++;
    const action = m[1];
    if (!handledActions.has(action)) {
      const rel = path.relative(rootDir, file);
      missingExtActions.push({ file: rel, action });
    }
  }
}

let failed = false;
if (missingTauriCmds.length > 0) {
  failed = true;
  console.error("❌ Unregistered Tauri invoke() commands found:");
  for (const item of missingTauriCmds) {
    console.error(`   - ${item.cmd} (${item.file})`);
  }
}
if (missingExtActions.length > 0) {
  failed = true;
  console.error("❌ Unhandled Chrome extension sendMessage actions found:");
  for (const item of missingExtActions) {
    console.error(`   - ${item.action} (${item.file})`);
  }
}

if (failed) {
  process.exit(1);
}

console.log(
  `✅ IPC parity verified: ${tauriCallCount} Tauri invoke() calls -> ${registeredCommands.size} registered handlers; ` +
    `${extCallCount} extension sendMessage() actions -> ${handledActions.size} background.js handlers.`
);
