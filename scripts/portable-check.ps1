# Run from the root of an extracted Windows x64 bundle. No Cargo or network needed.
$ErrorActionPreference='Stop'
Set-Location $PSScriptRoot
$exe=Join-Path $PSScriptRoot 'eonloci-cli.exe'
foreach ($item in (Get-Content -Raw .\manifest.json | ConvertFrom-Json)) {
    if ((Get-FileHash -LiteralPath $item.name -Algorithm SHA256).Hash -ne $item.sha256) { throw "Checksum mismatch $($item.name)" }
}
$run = Join-Path $PSScriptRoot ("run-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $run | Out-Null
$db = Join-Path $run 'database'
function Invoke-Preview([string[]]$Arguments) {
    $response = & $exe --db $db @Arguments
    if ($LASTEXITCODE) { throw "Failed $($Arguments[0])" }
    $response | Add-Content (Join-Path $run 'log.jsonl') -Encoding utf8
    return ($response | ConvertFrom-Json)
}
$null = Invoke-Preview @('init')
$stage = Invoke-Preview @('import','fixtures/rain')
$null = Invoke-Preview @('publish',$stage.version_id)
$catalog = Invoke-Preview @('catalog')
if ($catalog.version_id -ne $stage.version_id -or $catalog.observations -ne 7) { throw 'Catalog mismatch' }
$pixel=Invoke-Preview @('sample',$stage.version_id,'110.025','30.075')
if ($pixel.value -ne 0 -or $pixel.nodata) { throw 'Raster mismatch' }
$query = 'fixtures/rain/query.json'
$page = Invoke-Preview @('query',$query)
if (($page.rows.station_id -join ',') -ne 'B,C' -or ($page.rows.rain_mm -join ',') -ne '46,32' -or $page.missing_in_scope -ne 1) { throw 'Result mismatch' }
$null = Invoke-Preview @('map',$query,(Join-Path $run 'rain.png'))
$copy = Join-Path $run 'backup'
$null = Invoke-Preview @('backup',$copy)
$db = $copy
$dest = Join-Path $run 'restored'
$health = Invoke-Preview @('doctor','--deep')
if ($health.receipt_inventory -ne 'verified') { throw 'Missing backup inventory' }
$restored = Invoke-Preview @('restore',$dest)
if (!$restored.verified) { throw 'Incomplete restoration' }
$db = $dest
$v = Invoke-Preview @('verify',$page.receipt_id)
if (!$v.verified -or $v.digest -ne $page.digest) { throw 'Recovery mismatch' }
Write-Output "PASS $run"
