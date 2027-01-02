<#
.SYNOPSIS
  Randomized multi-run Windows 11 memory & backend benchmark for Steam Pulse (Track B).
.DESCRIPTION
  Builds release binaries (steam-pulse, mem_layers, mem_proto_sw2d), creates a fresh
  timestamped output folder, runs the selected suite in Fisher-Yates randomized order
  at identical dimensions/transparency/DPI and shared frame cadence, enforces exit codes
  and timeouts, samples idle CPU strictly inside a separate window, and emits a sanitized
  Markdown summary table + JSON summary. Does NOT trim working sets and does NOT print
  secrets, usernames, SteamIDs, or local profile paths.
#>
[CmdletBinding()]
param(
    [ValidateSet("Core", "GlowLayers", "Retention", "Sw2dOpt", "GlowParity", "All")]
    [string]$Suite = "Core",
    [int]$Runs = 3,
    [int]$Seed = 42,
    [double]$Width = 420,
    [double]$Height = 840,
    [double]$TargetHz = 1.0,
    [int]$WarmupSecs = 10,
    [int]$DurationSecs = 25,
    [double]$CpuWindowStartSecs = 11.5,
    [double]$CpuWindowEndSecs = 24.0,
    [int]$TrayCycles = 10,
    [int]$SettingsCycles = 3,
    [int]$AnimFrames = 40,
    [int]$CooldownSecs = 300,
    [int]$RunTimeoutSecs = 180,
    [int]$LongIdleSecs = 0,
    [string]$OutDir = "target/mem_bench_out",
    [string]$LiveProfileDir = "",
    [switch]$CaptureWpr,
    [switch]$CaptureVmMap,
    [switch]$LiveBinaryCheck
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

if ($Runs -lt 3 -and $Suite -ne "Retention" -and $Suite -ne "GlowParity") {
    throw "-Runs must be >= 3 for statistically meaningful medians (except Retention/GlowParity)."
}
if ($CpuWindowEndSecs -le $CpuWindowStartSecs) {
    throw "-CpuWindowEndSecs must be greater than -CpuWindowStartSecs."
}
if ($TargetHz -le 0) {
    throw "-TargetHz must be > 0."
}

$stamp = Get-Date -Format "yyyyMMdd_HHmmss_fff"
$runDir = Join-Path $OutDir "${stamp}_${Suite}"
New-Item -ItemType Directory -Force -Path $runDir | Out-Null
Write-Host "Output folder: $runDir"

Write-Host "Building release binaries..."
$buildArgs = @("build", "--release", "--locked", "--bin", "steam-pulse", "--example", "mem_layers", "--example", "mem_proto_sw2d")
if ($Suite -eq "GlowParity" -or $Suite -eq "All") {
    $buildArgs += @("--example", "mem_glow_parity")
}
& cargo @buildArgs
if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }

$layersExe = "target/release/examples/mem_layers.exe"
$sw2dExe   = "target/release/examples/mem_proto_sw2d.exe"
$parityExe = "target/release/examples/mem_glow_parity.exe"

