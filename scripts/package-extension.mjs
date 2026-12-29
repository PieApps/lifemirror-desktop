#!/usr/bin/env node
import { execFileSync } from 'child_process';
import fs from 'fs';
import path from 'path';
import { fileURLToPath } from 'url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const rootDir = path.resolve(__dirname, '..');
const extDir = path.join(rootDir, 'companion-extension');
const distDir = path.join(rootDir, 'dist');

const RUNTIME_FILES = [
  'manifest.json',
  'background.js',
  'native-rpc.js',
  'session-tracker.js',
  'domain-rules.js',
  'search-utils.js',
  'content.js',
  'sidepanel.html',
  'sidepanel.css',
  'sidepanel.js',
  'icons/icon16.png',
  'icons/icon48.png',
  'icons/icon128.png',
];

const TEST_SCRIPTS = [
  'scripts/test-domain-rules.mjs',
  'scripts/test-extension-search.mjs',
  'scripts/test-extension-security.mjs',
  'scripts/test-extension-session.mjs',
];

const manifestPath = path.join(extDir, 'manifest.json');
const manifest = JSON.parse(fs.readFileSync(manifestPath, 'utf8'));

if (manifest.manifest_version !== 3) {
  console.error(`Expected manifest_version 3, got ${manifest.manifest_version}`);
  process.exit(1);
}

for (const relPath of RUNTIME_FILES) {
  const fullPath = path.join(extDir, relPath);
  if (!fs.existsSync(fullPath)) {
    console.error(`Missing required extension file: ${relPath}`);
    process.exit(1);
  }
}

if (!process.argv.includes('--skip-tests')) {
  for (const script of TEST_SCRIPTS) {
    execFileSync(process.execPath, [path.join(rootDir, script)], {
      cwd: rootDir,
      stdio: 'inherit',
    });
  }
}

fs.mkdirSync(distDir, { recursive: true });
const outFile = path.join(distDir, `lifemirror-companion-extension-v${manifest.version}.zip`);

if (fs.existsSync(outFile)) {
  fs.unlinkSync(outFile);
}

execFileSync('zip', ['-q', '-r', outFile, ...RUNTIME_FILES], {
  cwd: extDir,
  stdio: 'inherit',
});

const { size } = fs.statSync(outFile);
console.log(`Packaged v${manifest.version} -> ${path.relative(rootDir, outFile)} (${RUNTIME_FILES.length} files, ${size} bytes)`);
