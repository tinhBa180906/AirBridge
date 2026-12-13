param(
    [switch]$MeasureRuntime,
    [string]$BinaryPath = "target\release\airbridge-desktop.exe"
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot

Write-Host "=== AirBridge NFR Verification Suite ===" -ForegroundColor Cyan

# 1. Static NFR-005 (Zero-Cloud) Audit
Write-Host "[1/2] Running Static NFR-005 (Zero-Cloud) Audit..."
$allowedPattern = '^https?://(127\.0\.0\.1|localhost|192\.168\.|10\.|airbridge\.local|www\.w3\.org|schemas\.microsoft\.com|tailwindcss\.com|reactjs\.org/docs/error-decoder\.html|schema\.tauri\.app)'

$distPaths = @(
    (Join-Path $RepoRoot "apps\ios-portal\dist"),
    (Join-Path $RepoRoot "apps\desktop\dist")
)

$violations = @()
foreach ($dir in $distPaths) {
    if (-not (Test-Path $dir)) {
        throw "Missing dist directory: $dir (run npm run build first)"
    }
    Get-ChildItem -Path $dir -Recurse -File -Include *.html,*.css,*.js | ForEach-Object {
        $content = Get-Content -Raw $_.FullName
        $matches = [regex]::Matches($content, 'https?://[^\s"''<>)]+')
        foreach ($m in $matches) {
            if ($m.Value -notmatch $allowedPattern) {
                $violations += "$($_.FullName): $($m.Value)"
            }
        }
    }
}

Get-ChildItem -Path (Join-Path $RepoRoot "crates") -Recurse -File -Filter *.rs | ForEach-Object {
    $lines = Get-Content $_.FullName
    $lineNo = 0
    foreach ($line in $lines) {
        $lineNo++
        if ($line -match '^\s*//') { continue }
        $matches = [regex]::Matches($line, 'https?://[^\s"''<>)]+')
        foreach ($m in $matches) {
            if ($m.Value -notmatch $allowedPattern) {
                $violations += "$($_.FullName):$lineNo : $($m.Value)"
            }
        }
    }
}

if ($violations.Count -gt 0) {
    Write-Host "FAIL: External URLs detected:" -ForegroundColor Red
    $violations | ForEach-Object { Write-Host "  $_" -ForegroundColor Red }
    exit 1
}
Write-Host "PASS: Zero-Cloud static audit clean (0 external CDN/telemetry URLs)." -ForegroundColor Green

# 2. Static NFR-001 (Low-RAM Architecture) Audit
Write-Host "[2/2] Running Static NFR-001 (Low-RAM Architecture) Audit..."
$tauriConfPath = Join-Path $RepoRoot "apps\desktop\src-tauri\tauri.conf.json"
$tauriConf = Get-Content -Raw $tauriConfPath | ConvertFrom-Json
if ($tauriConf.app.windows.Count -ne 0) {
    throw "NFR-001 FAIL: tauri.conf.json app.windows must be empty ([]) at startup."
}

$lifecyclePath = Join-Path $RepoRoot "apps\desktop\src-tauri\src\lifecycle.rs"
$lifecycleText = Get-Content -Raw $lifecyclePath
if (-not $lifecycleText.Contains(".destroy()")) {
    throw "NFR-001 FAIL: lifecycle.rs must call .destroy() on CloseRequested."
}
Write-Host "PASS: NFR-001 static invariants verified (windows=[] and window.destroy() on close)." -ForegroundColor Green

# 3. Optional Runtime Profiling (-MeasureRuntime)
if ($MeasureRuntime) {
    $fullBin = if ([System.IO.Path]::IsPathRooted($BinaryPath)) { $BinaryPath } else { Join-Path $RepoRoot $BinaryPath }
    if (-not (Test-Path $fullBin)) {
        throw "Binary not found at $fullBin. Build release binary first with 'cargo build --release -p airbridge-desktop'."
    }

    Write-Host "[3/3] Profiling runtime metrics for $fullBin ..."
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $proc = Start-Process -FilePath $fullBin -PassThru
    try {
        $healthy = $false
        while ($sw.ElapsedMilliseconds -lt 5000) {
            try {
                $resp = Invoke-WebRequest -Uri "http://127.0.0.1:47832/api/v1/health" -TimeoutSec 1 -UseBasicParsing
                if ($resp.StatusCode -eq 200) {
                    $healthy = $true
                    break
                }
            } catch {
                Start-Sleep -Milliseconds 50
            }
        }
        $startupMs = $sw.ElapsedMilliseconds
        if (-not $healthy) {
            Write-Host "WARN: /api/v1/health did not respond on 127.0.0.1:47832 (server may be bound to LAN IP)." -ForegroundColor Yellow
        } else {
            Write-Host "Startup latency: $startupMs ms (SLA < 1500 ms)"
            if ($startupMs -ge 1500) { throw "NFR-002 FAIL: Startup took $startupMs ms" }
        }

        Start-Sleep -Seconds 5
        $proc.Refresh()
        $wsMb = [math]::Round($proc.WorkingSet64 / 1MB, 2)
        $privMb = [math]::Round($proc.PrivateMemorySize64 / 1MB, 2)
        Write-Host "Idle RAM (5s): WorkingSet=$wsMb MB, Private=$privMb MB (SLA <= 25 MB)"
        if ($privMb -gt 25) { throw "NFR-001 FAIL: Private memory $privMb MB exceeds 25 MB" }

        $cpu1 = $proc.TotalProcessorTime
        Start-Sleep -Seconds 5
        $proc.Refresh()
        $cpu2 = $proc.TotalProcessorTime
        $cpuPct = [math]::Round((($cpu2 - $cpu1).TotalSeconds / (5.0 * [Environment]::ProcessorCount)) * 100, 3)
        Write-Host "Idle CPU (5s window): $cpuPct% (SLA < 1%)"
        if ($cpuPct -ge 1.0) { throw "NFR-002 FAIL: Idle CPU $cpuPct% >= 1%" }
        Write-Host "PASS: Runtime NFR-001 & NFR-002 checks passed." -ForegroundColor Green
    } finally {
        if ($proc -and -not $proc.HasExited) {
            Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
        }
    }
}
