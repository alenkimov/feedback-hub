<#
Unified Verify Gate (VERIFY_GATE_STANDARD.md VG-01..VG-06).
Fail-fast check before every commit and release. Prints `VERIFIED` on final line when green.
#>
$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

Write-Host "==> [1/5] VERSION sync, port 1422, DS-22 UI blacklist, R-047 SLOC ratchet"
npm run check:ui
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
node scripts/check-sloc.mjs --root . --include src --include src-tauri/src --baseline scripts/sloc-baseline.json --quiet-warnings
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "==> [2/5] TypeScript strict check & Vite production bundle"
npm run build
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "==> [3/5] Rust unit tests"
Push-Location (Join-Path $Root 'src-tauri')
try {
    cargo test
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host "==> [4/5] Rust clippy (-D warnings)"
    cargo clippy --all-targets -- -D warnings
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    Pop-Location
}

Write-Host "==> [5/5] Secret scan gate (VG-06)"
$tracked = git ls-files
$forbiddenFiles = $tracked | Where-Object {
    $_ -match '(^|/)\.env$|\.jks$|\.keystore$|\.pem$|\.key$|\.p12$|\.ipa$|\.apk$|cookies|^projects\.yaml$|^state/|^data/'
}
if ($forbiddenFiles) {
    Write-Error "VG-06 FAIL: Forbidden tracked file(s): $($forbiddenFiles -join ', ')"
    exit 1
}

$secretPattern = 'BEGIN (RSA |EC |OPENSSH )?PRIVATE KEY|\bghp_[A-Za-z0-9]{20,}|\bsk-[A-Za-z0-9_-]{20,}|\bAIza[0-9A-Za-z_-]{30,}|STORE_PASSWORD='
$scanFiles = $tracked | Where-Object {
    $_ -notmatch '\.(png|ico|jpg|jpeg|webp|lock)$' -and $_ -ne 'scripts/verify.ps1' -and $_ -ne 'scripts/verify.sh'
}
foreach ($rel in $scanFiles) {
    $full = Join-Path $Root $rel
    if (-not (Test-Path $full -PathType Leaf)) { continue }
    $hits = Select-String -Path $full -Pattern $secretPattern -ErrorAction SilentlyContinue
    if ($hits) {
        Write-Error "VG-06 FAIL: Potential secret detected in $rel"
        exit 1
    }
}

Write-Host "VERIFIED"
