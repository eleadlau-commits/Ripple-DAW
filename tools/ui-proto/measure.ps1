# The native UI prototype's measurement on Windows: today's desktop app, the egui prototype and
# the iced prototype each play the same 20 s script over the same 500-track song, three times,
# while this script samples the memory of each program and every process it starts (WebView2's
# included). Writes results.json beside this script and prints a table.
#
#   powershell -ExecutionPolicy Bypass -File measure.ps1 [-Runs 3]
#
# Expects, beside it: proto_egui.exe, proto_iced.exe and workspace\ripple-workspace.exe (with
# its web folder). Close other heavy apps first; keep the laptop on mains power.
param([int]$Runs = 3)
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path

function Tree-Ids([int]$root) {
  $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId
  $ids = @($root); $grew = $true
  while ($grew) {
    $grew = $false
    foreach ($p in $all) { if ($ids -contains $p.ParentProcessId -and -not ($ids -contains $p.ProcessId)) { $ids += $p.ProcessId; $grew = $true } }
  }
  $ids
}

function Measure-One([string]$name, [string]$exe, [string[]]$arguments, [hashtable]$envs, [string]$report) {
  Remove-Item $report -ErrorAction SilentlyContinue
  foreach ($k in $envs.Keys) { Set-Item -Path "Env:$k" -Value $envs[$k] }
  # Windows PowerShell 5.1 refuses an empty -ArgumentList, so it is passed only when there are
  # arguments, each quoted (paths may hold spaces).
  $start = @{ FilePath = $exe; PassThru = $true; WorkingDirectory = (Split-Path -Parent $exe) }
  $list = @($arguments | Where-Object { $_ }) | ForEach-Object { '"' + $_ + '"' }
  if ($list.Count -gt 0) { $start.ArgumentList = $list }
  $p = Start-Process @start
  foreach ($k in $envs.Keys) { Remove-Item -Path "Env:$k" }
  $peakWs = 0.0; $peakPriv = 0.0; $deadline = (Get-Date).AddMinutes(5); $ids = @($p.Id); $tick = 0
  while (-not $p.HasExited -and (Get-Date) -lt $deadline) {
    if ($tick % 5 -eq 0) { $ids = Tree-Ids $p.Id }
    $tick++
    $procs = $ids | ForEach-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue }
    $ws = ($procs | Measure-Object WorkingSet64 -Sum).Sum / 1MB
    $priv = ($procs | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB
    if ($ws -gt $peakWs) { $peakWs = $ws }
    if ($priv -gt $peakPriv) { $peakPriv = $priv }
    Start-Sleep -Milliseconds 200
  }
  if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force; throw "$name did not finish in 5 minutes" }
  Start-Sleep -Milliseconds 500
  $r = Get-Content $report -Raw | ConvertFrom-Json
  $r | Add-Member -NotePropertyName treePeakWorkingSetMB -NotePropertyValue ([math]::Round($peakWs, 1))
  $r | Add-Member -NotePropertyName treePeakPrivateMB -NotePropertyValue ([math]::Round($peakPriv, 1))
  $r | Add-Member -NotePropertyName program -NotePropertyValue $name
  $r
}

$gpu = (Get-CimInstance Win32_VideoController | Select-Object -ExpandProperty Name) -join '; '
$cpu = (Get-CimInstance Win32_Processor | Select-Object -First 1 -ExpandProperty Name)
$screen = (Get-CimInstance Win32_VideoController | Select-Object -First 1 | ForEach-Object { "$($_.CurrentHorizontalResolution)x$($_.CurrentVerticalResolution) @ $($_.CurrentRefreshRate) Hz" })
$results = @()
$ws = Join-Path $here 'workspace\ripple-workspace.exe'
for ($i = 1; $i -le $Runs; $i++) {
  Write-Host "Run $i of $Runs"
  $results += Measure-One 'egui' (Join-Path $here 'proto_egui.exe') @('--out', (Join-Path $here 'egui.json')) @{} (Join-Path $here 'egui.json')
  $results += Measure-One 'iced' (Join-Path $here 'proto_iced.exe') @('--out', (Join-Path $here 'iced.json')) @{} (Join-Path $here 'iced.json')
  if (Test-Path $ws) {
    $results += Measure-One 'workspace' $ws @() @{
      RIPPLE_BENCH_UI = (Join-Path $here 'workspace.json')
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--disable-gpu-vsync --disable-frame-rate-limit'
    } (Join-Path $here 'workspace.json')
  }
}
$out = [ordered]@{ machine = [ordered]@{ cpu = $cpu; gpu = $gpu; screen = $screen; when = (Get-Date).ToString('s') }; runs = $results }
$out | ConvertTo-Json -Depth 6 | Set-Content (Join-Path $here 'results.json') -Encoding utf8
$results | Select-Object program, fps, @{n='p50 ms';e={$_.interval.p50}}, @{n='p95 ms';e={$_.interval.p95}}, @{n='p99 ms';e={$_.interval.p99}}, @{n='work p50 ms';e={$_.work.p50}}, over16ms, treePeakWorkingSetMB, treePeakPrivateMB | Format-Table -AutoSize
Write-Host "Saved $(Join-Path $here 'results.json')"
