#!/usr/bin/env bash
# Build a local macOS .app/.dmg into src-tauri/target/release/bundle/.
set -euo pipefail
cd "$(dirname "$0")"

command -v npm >/dev/null || { echo "npm not found (brew install node)"; exit 1; }
command -v cargo >/dev/null || { echo "cargo not found (https://rustup.rs)"; exit 1; }

npm ci
npx tauri build --bundles app,dmg
echo
echo "Built:"
ls -1 src-tauri/target/release/bundle/dmg/*.dmg 2>/dev/null || true
