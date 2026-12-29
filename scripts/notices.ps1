param([Parameter(Mandatory)][string]$Destination)
$ErrorActionPreference='Stop'
$meta=cargo metadata --locked --offline --format-version 1 | ConvertFrom-Json
if ($LASTEXITCODE) { throw 'metadata failed' }
$graph=cargo tree --locked --offline -p eonloci-cli --edges normal,build --prefix none --format '{p}'
if ($LASTEXITCODE) { throw 'dependency graph failed' }
$ids=@($graph | ForEach-Object { ($_ -split ' ')[0..1] -join ' ' } | Sort-Object -Unique)
$used=@($meta.packages | Where-Object { $ids -contains "$($_.name) v$($_.version)" } | Sort-Object name,version)
if ($used.Count -ne $ids.Count) { throw 'unresolved dependency' }
$used | Select-Object name,version,license,source,repository | ConvertTo-Json | Set-Content (Join-Path $Destination 'components.json') -Encoding utf8
$dir=Join-Path $Destination 'licenses'
New-Item -ItemType Directory -Path $dir | Out-Null
foreach ($p in $used) {
    if (!$p.source) { if ($p.license -ne 'Apache-2.0') { throw $p.name }; continue }
    $src=Split-Path $p.manifest_path
    $texts=@(Get-ChildItem -LiteralPath $src -File | Where-Object Name -Match '^(LICENSE|NOTICE|COPYING|UNLICENSE|COPYRIGHT)')
    if (!$texts.Count) { $texts=@(Get-Item -LiteralPath (Join-Path 'third-party' ($p.name + '.txt'))) }
    $folder=Join-Path $dir ($p.name+'-'+$p.version)
    New-Item -ItemType Directory -Path $folder | Out-Null
    foreach ($t in $texts) { if (!$t.Length) { throw $t.Name }; Copy-Item -LiteralPath $t.FullName -Destination $folder }
}
