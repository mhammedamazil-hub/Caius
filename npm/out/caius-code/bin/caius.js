#!/usr/bin/env node
// Starts the caius program for this computer. The program comes from the platform package
// that npm installed next to this one (see optionalDependencies in package.json).
"use strict";
const { spawnSync } = require("child_process");

const packages = {
  "linux-x64": "caius-code-linux-x64",
  "linux-arm64": "caius-code-linux-arm64",
  "freebsd-x64": "caius-code-freebsd-x64",
  "freebsd-arm64": "caius-code-freebsd-arm64",
  "darwin-x64": "caius-code-darwin",
  "darwin-arm64": "caius-code-darwin",
  "win32-x64": "caius-code-win32-x64",
  "win32-arm64": "caius-code-win32-arm64",
};

const key = `${process.platform}-${process.arch}`;
const name = packages[key];
if (!name) {
  console.error(`caius has no build for ${key} yet. See https://github.com/mr-open-dev/Caius/releases`);
  process.exit(1);
}
const file = process.platform === "win32" ? "caius.exe" : "caius";
let bin;
try {
  bin = require.resolve(`${name}/bin/${file}`);
} catch {
  console.error(`The ${name} package is missing. Reinstall with: npm install -g caius-code`);
  process.exit(1);
}
const run = spawnSync(bin, process.argv.slice(2), { stdio: "inherit" });
if (run.error) {
  console.error(run.error.message);
  process.exit(1);
}
process.exit(run.status ?? 1);
