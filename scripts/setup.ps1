<#
Bootstrap Feedback Hub on a Windows machine:
  1. Copies portable skill `skills/feedback-inbox/SKILL.md` -> `~/.agents/skills/feedback-inbox/SKILL.md`
  2. Creates `.env` and `projects.yaml` from `.example` templates if missing
  3. Builds `feedback-hub.exe` (`npm ci && npm run build && cargo build --release`) when `src-tauri/Cargo.toml` exists
#>
$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

$SkillSrc = Join-Path $Root 'skills\feedback-inbox\SKILL.md'
$SkillDstDir = Join-Path $HOME '.agents\skills\feedback-inbox'
New-Item -ItemType Directory -Force -Path $SkillDstDir | Out-Null
Copy-Item -Path $SkillSrc -Destination (Join-Path $SkillDstDir 'SKILL.md') -Force
Write-Host "Installed global skill: $SkillDstDir\SKILL.md"

if (-not (Test-Path (Join-Path $Root '.env'))) {
    Copy-Item (Join-Path $Root '.env.example') (Join-Path $Root '.env')
    Write-Host "Created .env from .env.example (fill in FEEDBACK_BOT_TOKEN and FEEDBACK_OWNER_TG_ID)"
}
if (-not (Test-Path (Join-Path $Root 'projects.yaml'))) {
    Copy-Item (Join-Path $Root 'projects.example.yaml') (Join-Path $Root 'projects.yaml')
    Write-Host "Created projects.yaml from projects.example.yaml"
}

if (Test-Path (Join-Path $Root 'src-tauri\Cargo.toml')) {
    if (Test-Path (Join-Path $Root 'package.json')) {
        npm ci
        npm run build
    }
    Push-Location (Join-Path $Root 'src-tauri')
    try { cargo build --release } finally { Pop-Location }
    $Exe = Join-Path $Root 'src-tauri\target\release\feedback-hub.exe'
    if (Test-Path $Exe) { & $Exe install-skill }
}
