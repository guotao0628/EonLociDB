function Test-VersionStep([string]$From,[string]$To) {
    $pattern='^v?(?<base>(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*))(?:-(?<phase>alpha|beta|rc)\.(?<number>[1-9]\d*))?$'
    if ($From -cnotmatch $pattern) { return $false }
    $old=$Matches
    if ($To -cnotmatch $pattern) { return $false }
    $new=$Matches
    if ($old.base -ne $new.base) {
        if ($old.phase -or ($new.phase -and ($new.phase -ne 'alpha' -or $new.number -ne '1'))) { return $false }
        $v=[version]$old.base
        return $new.base -in @("$($v.Major).$($v.Minor).$($v.Build+1)","$($v.Major).$($v.Minor+1).0","$($v.Major+1).0.0")
    }
    if (!$old.phase) { return $false }
    if ($old.phase -eq $new.phase) { return ([int]$new.number -eq ([int]$old.number+1)) }
    if ($old.phase -eq 'rc') { return !$new.phase }
    $next=@{alpha='beta';beta='rc'}
    return ($new.phase -eq $next[$old.phase] -and $new.number -eq '1')
}
