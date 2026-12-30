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

Write-Host "==> [2/5] TypeScript strict check, UI unit tests & Vite production bundle"
npm test
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
npm run build
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "==> [3/5] Rust unit tests"
Push-Location (Join-Path $Root 'src-tauri')
try {
    cargo test
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

    Write-Host "==> [4/5] Rust format & clippy (-D warnings)"
    cargo fmt --check
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    cargo clippy --all-targets -- -D warnings
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} finally {
    Pop-Location
}

Write-Host "==> [5/5] Secret & local-path scan gate (VG-06)"
$forbiddenFiles = @(git ls-files; git ls-files --others --exclude-standard) | Sort-Object -Unique | Where-Object {
    $_ -match '(^|/)\.env$|\.jks$|\.keystore$|\.pem$|\.key$|\.p12$|\.ipa$|\.apk$|cookies|^projects\.yaml$|^state/|^data/'
}
if ($forbiddenFiles) {
    Write-Error "VG-06 FAIL: Forbidden file(s): $($forbiddenFiles -join ', ')"
    exit 1
}

$secretArgs = @(
    '-n', '-I', '-E',
    '-e', 'BEGIN (RSA |EC |OPENSSH )?PRIVATE KEY',
    '-e', '\bghp_[A-Za-z0-9]{20,}',
    '-e', '\bsk-[A-Za-z0-9_-]{20,}',
    '-e', '\bAIza[0-9A-Za-z_-]{30,}',
    '-e', 'STORE_PASSWORD=[^\s\$\{]+',
    '-e', 'KEY_PASSWORD=[^\s\$\{]+',
    '-e', '[A-Za-z]:(\\{1,2}|/)Users(\\{1,2}|/)[A-Za-z0-9._-]+',
    '-e', '/Users/[A-Za-z0-9._-]+/'
)
$pathspecs = @(
    '--',
    ':(exclude)scripts/verify.ps1',
    ':(exclude)scripts/verify.sh',
    ':(exclude)*.png',
    ':(exclude)*.ico',
    ':(exclude)*.jpg',
    ':(exclude)*.jpeg',
    ':(exclude)*.webp',
    ':(exclude)*.lock'
)
$prevPref = $ErrorActionPreference
$ErrorActionPreference = 'Continue'
$trackedHits = @(& git grep @secretArgs @pathspecs 2>$null)
$grepExit = $LASTEXITCODE
$ErrorActionPreference = $prevPref
if ($grepExit -gt 1) {
    Write-Error "VG-06 FAIL: git grep failed with exit $grepExit"
    exit $grepExit
}

$untrackedRegex = '(BEGIN (RSA |EC |OPENSSH )?PRIVATE KEY|\bghp_[A-Za-z0-9]{20,}|\bsk-[A-Za-z0-9_-]{20,}|\bAIza[0-9A-Za-z_-]{30,}|STORE_PASSWORD=[^\s\$\{]+|KEY_PASSWORD=[^\s\$\{]+|[A-Za-z]:(\\{1,2}|/)Users(\\{1,2}|/)[A-Za-z0-9._-]+|/Users/[A-Za-z0-9._-]+/)'
$untrackedFiles = @(git ls-files --others --exclude-standard) | Where-Object {
    $_ -notmatch '\.(png|ico|jpg|jpeg|webp|lock)$' -and $_ -ne 'scripts/verify.ps1' -and $_ -ne 'scripts/verify.sh'
}
$untrackedHits = @()
foreach ($rel in $untrackedFiles) {
    $full = Join-Path $Root $rel
    if (-not (Test-Path $full -PathType Leaf)) { continue }
    $m = Select-String -Path $full -Pattern $untrackedRegex -ErrorAction SilentlyContinue
    foreach ($item in $m) {
        $untrackedHits += "${rel}:$($item.LineNumber):$($item.Line)"
    }
}

$allHits = @(
    $trackedHits
    $untrackedHits
) | Where-Object { $_ } | Where-Object {
    # Allow strictly synthetic alice/bob path fixtures inside Rust #[cfg(test)] blocks.
    $parts = $_ -split ':', 3
    if ($parts.Count -eq 3 -and $parts[0] -match '\.rs$' -and $parts[2] -match 'Users(\\{1,2}|/)(alice|bob)(\\{1,2}|/)' -and $parts[2] -notmatch 'PRIVATE KEY|ghp_|sk-|AIza|STORE_PASSWORD=|KEY_PASSWORD=') {
        $rsPath = Join-Path $Root $parts[0]
        $cfgLine = (Select-String -Path $rsPath -Pattern '^\s*#\[cfg\(test\)\]' -ErrorAction SilentlyContinue | Select-Object -First 1).LineNumber
        if ($cfgLine -and ([int]$parts[1] -gt $cfgLine)) {
            return $false
        }
    }
    return $true
} | ForEach-Object { ($_ -split ':', 3)[0..1] -join ':' }
if ($allHits.Count -gt 0) {
    Write-Host "VG-06 FAIL: Potential secret or local machine path detected:" -ForegroundColor Red
    $allHits | ForEach-Object { Write-Host "  - $_" -ForegroundColor Red }
    exit 1
}
Write-Host "  [PASS] VG-06 secret & local-path scan (0 hits, 0 forbidden files)"

Write-Host "VERIFIED"
