param([Parameter(Mandatory)][string]$Previous,[Parameter(Mandatory)][string]$Candidate,[switch]$TenMillion)
$ErrorActionPreference='Stop'
Set-Location (Join-Path $PSScriptRoot '..')
$work=(New-Item -ItemType Directory -Path ('target/capacity-'+[guid]::NewGuid())).FullName
$inputDir=Join-Path $work 'input'
Copy-Item fixtures/rain $inputDir -Recurse
$csv=Join-Path $inputDir 'observations.csv'
$header=Get-Content $csv -First 1
$enc=[Text.UTF8Encoding]::new($false)
function Write-Observations([int]$Count) {
    $f=[IO.StreamWriter]::new($csv,$false,$enc,1048576)
    try{
        $f.WriteLine($header)
        for ($i=0;$i -lt $Count;$i++) {
            $f.WriteLine("$i,B,2026-01-01T16:00:00Z,3600,41,mm,valid,$i")
        }
    } finally {$f.Dispose()}
}
function Invoke-LocalCli([string]$Bin,[string]$Db,[string[]]$Command) {
    $out=& $Bin --db $Db @Command
    if ($LASTEXITCODE) {throw "CLI failure $Command"}
    return $out|ConvertFrom-Json
}
$dataset=(Get-Content (Join-Path $inputDir 'manifest.json') -Raw|ConvertFrom-Json).dataset_id
Write-Observations 1000000
foreach ($exe in $Previous,$Candidate) {
    $version=& $exe --version
    $db=Join-Path $work ([guid]::NewGuid().ToString())
    $null=Invoke-LocalCli $exe $db @('init')
    $timer=[Diagnostics.Stopwatch]::StartNew()
    $stage=Invoke-LocalCli $exe $db @('import',$inputDir)
    $publish=Invoke-LocalCli $exe $db @('publish',$stage.version_id)
    $timer.Stop()
    $null=Invoke-LocalCli $exe $db @('revoke',$dataset)
    $out=Join-Path $work 'grant.json'
    $params=@{FilePath=(Resolve-Path $exe).Path;ArgumentList=@('--db',('"'+$db+'"'),'grant',$dataset);PassThru=$true;RedirectStandardOutput=$out}
    if($IsWindows){$params.WindowStyle='Hidden'}
    $p=Start-Process @params
    $peak=0
    while(!$p.WaitForExit(2)){
        $p.Refresh()
        $peak=[math]::Max([long]$peak,[long]$p.PeakWorkingSet64)
    }
    $p.WaitForExit()
    if($p.ExitCode -or !$peak){throw 'Missing memory sample'}
    $update=Get-Content $out -Raw|ConvertFrom-Json
    $null=Invoke-LocalCli $exe $db @('doctor')
    $row=[ordered]@{version=$version;rows=1000000;rows_sec=[math]::Round(1e6/$timer.Elapsed.TotalSeconds);peak_bytes=$peak;wal_bytes=$update.wal_bytes;encoded_pages=$update.encoded_pages;dirty_pages=$update.dirty_pages;data_bytes=$update.data_bytes_written}
    $row|ConvertTo-Json -Compress|Tee-Object -FilePath (Join-Path $work 'result.jsonl') -Append
}
if($TenMillion){
    Write-Observations 10000000
    $before=Invoke-LocalCli $Candidate $db @('doctor')
    $stderr=Join-Path $work 'limit.txt'
    & $Candidate --db $db import $inputDir 2> $stderr
    if($LASTEXITCODE -ne 2 -or !(Select-String -Path $stderr -Pattern 'INPUT_TOO_LARGE')){throw 'Expected capacity rejection'}
    $after=Invoke-LocalCli $Candidate $db @('doctor')
    if($before.generation -ne $after.generation){throw 'Rejected batch changed database'}
    Write-Output "PASS 10000000 rows, $((Get-Item $csv).Length) bytes, INPUT_TOO_LARGE, generation $($after.generation)"
}
Write-Output $work
