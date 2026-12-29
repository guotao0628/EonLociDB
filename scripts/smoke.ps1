param([string]$OutputDirectory,[switch]$Release)
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
if (!$OutputDirectory) { $OutputDirectory = Join-Path 'target' ('acceptance-' + [guid]::NewGuid()) }
if (Test-Path -LiteralPath $OutputDirectory) { throw "Use a new output directory" }
$buildFlags = @()
$profile = 'debug'
if ($Release) { $buildFlags += '--release'; $profile = 'release' }
cargo build -p eonloci-cli --locked --offline @buildFlags
if ($LASTEXITCODE) { throw 'build failed' }
$target = (cargo metadata --format-version 1 --no-deps --locked --offline | ConvertFrom-Json).target_directory
$exe = Join-Path $target "$profile/eonloci-cli"
if ($IsWindows) { $exe += '.exe' }
$dir = (New-Item -ItemType Directory -Path $OutputDirectory).FullName
$db = Join-Path $dir 'live'
$backup = Join-Path $dir 'backup'
$restored = Join-Path $dir 'restored'
function Invoke-EonCommand([string]$Database, [string[]]$Arguments) {
    $line = & $exe --db $Database @Arguments
    if ($LASTEXITCODE) { throw "Command failed $($Arguments[0])" }
    $line | Add-Content -LiteralPath (Join-Path $dir 'evidence.jsonl') -Encoding utf8
    return $line | ConvertFrom-Json
}
$null = Invoke-EonCommand $db @('init')
$null = Invoke-EonCommand $db @('migrate')
$null = Invoke-EonCommand $db @('import','fixtures/rain','--dry-run')
$import = Invoke-EonCommand $db @('import','fixtures/rain')
$null = Invoke-EonCommand $db @('publish',$import.version_id)
$null = Invoke-EonCommand $db @('catalog')
$query = 'fixtures/rain/query.json'
$result = Invoke-EonCommand $db @('query',$query)
if (($result.rows.station_id -join ',') -ne 'B,C' -or $result.missing_in_scope -ne 1) { throw 'Wrong stations' }
$null = Invoke-EonCommand $db @('map',$query,(Join-Path $dir 'rain.png'))
$null = Invoke-EonCommand $db @('geojson',$query,(Join-Path $dir 'rain.geojson'))
$null = Invoke-EonCommand $db @('backup',$backup)
$null = Invoke-EonCommand $backup @('restore',$restored)
$verified = Invoke-EonCommand $restored @('verify',$result.receipt_id)
if (!$verified.verified -or $verified.digest -ne $result.digest) { throw 'Replay failed' }
$metadata = cargo metadata --offline --locked --format-version 1 | ConvertFrom-Json
if ($LASTEXITCODE) { throw 'Prepare the full dependency cache using cargo fetch --locked' }
$metadata.packages | Sort-Object name,version | Select-Object name,version,license,source,repository | ConvertTo-Json | Set-Content (Join-Path $dir 'components.json') -Encoding utf8
$files = Get-ChildItem $backup -File | Sort-Object Name | ForEach-Object { [pscustomobject]@{file=$_.Name;sha256=(Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash} }
$files | ConvertTo-Json | Set-Content (Join-Path $dir 'backup-manifest.json') -Encoding utf8
Write-Output $dir
