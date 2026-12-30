#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

echo "==> [1/5] VERSION sync, port 1422, DS-22 UI blacklist, R-047 SLOC ratchet"
npm run check:ui
node scripts/check-sloc.mjs --root . --include src --include src-tauri/src --baseline scripts/sloc-baseline.json --quiet-warnings

echo "==> [2/5] TypeScript strict check, UI unit tests & Vite production bundle"
npm test
npm run build

echo "==> [3/5] Rust unit tests"
(cd "$ROOT/src-tauri" && cargo test)

echo "==> [4/5] Rust format & clippy (-D warnings)"
(cd "$ROOT/src-tauri" && cargo fmt --check && cargo clippy --all-targets -- -D warnings)

echo "==> [5/5] Secret scan gate (VG-06)"
if git ls-files | grep -E '(^|/)\.env$|\.jks$|\.keystore$|\.pem$|\.key$|\.p12$|\.ipa$|\.apk$|cookies|^projects\.yaml$|^state/|^data/' >/dev/null; then
  echo "VG-06 FAIL: Forbidden tracked file detected" >&2
  exit 1
fi

if git ls-files | grep -Ev '\.(png|ico|jpg|jpeg|webp|lock)$|^scripts/verify\.(ps1|sh)$' | xargs -r grep -En 'BEGIN (RSA |EC |OPENSSH )?PRIVATE KEY|ghp_[A-Za-z0-9]{20,}|sk-[A-Za-z0-9_-]{20,}|AIza[0-9A-Za-z_-]{30,}|STORE_PASSWORD=' >/dev/null; then
  echo "VG-06 FAIL: Potential secret detected in tracked files" >&2
  exit 1
fi

echo "VERIFIED"
