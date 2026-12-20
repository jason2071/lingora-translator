#!/usr/bin/env node
// Builds the Tauri updater manifest (latest.json) from the NSIS installer + .sig.
// Usage: node scripts/updater-manifest.mjs ["release notes"]
import { existsSync, readFileSync, writeFileSync } from 'node:fs';

const version = JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8')).version;
const assetName = `Lingora_${version}_x64-setup.exe`;
const nsisDir = 'src-tauri/target/release/bundle/nsis';
const exePath = `${nsisDir}/${assetName}`;
const sigPath = `${exePath}.sig`;

if (!existsSync(exePath) || !existsSync(sigPath)) {
  console.error(`missing updater artifacts for v${version} in ${nsisDir} — run "make installer" first`);
  process.exit(1);
}

const signature = readFileSync(sigPath, 'utf8').trim();
const manifest = {
  version,
  notes: process.argv.slice(2).join(' ') || `Lingora v${version}`,
  pub_date: new Date().toISOString(),
  platforms: {
    'windows-x86_64': {
      signature,
      url: `https://github.com/jason2071/lingora-translator/releases/download/v${version}/${assetName}`,
    },
  },
};

const out = 'src-tauri/target/release/bundle/latest.json';
writeFileSync(out, JSON.stringify(manifest, null, 2) + '\n');
console.log(`wrote ${out} for v${version}`);
