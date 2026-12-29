$ErrorActionPreference='Stop'
Set-Location (Join-Path $PSScriptRoot '..')
cargo build --release --locked --offline --example p0_bench
if ($LASTEXITCODE) { throw 'benchmark build failed' }
$exe = if ($IsWindows) { 'target/release/examples/p0_bench.exe' } else { 'target/release/examples/p0_bench' }
$opts = @{ FilePath=(Resolve-Path $exe).Path; PassThru=$true; RedirectStandardOutput='target/p0-results.jsonl'; RedirectStandardError='target/p0-errors.log' }
if ($IsWindows) { $opts.WindowStyle='Hidden' }
$job = Start-Process @opts
$peak=0
while (!$job.WaitForExit(200)) {
    $job.Refresh()
    $peak=[math]::Max([long]$peak,[long]$job.PeakWorkingSet64)
}
$job.WaitForExit()
if ($job.ExitCode -ne 0) { throw 'benchmark failed' }
$results = Get-Content target/p0-results.jsonl | ForEach-Object { $_ | ConvertFrom-Json }
if ($results.Count -ne 72) { throw 'incomplete samples' }
@{peak_bytes=$peak;cpu_seconds=$job.TotalProcessorTime.TotalSeconds;rust=(rustc -V);arch=[System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString();cores=[Environment]::ProcessorCount} | ConvertTo-Json | Set-Content target/p0-usage.json
Get-Content target/p0-usage.json
