<#
.SYNOPSIS
  Randomized multi-run Windows 11 memory benchmark for Steam Pulse (Track B experiment).
.DESCRIPTION
  Builds release binaries (steam-pulse, mem_layers, mem_proto_sw2d), runs each variant
  in Fisher-Yates randomized order at identical dimensions and transparency, collects
  PROCESS_MEMORY_COUNTERS_EX2 private WS, total WS, commit, idle CPU%, restore latency,
  and outputs a sanitized Markdown summary table + JSON artifact.
  Does NOT force working-set trimming and does NOT log secrets, usernames, or SteamIDs.
#>
[CmdletBinding()]
param(
    [int]$Runs = 3,
    [int]$Seed = 42,
    [double]$Width = 420,
    [double]$Height = 840,
    [int]$WarmupSecs = 10,
    [int]$DurationSecs = 25,
    [int]$TrayCycles = 10,
    [int]$SettingsCycles = 3,
    [int]$LongIdleSecs = 0,
    [string]$OutDir = "target/mem_bench_out",
    [switch]$CaptureWpr,
    [switch]$CaptureVmMap,
    [switch]$LiveBinaryCheck
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

if ($Runs -lt 3) {
    throw "-Runs must be >= 3 for statistically meaningful medians."
}

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

Write-Host "Building release binaries..."
cargo build --release --locked --bin steam-pulse --example mem_layers --example mem_proto_sw2d
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

$variants = @(
    @{ Name = "minimal_glow";      Exe = "target/release/examples/mem_layers.exe";     Args = @("--variant", "minimal_glow", "--width", "$Width", "--height", "$Height", "--transparent", "true", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs", "--tray-cycles", "$TrayCycles") },
    @{ Name = "theme_fonts";       Exe = "target/release/examples/mem_layers.exe";     Args = @("--variant", "theme_fonts", "--width", "$Width", "--height", "$Height", "--transparent", "true", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs", "--tray-cycles", "$TrayCycles") },
    @{ Name = "platform_vibrancy"; Exe = "target/release/examples/mem_layers.exe";     Args = @("--variant", "platform_vibrancy", "--width", "$Width", "--height", "$Height", "--transparent", "true", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs", "--tray-cycles", "$TrayCycles") },
    @{ Name = "compact_demo";      Exe = "target/release/examples/mem_layers.exe";     Args = @("--variant", "compact_demo", "--width", "$Width", "--height", "$Height", "--transparent", "true", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs", "--tray-cycles", "$TrayCycles", "--settings-cycles", "$SettingsCycles") },
    @{ Name = "full_demo";         Exe = "target/release/examples/mem_layers.exe";     Args = @("--variant", "full_demo", "--width", "$Width", "--height", "$Height", "--transparent", "true", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs", "--tray-cycles", "$TrayCycles", "--settings-cycles", "$SettingsCycles") },
    @{ Name = "sw2d_full_demo";    Exe = "target/release/examples/mem_proto_sw2d.exe"; Args = @("--variant", "full_demo", "--width", "$Width", "--height", "$Height", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs", "--tray-cycles", "$TrayCycles") }
)

$schedule = [System.Collections.Generic.List[object]]::new()
for ($r = 1; $r -le $Runs; $r++) {
    foreach ($v in $variants) {
        $schedule.Add([PSCustomObject]@{ Run = $r; Variant = $v })
    }
}

# Fisher-Yates shuffle for deterministic randomized execution order.
$rng = [System.Random]::new($Seed)
for ($i = $schedule.Count - 1; $i -gt 0; $i--) {
    $j = $rng.Next(0, $i + 1)
    $tmp = $schedule[$i]
    $schedule[$i] = $schedule[$j]
    $schedule[$j] = $tmp
}

function Get-Median([double[]]$Values) {
    if (-not $Values -or $Values.Count -eq 0) { return $null }
    $sorted = $Values | Sort-Object
    $mid = [int][Math]::Floor($sorted.Count / 2)
    if ($sorted.Count % 2 -eq 0) {
        return ($sorted[$mid - 1] + $sorted[$mid]) / 2.0
    }
    return $sorted[$mid]
}

if ($CaptureWpr) {
    $wpr = Get-Command wpr.exe -ErrorAction SilentlyContinue
    if ($wpr) {
        Write-Host "Starting WPR capture (ReferenceSet + Heap)..."
        & wpr.exe -start ReferenceSet -start Heap
    } else {
        Write-Warning "wpr.exe not found; skipping WPR capture."
        $CaptureWpr = $false
    }
}

$logicalCpus = [Environment]::ProcessorCount
$results = [System.Collections.Generic.List[object]]::new()

foreach ($item in $schedule) {
    $name = $item.Variant.Name
    $runId = $item.Run
    $jsonPath = Join-Path $OutDir "${name}_run${runId}.json"
    $fullArgs = @($item.Variant.Args + @("--json-out", $jsonPath))
    Write-Host "[run $runId/$Runs] $name ..."

    $proc = Start-Process -FilePath $item.Variant.Exe -ArgumentList $fullArgs -PassThru -NoNewWindow
    $cpuStart = 0.0
    $tStart = Get-Date
    Start-Sleep -Seconds ([Math]::Min($WarmupSecs, $DurationSecs))
    if (-not $proc.HasExited) {
        $proc.Refresh()
        $cpuStart = $proc.TotalProcessorTime.TotalSeconds
        $tStart = Get-Date
    }
    $cpuEnd = $cpuStart
    $tEnd = $tStart
    while (-not $proc.HasExited) {
        Start-Sleep -Milliseconds 500
        if (-not $proc.HasExited) {
            $proc.Refresh()
            $cpuEnd = $proc.TotalProcessorTime.TotalSeconds
            $tEnd = Get-Date
        }
    }
    $proc.WaitForExit()
    $wallSecs = ($tEnd - $tStart).TotalSeconds
    $idleCpuPct = if ($wallSecs -gt 0.2) {
        (($cpuEnd - $cpuStart) / ($wallSecs * $logicalCpus)) * 100.0
    } else {
        $null
    }

    if ($CaptureVmMap -and $runId -eq 1 -and ($name -eq "full_demo" -or $name -eq "sw2d_full_demo")) {
        Write-Warning "VMMap requires a live PID before exit; run vmmap64.exe manually with a longer -DurationSecs (e.g. -DurationSecs 120)."
    }

    if (Test-Path $jsonPath) {
        $data = Get-Content $jsonPath -Raw | ConvertFrom-Json
        $latMedian = $null
        if ($data.PSObject.Properties["tray_restore_latencies_ms"]) {
            $latMedian = Get-Median ([double[]]$data.tray_restore_latencies_ms)
        } elseif ($data.PSObject.Properties["cycles"] -and $data.cycles.tray_restore_latencies_ms) {
            $latMedian = Get-Median ([double[]]$data.cycles.tray_restore_latencies_ms)
        }
        $results.Add([PSCustomObject]@{
            Variant         = $name
            Run             = $runId
            PrivateWsMiB    = $data.median_private_ws_mib
            TotalWsMiB      = $data.median_total_ws_mib
            CommitMiB       = $data.median_commit_mib
            PeakRustMiB     = $data.peak_rust_alloc_mib
            IdleCpuPct      = $idleCpuPct
            RestoreLatMs    = $latMedian
        })
    } else {
        Write-Warning "Missing JSON output for $name run $runId"
    }
}

if ($CaptureWpr) {
    $etlPath = Join-Path $OutDir "steam_pulse_mem_bench.etl"
    Write-Host "Stopping WPR capture -> $etlPath"
    & wpr.exe -stop $etlPath
}

Write-Host ""
Write-Host "| Variant | Median Private WS (MiB) | Median Total WS (MiB) | Median Commit (MiB) | Median Peak Rust (MiB) | Median Idle CPU (%) | Median Restore (ms) |"
Write-Host "|---|---:|---:|---:|---:|---:|---:|"
foreach ($v in $variants) {
    $rows = $results | Where-Object { $_.Variant -eq $v.Name }
    if (-not $rows) { continue }
    $pws = Get-Median ([double[]]($rows | Where-Object { $null -ne $_.PrivateWsMiB } | ForEach-Object { $_.PrivateWsMiB }))
    $tws = Get-Median ([double[]]($rows | Where-Object { $null -ne $_.TotalWsMiB } | ForEach-Object { $_.TotalWsMiB }))
    $cmt = Get-Median ([double[]]($rows | Where-Object { $null -ne $_.CommitMiB } | ForEach-Object { $_.CommitMiB }))
    $rst = Get-Median ([double[]]($rows | Where-Object { $null -ne $_.PeakRustMiB } | ForEach-Object { $_.PeakRustMiB }))
    $cpu = Get-Median ([double[]]($rows | Where-Object { $null -ne $_.IdleCpuPct } | ForEach-Object { $_.IdleCpuPct }))
    $lat = Get-Median ([double[]]($rows | Where-Object { $null -ne $_.RestoreLatMs } | ForEach-Object { $_.RestoreLatMs }))
    $fmt = { param($x) if ($null -eq $x) { "N/A" } else { "{0:F2}" -f $x } }
    Write-Host ("| {0} | {1} | {2} | {3} | {4} | {5} | {6} |" -f $v.Name, (& $fmt $pws), (& $fmt $tws), (& $fmt $cmt), (& $fmt $rst), (& $fmt $cpu), (& $fmt $lat))
}

$summaryPath = Join-Path $OutDir "summary.json"
$results | ConvertTo-Json -Depth 4 | Set-Content -Path $summaryPath -Encoding UTF8
Write-Host "`nSanitized raw summary written to $summaryPath"

if ($LiveBinaryCheck) {
    $idleSecs = if ($LongIdleSecs -gt 0) { $LongIdleSecs } else { 60 }
    Write-Host "`nLaunching release steam-pulse.exe (--demo --no-tray) for ${idleSecs}s idle check..."
    $p = Start-Process -FilePath "target/release/steam-pulse.exe" -ArgumentList @("--demo", "--no-tray") -PassThru
    Start-Sleep -Seconds $idleSecs
    if (-not $p.HasExited) {
        $p.Refresh()
        Write-Host ("Live demo WorkingSet: {0:F2} MiB | PrivateMemorySize64 (commit): {1:F2} MiB" -f ($p.WorkingSet64 / 1MB), ($p.PrivateMemorySize64 / 1MB))
        if ($CaptureVmMap) {
            $vmmap = Get-Command vmmap64.exe -ErrorAction SilentlyContinue
            if ($vmmap) {
                $vmPath = Join-Path $OutDir "steam_pulse_demo.mmp"
                & vmmap64.exe -accepteula -p $p.Id $vmPath
            } else {
                Write-Warning "vmmap64.exe not found; skipping VMMap snapshot."
            }
        }
        Stop-Process -Id $p.Id -Force
    }
    Write-Host "Note: verify live Steam (~3s) and Epic (~3s) friend refresh intervals against your configured test account separately without committing secrets."
}
