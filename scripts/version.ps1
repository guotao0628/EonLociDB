param([string]$Tag = $env:GITHUB_REF_NAME)
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
$packages=(cargo metadata --locked --offline --format-version 1 --no-deps | ConvertFrom-Json).packages
if ($LASTEXITCODE -or !$packages) { throw 'cargo metadata' }
$version=$packages[0].version
if ($version -cnotmatch '^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(-(alpha|beta|rc)\.[1-9]\d*)?$') { throw 'Invalid version' }
foreach ($package in $packages) {
    if ($package.version -cne $version) { throw "Mixed versions at $($package.name)" }
}
$entry=Get-Content CHANGELOG.md | Where-Object { $_ -match '^## ' } | Select-Object -First 1
if (!$entry -or ($entry -split '\s+')[1] -cne "v$version") { throw 'Missing release notes' }
if ($env:GITHUB_REF_TYPE -eq 'tag' -and $Tag -cne "v$version") { throw 'Tag mismatch' }
. "$PSScriptRoot/version-step.ps1"
$prior=Get-Content CHANGELOG.md | Where-Object { $_ -match '^## v' } | Select-Object -Skip 1 -First 1
if (!$prior -or !(Test-VersionStep ($prior -split '\s+')[1] $version)) { throw 'Invalid version step' }
return $version
