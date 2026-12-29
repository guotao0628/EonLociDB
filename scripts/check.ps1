param([string[]]$Changed = @(), [switch]$PlanOnly, [switch]$Full)
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
$null = & "$PSScriptRoot/version.ps1"
. "$PSScriptRoot/version-step.ps1"
foreach ($pair in @('0.1.0-alpha.2 0.1.0-alpha.3','0.1.0-alpha.3 0.1.0-beta.1','0.1.0-beta.1 0.1.0-rc.1','0.1.0-rc.1 0.1.0','0.1.0 0.1.1','0.1.1 0.2.0-alpha.1')) {
    $steps=$pair.Split(' ')
    if (!(Test-VersionStep $steps[0] $steps[1])) { throw $pair }
}
foreach ($pair in @('0.1.0-alpha.2 0.1.0','0.1.0-alpha.2 0.1.0-alpha.4','0.1.0-beta.1 0.1.0-rc.2','0.1.0 0.1.0','0.1.0 0.0.9','0.1.0 0.1.2')) {
    $steps=$pair.Split(' ')
    if (Test-VersionStep $steps[0] $steps[1]) { throw $pair }
}
$metadata = cargo metadata --no-deps --locked --offline --format-version 1 | ConvertFrom-Json
if ($LASTEXITCODE) { throw 'metadata' }
$packages = $metadata.packages
foreach ($package in $packages) {
    if ($package.license -ne 'Apache-2.0') { throw "License mismatch $($package.name)" }
}
$selected = @()
$all = $Full -or !$Changed.Count
foreach ($file in $Changed) {
    if ($file -match '^(crates/eonloci-(domain|core|engine)/|Cargo\.|scripts/|fixtures/|\.github/)') { $all = $true }
    elseif ($file -match '^middleware/([^/]+)/') { $selected += "eonloci-$($Matches[1])" }
    elseif ($file -match '^apps/([^/]+)/') { $selected += $Matches[1] }
    elseif (!$file.EndsWith('.md')) { $all = $true }
}
if ($all) { $selected = @($packages.name) }
do {
    $count = $selected.Count
    foreach ($package in $packages) {
        if ($selected -contains $package.name) { continue }
        foreach ($dependency in $package.dependencies) {
            if ($selected -contains $dependency.name) { $selected += $package.name; break }
        }
    }
} while ($selected.Count -gt $count)
$selected = @($selected | Sort-Object -Unique)
if ($PlanOnly) { return $selected }
foreach ($doc in (Get-ChildItem -Path *.md,docs/*.md)) {
    foreach ($link in [regex]::Matches((Get-Content $doc.FullName -Raw), '\]\(([^)]+)\)')) {
        $target = $link.Groups[1].Value.Split('#')[0]
        if ($target -and $target -notmatch '^[a-z]+:' -and !(Test-Path -LiteralPath (Join-Path $doc.DirectoryName $target))) { throw "Missing $target" }
    }
}
if (!$selected.Count) { return }
$flags = @()
foreach ($package in $selected) { $flags += @('-p',$package) }
cargo fmt --all -- --check
if ($LASTEXITCODE) { throw 'fmt' }
cargo clippy @flags --all-targets --locked --offline -- -D warnings
if ($LASTEXITCODE) { throw 'clippy' }
cargo test @flags --lib --bins --locked --offline
if ($LASTEXITCODE) { throw 'unit' }
if ($selected -contains 'eonloci-cli') {
    cargo test --locked --offline -p eonloci-cli --test p0
    if ($LASTEXITCODE) { throw 'integration' }
}
