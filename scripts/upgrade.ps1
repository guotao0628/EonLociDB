param([Parameter(Mandatory)][string]$Previous,[Parameter(Mandatory)][string]$Candidate)
$ErrorActionPreference='Stop'
Set-Location (Join-Path $PSScriptRoot '..')
$work=Join-Path 'target' ('upgrade-'+[guid]::NewGuid())
New-Item -ItemType Directory -Path $work | Out-Null
function Invoke-DatabaseCheck([string]$Exe,[string]$Directory,[string[]]$Arguments) {
    $response=& $Exe --db (Join-Path $work $Directory) @Arguments
    if ($LASTEXITCODE) { throw "$Directory $Arguments" }
    return $response | ConvertFrom-Json
}
$query='fixtures/rain/query.json'
$null=Invoke-DatabaseCheck $Previous old @('init')
$s=Invoke-DatabaseCheck $Previous old @('import','fixtures/rain')
$null=Invoke-DatabaseCheck $Previous old @('publish',$s.version_id)
$first=Invoke-DatabaseCheck $Previous old @('query',$query)
if (($first.rows.station_id -join ',') -ne 'B,C' -or !$first.receipt_id) { throw 'baseline' }
$null=Invoke-DatabaseCheck $Previous old @('backup',(Join-Path $work 'before'))
if (!(Test-Path (Join-Path $work 'before/backup.json'))) {
$legacy=Invoke-DatabaseCheck $Candidate before @('restore',(Join-Path $work 'legacy'),'--legacy')
if ($legacy.verified -or $legacy.scope -ne 'legacy_files_only') { throw 'legacy scope' }
$null=Invoke-DatabaseCheck $Candidate legacy @('doctor','--deep')
$replay=Invoke-DatabaseCheck $Candidate legacy @('verify',$first.receipt_id)
if (!$replay.verified) { throw 'legacy replay' }
}
$null=Invoke-DatabaseCheck $Candidate old @('migrate')
$null=Invoke-DatabaseCheck $Candidate old @('reindex',$s.version_id)
$second=Invoke-DatabaseCheck $Candidate old @('query',$query)
if ($second.digest -ne $first.digest -or !$second.receipt_id) { throw 'changed results' }
$null=Invoke-DatabaseCheck $Candidate old @('backup',(Join-Path $work 'after'))
$null=Invoke-DatabaseCheck $Candidate after @('restore',(Join-Path $work 'recovered'))
$null=Invoke-DatabaseCheck $Previous before @('restore',(Join-Path $work 'rollback'))
foreach ($name in 'old','recovered','rollback') {
    $exe=if ($name -eq 'rollback') {$Previous} else {$Candidate}
    $null=Invoke-DatabaseCheck $exe $name @('doctor')
    $ids=@($first.receipt_id)
    if ($name -ne 'rollback') { $ids+=$second.receipt_id }
    foreach ($id in $ids) {
        $result=Invoke-DatabaseCheck $exe $name @('verify',$id)
        if (!$result.verified -or $result.digest -ne $first.digest) { throw "Replay failed $name" }
    }
}
Write-Output "PASS upgrade restore rollback $($first.digest) $work"
