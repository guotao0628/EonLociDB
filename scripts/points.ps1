# Generate on one host, recover on another with the same release.
param([Parameter(Mandatory)][string]$Cli,[Parameter(Mandatory)][string]$Folder,[switch]$Restore)
$ErrorActionPreference='Stop'
$exe=(Resolve-Path -LiteralPath $Cli).Path
$vault=Join-Path $Folder 'vault'
$evidence=Join-Path $Folder 'point.json'
$series=Join-Path $Folder 'series.json'
function Invoke-EonPoint([string[]]$Arguments) {
    $out=& $exe --db $db @Arguments
    if ($LASTEXITCODE) {throw "Point test failed at $($Arguments[0])"}
    $out | ConvertFrom-Json
}
if (!$Restore) {
    $db=Join-Path $env:RUNNER_TEMP ("source-"+[guid]::NewGuid())
    $null=Invoke-EonPoint @('init')
    $batch=Invoke-EonPoint @('import','fixtures/rain')
    $null=Invoke-EonPoint @('publish',$batch.version_id)
    $rain=Invoke-EonPoint @('query','fixtures/rain/query.json')
    $null=Invoke-EonPoint @('series','append','fixtures/series/rows.jsonl')
    foreach ($name in 'first','last') {
        $null=Invoke-EonPoint @('series','grid',$name,"fixtures/series/$name.json")
    }
    $result=& $exe --db $db series query fixtures/series/query.json
    if ($LASTEXITCODE) {throw 'Series query failed'}
    $point=Invoke-EonPoint @('series','checkpoint',$vault)
    $result | Set-Content $series
    @{stamp=$point.point.Substring(0,20);id=$rain.receipt_id;digest=$rain.digest;version=$batch.version_id} | ConvertTo-Json | Set-Content $evidence
    $null=Invoke-EonPoint @('series','append','fixtures/series/rows.jsonl')
    $next=Invoke-EonPoint @('series','checkpoint',$vault)
    if ($next.bytes -ge $point.bytes) {throw 'Expected incremental checkpoint'}
    Copy-Item $PSCommandPath -Destination $Folder
} else {
    $point=Get-Content $evidence -Raw | ConvertFrom-Json
    $db=$vault
    $dest=Join-Path $env:RUNNER_TEMP ("recovered-"+[guid]::NewGuid())
    $timer=[Diagnostics.Stopwatch]::StartNew()
    $null=Invoke-EonPoint @('series','recover',$dest,$point.stamp)
    $timer.Stop()
    $db=$dest
    $page=Invoke-EonPoint @('verify',$point.id)
    $info=Invoke-EonPoint @('series','info')
    $grid=Invoke-EonPoint @('series','compare','first','last','0')
    $replay=Invoke-EonPoint @('series','verify',$series)
    $meta=Invoke-EonPoint @('describe',$point.version)
    if (!$meta -or !$page.verified -or $page.digest -ne $point.digest -or $info.rows -ne 6 -or $replay.matched -ne 3 -or ($grid.values -join ',') -ne 'False,True,,True') {throw 'Cross-host recovery mismatch'}
    Write-Output "PASS checkpoint restore $($timer.ElapsedMilliseconds) ms"
}