$coreVariants = @(
    @{ Name = "minimal_glow_16k";  Exe = $layersExe; Timeout = $RunTimeoutSecs; Args = @("--variant", "minimal_glow_16k", "--width", "$Width", "--height", "$Height", "--transparent", "true", "--target-hz", "$TargetHz", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs", "--tray-cycles", "$TrayCycles") },
    @{ Name = "minimal_glow_2k";   Exe = $layersExe; Timeout = $RunTimeoutSecs; Args = @("--variant", "minimal_glow_2k",  "--width", "$Width", "--height", "$Height", "--transparent", "true", "--target-hz", "$TargetHz", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs", "--tray-cycles", "$TrayCycles") },
    @{ Name = "theme_fonts";       Exe = $layersExe; Timeout = $RunTimeoutSecs; Args = @("--variant", "theme_fonts",      "--width", "$Width", "--height", "$Height", "--transparent", "true", "--target-hz", "$TargetHz", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs", "--tray-cycles", "$TrayCycles") },
    @{ Name = "platform_vibrancy"; Exe = $layersExe; Timeout = $RunTimeoutSecs; Args = @("--variant", "platform_vibrancy","--width", "$Width", "--height", "$Height", "--transparent", "true", "--target-hz", "$TargetHz", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs", "--tray-cycles", "$TrayCycles") },
    @{ Name = "compact_demo";      Exe = $layersExe; Timeout = $RunTimeoutSecs; Args = @("--variant", "compact_demo",     "--width", "$Width", "--height", "$Height", "--transparent", "true", "--target-hz", "$TargetHz", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs", "--tray-cycles", "$TrayCycles") },
    @{ Name = "full_demo";         Exe = $layersExe; Timeout = $RunTimeoutSecs; Args = @("--variant", "full_demo",        "--width", "$Width", "--height", "$Height", "--transparent", "true", "--target-hz", "$TargetHz", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs", "--tray-cycles", "$TrayCycles") },
    @{ Name = "sw2d_full_demo";    Exe = $sw2dExe;   Timeout = $RunTimeoutSecs; Args = @("--variant", "full_demo",        "--mode", "simd_all", "--with-textures", "--width", "$Width", "--height", "$Height", "--target-hz", "$TargetHz", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs", "--anim-frames", "$AnimFrames", "--tray-cycles", "$TrayCycles") }
)

$glowLayerVariants = @(
    @{ Name = "minimal_glow_16k";      Exe = $layersExe; Timeout = $RunTimeoutSecs; Args = @("--variant", "minimal_glow_16k",      "--width", "$Width", "--height", "$Height", "--transparent", "true", "--target-hz", "$TargetHz", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs") },
    @{ Name = "minimal_glow_2k";       Exe = $layersExe; Timeout = $RunTimeoutSecs; Args = @("--variant", "minimal_glow_2k",       "--width", "$Width", "--height", "$Height", "--transparent", "true", "--target-hz", "$TargetHz", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs") },
    @{ Name = "theme_fonts";           Exe = $layersExe; Timeout = $RunTimeoutSecs; Args = @("--variant", "theme_fonts",           "--width", "$Width", "--height", "$Height", "--transparent", "true", "--target-hz", "$TargetHz", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs") },
    @{ Name = "platform_vibrancy";     Exe = $layersExe; Timeout = $RunTimeoutSecs; Args = @("--variant", "platform_vibrancy",     "--width", "$Width", "--height", "$Height", "--transparent", "true", "--target-hz", "$TargetHz", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs") },
    @{ Name = "ui_cards_only";         Exe = $layersExe; Timeout = $RunTimeoutSecs; Args = @("--variant", "ui_cards_only",         "--width", "$Width", "--height", "$Height", "--transparent", "true", "--target-hz", "$TargetHz", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs") },
    @{ Name = "ui_cards_chart";        Exe = $layersExe; Timeout = $RunTimeoutSecs; Args = @("--variant", "ui_cards_chart",        "--width", "$Width", "--height", "$Height", "--transparent", "true", "--target-hz", "$TargetHz", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs") },
    @{ Name = "ui_cards_chart_shapes"; Exe = $layersExe; Timeout = $RunTimeoutSecs; Args = @("--variant", "ui_cards_chart_shapes", "--width", "$Width", "--height", "$Height", "--transparent", "true", "--target-hz", "$TargetHz", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs") },
    @{ Name = "full_demo_tol_0_10";    Exe = $layersExe; Timeout = $RunTimeoutSecs; Args = @("--variant", "full_demo",             "--bezier-tolerance", "0.10", "--width", "$Width", "--height", "$Height", "--transparent", "true", "--target-hz", "$TargetHz", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs") },
    @{ Name = "full_demo";             Exe = $layersExe; Timeout = $RunTimeoutSecs; Args = @("--variant", "full_demo",             "--width", "$Width", "--height", "$Height", "--transparent", "true", "--target-hz", "$TargetHz", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs") },
    @{ Name = "full_demo_textures";    Exe = $layersExe; Timeout = $RunTimeoutSecs; Args = @("--variant", "full_demo_textures",    "--width", "$Width", "--height", "$Height", "--transparent", "true", "--target-hz", "$TargetHz", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs") }
)

$retTimeout = [Math]::Max($RunTimeoutSecs, $DurationSecs + $CooldownSecs + 120)
$retentionVariants = @(
    @{ Name = "retention_settings_only"; Exe = $layersExe; Timeout = $retTimeout; Args = @("--variant", "full_demo_textures", "--width", "$Width", "--height", "$Height", "--transparent", "true", "--target-hz", "$TargetHz", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs", "--settings-cycles", "$SettingsCycles", "--tray-cycles", "0", "--cooldown-secs", "$CooldownSecs") },
    @{ Name = "retention_tray_only";     Exe = $layersExe; Timeout = $retTimeout; Args = @("--variant", "full_demo_textures", "--width", "$Width", "--height", "$Height", "--transparent", "true", "--target-hz", "$TargetHz", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs", "--settings-cycles", "0", "--tray-cycles", "$TrayCycles", "--cooldown-secs", "$CooldownSecs") }
)

$sw2dOptVariants = @(
    @{ Name = "sw2d_scalar_tex";      Exe = $sw2dExe; Timeout = $RunTimeoutSecs; Args = @("--variant", "full_demo", "--mode", "scalar",      "--with-textures", "--width", "$Width", "--height", "$Height", "--target-hz", "$TargetHz", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs", "--anim-frames", "$AnimFrames", "--tray-cycles", "$TrayCycles") },
    @{ Name = "sw2d_simd_tex";        Exe = $sw2dExe; Timeout = $RunTimeoutSecs; Args = @("--variant", "full_demo", "--mode", "simd",        "--with-textures", "--width", "$Width", "--height", "$Height", "--target-hz", "$TargetHz", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs", "--anim-frames", "$AnimFrames", "--tray-cycles", "$TrayCycles") },
    @{ Name = "sw2d_simd_dirty_tex";  Exe = $sw2dExe; Timeout = $RunTimeoutSecs; Args = @("--variant", "full_demo", "--mode", "simd_dirty",  "--with-textures", "--width", "$Width", "--height", "$Height", "--target-hz", "$TargetHz", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs", "--anim-frames", "$AnimFrames", "--tray-cycles", "$TrayCycles") },
    @{ Name = "sw2d_simd_static_tex"; Exe = $sw2dExe; Timeout = $RunTimeoutSecs; Args = @("--variant", "full_demo", "--mode", "simd_static", "--with-textures", "--width", "$Width", "--height", "$Height", "--target-hz", "$TargetHz", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs", "--anim-frames", "$AnimFrames", "--tray-cycles", "$TrayCycles") },
    @{ Name = "sw2d_simd_all_tex";    Exe = $sw2dExe; Timeout = $RunTimeoutSecs; Args = @("--variant", "full_demo", "--mode", "simd_all",    "--with-textures", "--width", "$Width", "--height", "$Height", "--target-hz", "$TargetHz", "--warmup-secs", "$WarmupSecs", "--duration-secs", "$DurationSecs", "--anim-frames", "$AnimFrames", "--tray-cycles", "$TrayCycles") }
)

if ($Suite -eq "GlowParity" -or $Suite -eq "All") {
    $parityDir = Join-Path $runDir "glow_parity"
    $parityJson = Join-Path $runDir "glow_parity.json"
    Write-Host "Running Glow vs sw2d parity suite -> $parityDir ..."
    & $parityExe --dump-dir $parityDir --json-out $parityJson
    if ($LASTEXITCODE -ne 0) { throw "mem_glow_parity.exe failed with exit code $LASTEXITCODE" }
}

if ($Suite -eq "GlowParity") {
    Write-Host "GlowParity suite completed. Output: $runDir"
    exit 0
}

$variants = switch ($Suite) {
    "Core"       { $coreVariants }
    "GlowLayers" { $glowLayerVariants }
    "Retention"  { $retentionVariants }
    "Sw2dOpt"    { $sw2dOptVariants }
    "All"        { $coreVariants + $glowLayerVariants + $sw2dOptVariants + $retentionVariants }
}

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
        Write-Host "Starting system-wide WPR capture (ReferenceSet + Heap; run on a dedicated test machine)..."
        & wpr.exe -start ReferenceSet -start Heap
        if ($LASTEXITCODE -ne 0) { throw "wpr.exe -start failed with exit code $LASTEXITCODE" }
    } else {
        Write-Warning "wpr.exe not found; skipping WPR capture."
        $CaptureWpr = $false
    }
}

$logicalCpus = [Environment]::ProcessorCount
$results = [System.Collections.Generic.List[object]]::new()

try {
    foreach ($item in $schedule) {
        $name = $item.Variant.Name
        $runId = $item.Run
        $timeout = $item.Variant.Timeout
        $jsonPath = Join-Path $runDir "${name}_run${runId}.json"
        $fullArgs = @($item.Variant.Args + @("--json-out", $jsonPath))
        Write-Host "[run $runId/$Runs] $name (timeout=${timeout}s)..."

        $sw = [System.Diagnostics.Stopwatch]::StartNew()
        $proc = Start-Process -FilePath $item.Variant.Exe -ArgumentList $fullArgs -PassThru -NoNewWindow
        $cpuStart = $null
        $cpuStartAt = $null
        $cpuEnd = $null
        $cpuEndAt = $null

        while (-not $proc.HasExited) {
            $elapsed = $sw.Elapsed.TotalSeconds
            if ($elapsed -ge $timeout) {
                Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
                throw "Timed out waiting for $name run $runId after ${timeout}s"
            }
            if ($null -eq $cpuStart -and $elapsed -ge $CpuWindowStartSecs) {
                $proc.Refresh()
                if (-not $proc.HasExited) {
                    $cpuStart = $proc.TotalProcessorTime.TotalSeconds
                    $cpuStartAt = $elapsed
                }
            }
            if ($null -ne $cpuStart -and $elapsed -le $CpuWindowEndSecs) {
                $proc.Refresh()
                if (-not $proc.HasExited) {
                    $cpuEnd = $proc.TotalProcessorTime.TotalSeconds
                    $cpuEndAt = $elapsed
                }
            }
            Start-Sleep -Milliseconds 100
        }
        $proc.WaitForExit()
        if ($proc.ExitCode -ne 0) {
            throw "$name run $runId exited with non-zero code $($proc.ExitCode)"
        }
        if (-not (Test-Path $jsonPath)) {
            throw "Missing JSON output for $name run $runId ($jsonPath)"
        }

        $data = Get-Content $jsonPath -Raw | ConvertFrom-Json
        if (-not $data.samples -or $data.samples.Count -eq 0) {
            throw "No samples recorded for $name run $runId"
        }
        if (-not $data.steady_frames -or $data.steady_frames -le 0) {
            throw "Zero steady frames recorded for $name run $runId"
        }

        $idleCpuPct = $null
        if ($null -ne $cpuStart -and $null -ne $cpuEnd -and ($cpuEndAt - $cpuStartAt) -gt 0.2) {
            $idleCpuPct = (($cpuEnd - $cpuStart) / (($cpuEndAt - $cpuStartAt) * $logicalCpus)) * 100.0
        }

        $uiLat = $null
        $postPresentLat = $null
        if ($data.PSObject.Properties["tray_restore_ui_latencies_ms"]) {
            $uiLat = Get-Median ([double[]]$data.tray_restore_ui_latencies_ms)
            $postPresentLat = Get-Median ([double[]]$data.tray_restore_post_present_ms)
        } elseif ($data.PSObject.Properties["cycles"] -and $data.cycles.tray_restore_ui_latencies_ms) {
            $uiLat = Get-Median ([double[]]$data.cycles.tray_restore_ui_latencies_ms)
            $postPresentLat = Get-Median ([double[]]$data.cycles.tray_restore_post_present_ms)
        }

        $coldUiMs = $null; $coldRasterMs = $null; $coldPresMs = $null
        $steadyUiMs = $null; $steadyRasterMs = $null; $steadyPresMs = $null
        $animP95UiMs = $null; $animP95RasterMs = $null; $animP95PresMs = $null
        $mipExtraBytes = $null
        if ($data.PSObject.Properties["cold_timings"] -and $data.cold_timings) {
            $coldUiMs = $data.cold_timings.ui_prep_ms
            $coldRasterMs = $data.cold_timings.raster_ms
            $coldPresMs = $data.cold_timings.present_ms
        }
        if ($data.PSObject.Properties["median_steady_ui_prep_ms"]) {
            $steadyUiMs = $data.median_steady_ui_prep_ms
            $steadyRasterMs = $data.median_steady_raster_ms
            $steadyPresMs = $data.median_steady_present_ms
        }
        if ($data.PSObject.Properties["anim_p95_ui_prep_ms"]) {
            $animP95UiMs = $data.anim_p95_ui_prep_ms
            $animP95RasterMs = $data.anim_p95_raster_ms
            $animP95PresMs = $data.anim_p95_present_ms
        }
        if ($data.PSObject.Properties["texture_memory"] -and $data.texture_memory) {
            $mipExtraBytes = $data.texture_memory.mip_extra_bytes
        }

        $results.Add([PSCustomObject]@{
            Variant            = $name
            Run                = $runId
            MeasuredHz         = $data.measured_steady_hz
            PrivateWsMiB       = $data.median_private_ws_mib
            TotalWsMiB         = $data.median_total_ws_mib
            CommitMiB          = $data.median_commit_mib
            PeakRustMiB        = $data.peak_rust_alloc_mib
            IdleCpuPct         = $idleCpuPct
            RestoreUiMs        = $uiLat
            RestorePostPresMs  = $postPresentLat
            ColdUiMs           = $coldUiMs
            ColdRasterMs       = $coldRasterMs
            ColdPresMs         = $coldPresMs
            SteadyUiMs         = $steadyUiMs
            SteadyRasterMs     = $steadyRasterMs
            SteadyPresMs       = $steadyPresMs
            AnimP95UiMs        = $animP95UiMs
            AnimP95RasterMs    = $animP95RasterMs
            AnimP95PresMs      = $animP95PresMs
            MipExtraBytes      = $mipExtraBytes
            SteadyFrames       = $data.steady_frames
        })
    }
}
finally {
    if ($CaptureWpr) {
        $etlPath = Join-Path $runDir "steam_pulse_mem_bench.etl"
        Write-Host "Stopping WPR capture -> $etlPath"
        & wpr.exe -stop $etlPath
    }
}

Write-Host ""
Write-Host "| Variant | Measured Hz | Median Private WS (MiB) | Median Total WS (MiB) | Median Commit (MiB) | Median Peak Rust (MiB) | Idle CPU (%) | Restore UI (ms) | Restore Post-Present (ms) |"
Write-Host "|---|---:|---:|---:|---:|---:|---:|---:|---:|"
$seen = @{}
foreach ($v in $variants) {
    if ($seen.ContainsKey($v.Name)) { continue }
    $seen[$v.Name] = $true
    $rows = @($results | Where-Object { $_.Variant -eq $v.Name })
    if ($rows.Count -eq 0) { continue }
    $hz  = Get-Median ([double[]]($rows | Where-Object { $null -ne $_.MeasuredHz }        | ForEach-Object { $_.MeasuredHz }))
    $pws = Get-Median ([double[]]($rows | Where-Object { $null -ne $_.PrivateWsMiB }      | ForEach-Object { $_.PrivateWsMiB }))
    $tws = Get-Median ([double[]]($rows | Where-Object { $null -ne $_.TotalWsMiB }        | ForEach-Object { $_.TotalWsMiB }))
    $cmt = Get-Median ([double[]]($rows | Where-Object { $null -ne $_.CommitMiB }         | ForEach-Object { $_.CommitMiB }))
    $rst = Get-Median ([double[]]($rows | Where-Object { $null -ne $_.PeakRustMiB }       | ForEach-Object { $_.PeakRustMiB }))
    $cpu = Get-Median ([double[]]($rows | Where-Object { $null -ne $_.IdleCpuPct }        | ForEach-Object { $_.IdleCpuPct }))
    $uil = Get-Median ([double[]]($rows | Where-Object { $null -ne $_.RestoreUiMs }       | ForEach-Object { $_.RestoreUiMs }))
    $ppl = Get-Median ([double[]]($rows | Where-Object { $null -ne $_.RestorePostPresMs } | ForEach-Object { $_.RestorePostPresMs }))
    $fmt = { param($x) if ($null -eq $x) { "N/A" } else { "{0:F2}" -f $x } }
    Write-Host ("| {0} | {1} | {2} | {3} | {4} | {5} | {6} | {7} | {8} |" -f $v.Name, (& $fmt $hz), (& $fmt $pws), (& $fmt $tws), (& $fmt $cmt), (& $fmt $rst), (& $fmt $cpu), (& $fmt $uil), (& $fmt $ppl))
}

$sw2dRows = @($results | Where-Object { $null -ne $_.ColdRasterMs })
if ($sw2dRows.Count -gt 0) {
    Write-Host ""
    Write-Host "### Separated sw2d timings & mipmap memory"
    Write-Host "| Variant | Cold UI/Rast/Pres (ms) | Steady UI/Rast/Pres (ms) | Anim p95 UI/Rast/Pres (ms) | Mip Extra (KiB) |"
    Write-Host "|---|---:|---:|---:|---:|"
    $seenSw = @{}
    foreach ($v in $variants) {
        if ($seenSw.ContainsKey($v.Name)) { continue }
        $rows = @($sw2dRows | Where-Object { $_.Variant -eq $v.Name })
        if ($rows.Count -eq 0) { continue }
        $seenSw[$v.Name] = $true
        $cui = Get-Median ([double[]]($rows | ForEach-Object { $_.ColdUiMs }))
        $cra = Get-Median ([double[]]($rows | ForEach-Object { $_.ColdRasterMs }))
        $cpr = Get-Median ([double[]]($rows | ForEach-Object { $_.ColdPresMs }))
        $sui = Get-Median ([double[]]($rows | ForEach-Object { $_.SteadyUiMs }))
        $sra = Get-Median ([double[]]($rows | ForEach-Object { $_.SteadyRasterMs }))
        $spr = Get-Median ([double[]]($rows | ForEach-Object { $_.SteadyPresMs }))
        $aui = Get-Median ([double[]]($rows | ForEach-Object { $_.AnimP95UiMs }))
        $ara = Get-Median ([double[]]($rows | ForEach-Object { $_.AnimP95RasterMs }))
        $apr = Get-Median ([double[]]($rows | ForEach-Object { $_.AnimP95PresMs }))
        $mip = Get-Median ([double[]]($rows | Where-Object { $null -ne $_.MipExtraBytes } | ForEach-Object { $_.MipExtraBytes / 1024.0 }))
        $fmt3 = { param($a,$b,$c) "{0:F2} / {1:F2} / {2:F2}" -f $a, $b, $c }
        $fmt1 = { param($x) if ($null -eq $x) { "N/A" } else { "{0:F1}" -f $x } }
        Write-Host ("| {0} | {1} | {2} | {3} | {4} |" -f $v.Name, (& $fmt3 $cui $cra $cpr), (& $fmt3 $sui $sra $spr), (& $fmt3 $aui $ara $apr), (& $fmt1 $mip))
    }
}

$summaryPath = Join-Path $runDir "summary.json"
$results | ConvertTo-Json -Depth 4 | Set-Content -Path $summaryPath -Encoding UTF8
Write-Host "`nSanitized raw summary written to $summaryPath"

if ($LiveBinaryCheck) {
    $idleSecs = if ($LongIdleSecs -gt 0) { $LongIdleSecs } else { 60 }
    $liveArgs = @()
    $modeLabel = "demo (--demo --no-tray)"
    if ($LiveProfileDir -ne "") {
        if (-not (Test-Path $LiveProfileDir)) {
            throw "-LiveProfileDir does not exist"
        }
        $tmpProfile = Join-Path $runDir "tmp_profile_copy"
        Copy-Item -Path $LiveProfileDir -Destination $tmpProfile -Recurse -Force
        $liveArgs = @("--config-dir", $tmpProfile)
        $modeLabel = "profile copy (--config-dir <sanitized temp copy>)"
    } else {
        $liveArgs = @("--demo", "--no-tray")
    }
    Write-Host "`nLaunching release steam-pulse.exe [$modeLabel] for ${idleSecs}s idle check..."
    $p = Start-Process -FilePath "target/release/steam-pulse.exe" -ArgumentList $liveArgs -PassThru
    try {
        Start-Sleep -Seconds ([Math]::Min(10, $idleSecs))
        $p.Refresh()
        if ($p.HasExited) { throw "steam-pulse.exe exited early with code $($p.ExitCode)" }
        $t0 = Get-Date
        $c0 = $p.TotalProcessorTime.TotalSeconds
        $remaining = [Math]::Max(1, $idleSecs - 10)
        Start-Sleep -Seconds $remaining
        $p.Refresh()
        if ($p.HasExited) { throw "steam-pulse.exe exited early with code $($p.ExitCode)" }
        $t1 = Get-Date
        $c1 = $p.TotalProcessorTime.TotalSeconds
        $cpuPct = (($c1 - $c0) / (($t1 - $t0).TotalSeconds * $logicalCpus)) * 100.0
        Write-Host ("Live check [{0}] WorkingSet: {1:F2} MiB | PrivateMemorySize64 (commit): {2:F2} MiB | Idle CPU: {3:F3}%" -f $modeLabel, ($p.WorkingSet64 / 1MB), ($p.PrivateMemorySize64 / 1MB), $cpuPct)
        if ($CaptureVmMap) {
            $vmmap = Get-Command vmmap64.exe -ErrorAction SilentlyContinue
            if ($vmmap) {
                $vmPath = Join-Path $runDir "steam_pulse_live.mmp"
                & vmmap64.exe -accepteula -p $p.Id $vmPath
            } else {
                Write-Warning "vmmap64.exe not found; skipping VMMap snapshot."
            }
        }
    }
    finally {
        if (-not $p.HasExited) {
            Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
        }
    }
}
