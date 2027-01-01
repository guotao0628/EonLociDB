# Build and verify an unsigned portable bundle.
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
if (!$IsWindows -or [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString() -ne 'X64') { throw 'Requires PowerShell 7 on Windows x64' }
cargo build --locked --offline --release -p eonloci-cli
if ($LASTEXITCODE) { throw 'build failed' }
$version = & "$PSScriptRoot/version.ps1"
if ((& ./target/release/eonloci-cli.exe --version) -cne "EonLociDB $version") { throw 'CLI version mismatch' }
$dir = (New-Item -ItemType Directory -Path (Join-Path target ('preview-' + [guid]::NewGuid()))).FullName
Copy-Item -LiteralPath target/release/eonloci-cli.exe,LICENSE,NOTICE,docs/SERIES.md,docs/WINDOWS.md,docs/SESSION.md,docs/RELIABILITY.md,docs/P0_PREVIEW.md,CHANGELOG.md,scripts/portable-check.ps1,Cargo.lock -Destination $dir
Copy-Item -LiteralPath fixtures -Destination $dir -Recurse
Set-Content -LiteralPath (Join-Path $dir 'START.txt') -Encoding utf8 -Value "EonLociDB CLI ${version}, Windows x64. Unsigned. For MSI see WINDOWS.md. For ZIP, extract to a writable directory. Run .\portable-check.ps1 in PowerShell from that directory. Use synthetic data only. See P0_PREVIEW.md for limitations. Source build instructions and links in that document apply to the repository."
./scripts/notices.ps1 -Destination $dir
$manifest=Get-ChildItem $dir -Recurse -File | ForEach-Object { [pscustomobject]@{name=[IO.Path]::GetRelativePath($dir,$_.FullName);sha256=(Get-FileHash -LiteralPath $_.FullName).Hash} }
$manifest | ConvertTo-Json | Set-Content (Join-Path $dir 'manifest.json')
$zip=Join-Path (Split-Path $dir) "EonLociDB-v${version}-windows-x86_64.zip"
Compress-Archive -Path (Join-Path $dir "*") -DestinationPath $zip -Force
Get-FileHash -LiteralPath $zip | Select-Object Path,Hash | Format-List
$extract="$dir-verify"
Expand-Archive -LiteralPath $zip -DestinationPath $extract
& (Join-Path $extract 'portable-check.ps1')
