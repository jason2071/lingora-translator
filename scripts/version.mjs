#!/usr/bin/env node
// Version helper for Lingora.
//   node scripts/version.mjs bump <x.y.z>      update all version references
//   node scripts/version.mjs tag [--push]      create annotated tag v<current> (optionally push)
//   node scripts/version.mjs release <x.y.z>   bump + commit + tag + push branch & tag
import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';

const CARGO = 'src-tauri/Cargo.toml';
const LOCK = 'src-tauri/Cargo.lock';
const CONF = 'src-tauri/tauri.conf.json';
const UI_FILES = ['ui/control.html', 'ui/settings.html'];

const [command, arg] = process.argv.slice(2);
const valid = (v) => /^\d+\.\d+\.\d+$/.test(v || '');

function fail(message) {
  console.error(message);
  process.exit(1);
}

function readVersion() {
  return JSON.parse(readFileSync(CONF, 'utf8')).version;
}

function bump(version) {
  if (!valid(version)) fail('usage: node scripts/version.mjs bump <x.y.z>');

  let cargo = readFileSync(CARGO, 'utf8');
  if (!/^version = "[^"]+"/m.test(cargo)) fail(`could not find version in ${CARGO}`);
  writeFileSync(CARGO, cargo.replace(/^version = "[^"]+"/m, `version = "${version}"`));

  let lock = readFileSync(LOCK, 'utf8');
  if (!/name = "lingora"\nversion = "[^"]+"/.test(lock)) fail(`could not find lingora package in ${LOCK}`);
  writeFileSync(
    LOCK,
    lock.replace(/(name = "lingora"\nversion = ")[^"]+(")/, `$1${version}$2`),
  );

  let conf = readFileSync(CONF, 'utf8');
  if (!/"version":\s*"[^"]+"/.test(conf)) fail(`could not find version in ${CONF}`);
  writeFileSync(CONF, conf.replace(/("version":\s*")[^"]+(")/, `$1${version}$2`));

  for (const file of UI_FILES) {
    const html = readFileSync(file, 'utf8');
    const pattern = /(<span class="brand-ver"[^>]*>v)[^<]+(<\/span>)/;
    if (!pattern.test(html)) fail(`could not find brand version in ${file}`);
    writeFileSync(file, html.replace(pattern, `$1${version}$2`));
  }
  console.log(`version -> ${version}`);
}

function git(...args) {
  execFileSync('git', args, { stdio: 'inherit' });
}

function tagExists(name) {
  try {
    execFileSync('git', ['rev-parse', '-q', '--verify', `refs/tags/${name}`], { stdio: 'ignore' });
    return true;
  } catch {
    return false;
  }
}

function tag(push) {
  const name = `v${readVersion()}`;
  if (!tagExists(name)) {
    git('tag', '-a', name, '-m', `Lingora ${name}`);
  }
  console.log(`tag ${name} ready`);
  if (push) git('push', 'origin', name);
}

function release(version) {
  if (!valid(version)) fail('usage: node scripts/version.mjs release <x.y.z>');
  bump(version);
  git('add', '-A');
  git('commit', '-m', `chore(release): v${version}`);
  const name = `v${version}`;
  if (!tagExists(name)) git('tag', '-a', name, '-m', `Lingora ${name}`);
  git('push', 'origin', 'HEAD');
  git('push', 'origin', name);
  console.log(`released ${name}`);
}

if (command === 'bump') bump(arg);
else if (command === 'tag') tag(process.argv.includes('--push'));
else if (command === 'release') release(arg);
else fail('usage: version.mjs bump <x.y.z> | tag [--push] | release <x.y.z>');
