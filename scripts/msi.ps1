# Build a per-user Windows x64 MSI from the tested portable ZIP.
param([string]$WixBin, [string]$Zip)
$ErrorActionPreference='Stop'
$root=Split-Path $PSScriptRoot
if (!$IsWindows -or ![Environment]::Is64BitOperatingSystem) { throw 'Windows x64 required' }
if (!$WixBin) {
    $tools=@($env:WIX_BIN, "$env:WIX\bin", "$env:LOCALAPPDATA\tauri\WixTools314", "$env:LOCALAPPDATA\tauri\WixTools-3.14.1")
    $WixBin=$tools | Where-Object { $_ -and (Test-Path -LiteralPath (Join-Path $_ 'candle.exe')) } | Select-Object -First 1
}
if (!$WixBin) { throw 'Supply -WixBin with WiX 3.14.1 binaries' }
$WixBin=(Resolve-Path -LiteralPath $WixBin).Path
foreach ($name in 'candle.exe','light.exe','WixUIExtension.dll') {
    if ((Get-Item -LiteralPath (Join-Path $WixBin $name)).VersionInfo.FileVersion -notlike '3.14.1.*') { throw "Expected WiX 3.14.1 for $name" }
}
if ($Zip) { $Zip=(Resolve-Path -LiteralPath $Zip).Path }
Push-Location $root
try {
    $version=& "$PSScriptRoot/version.ps1"
    if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Use a numeric version' }
    $base="EonLociDB-v$version-windows-x86_64"
    if (!$Zip) { $Zip=(Resolve-Path "target/$base.zip").Path }
    if ([IO.Path]::GetFileName($Zip) -cne "$base.zip") { throw 'Wrong ZIP version' }
    $stage=(New-Item -ItemType Directory -Path "target/msi-$([guid]::NewGuid())").FullName
    $files=Join-Path $stage 'payload'
    Expand-Archive -LiteralPath $Zip -DestinationPath $files
    $manifest=Get-Content -LiteralPath "$files/manifest.json" -Raw | ConvertFrom-Json
    $payload=@(Get-ChildItem $files -File -Recurse -Force)
    if ($payload.Count -ne $manifest.Count+1) { throw 'Unexpected file count' }
    foreach ($item in $manifest) {
        if ($item.name -match '(^[\\/]|:|\.\.)' -or (Get-FileHash -LiteralPath (Join-Path $files $item.name)).Hash -ne $item.sha256) { throw 'Invalid manifest entry' }
    }
    if ((Get-FileHash "$root/LICENSE").Hash -ne (Get-FileHash "$files/LICENSE").Hash) { throw 'License mismatch' }
    if ((Get-FileHash "$root/target/release/eonloci-cli.exe").Hash -ne (Get-FileHash "$files/eonloci-cli.exe").Hash) { throw 'Executable mismatch' }
    if ((& "$files/eonloci-cli.exe" --version) -cne "EonLociDB $version") { throw 'Unexpected CLI version' }

    function Get-EonMsiKey([string]$Name) {
        $bytes=[Text.Encoding]::UTF8.GetBytes('EonLociDB-x64/'+$Name.ToLowerInvariant())
        [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes)).Substring(0,32)
    }
    function Format-EonXml([string]$Value) { [Security.SecurityElement]::Escape($Value) }
    function Get-EonMsiDirectory([string]$Directory) {
        $xml=[Text.StringBuilder]::new()
        foreach ($entry in (Get-ChildItem -LiteralPath $Directory -Force | Sort-Object Name)) {
            $relative=[IO.Path]::GetRelativePath($files,$entry.FullName)
            $key=Get-EonMsiKey $relative
            $name=Format-EonXml $entry.Name
            if ($entry.PSIsContainer) {
                $inner=Get-EonMsiDirectory $entry.FullName
                [void]$cleanup.Append(('<RemoveFolder Id="R{0}" Directory="D{0}" On="uninstall"/>' -f $key))
                [void]$xml.Append(('<Directory Id="D{0}" Name="{1}">{2}</Directory>' -f $key,$name,$inner))
                continue
            }
            $id=([guid]::ParseExact($key,'N')).ToString('B')
            $source=Format-EonXml $entry.FullName
            [void]$xml.Append(@"
<Component Id="C$key" Guid="$id" Win64="yes">
  <File Id="F$key" Name="$name" Source="$source" />
  <RegistryValue Root="HKCU" Key="Software\EonLociDB\Installer" Name="$key" Type="integer" Value="1" KeyPath="yes" />
</Component>
"@)
            [void]$refs.Append(('<ComponentRef Id="C{0}"/>' -f $key))
        }
        $xml.ToString()
    }
    $refs=[Text.StringBuilder]::new()
    $cleanup=[Text.StringBuilder]::new()
    $directories=Get-EonMsiDirectory $files
    $lic=(Get-Content "$files/LICENSE" -Raw).Replace('\','\\').Replace('{','\{').Replace('}','\}').Replace("`r",'').Replace("`n","\par`n")
    [IO.File]::WriteAllText("$stage/license.rtf",'{\rtf1\ansi\deff0{\fonttbl{\f0 Consolas;}}\f0\fs17 '+$lic+'}',[Text.Encoding]::ASCII)
    $rtf=Format-EonXml "$stage/license.rtf"
    $product=([guid]::ParseExact((Get-EonMsiKey "product-$version"),'N')).ToString('B')
    $source=@"
<?xml version="1.0" encoding="UTF-8"?>
<Wix xmlns="http://schemas.microsoft.com/wix/2006/wi">
<Product Id="$product" Name="EonLociDB" Version="$version" Manufacturer="EonLociDB" Language="2052" Codepage="936" UpgradeCode="{16AF4C22-4699-4763-9F80-E74F0180C3A3}">
  <Package InstallerVersion="500" Platform="x64" Compressed="yes" InstallScope="perUser" InstallPrivileges="limited" SummaryCodepage="936"/>
  <MajorUpgrade DowngradeErrorMessage="已安装更高版本的 EonLociDB。" Schedule="afterInstallInitialize"/>
  <MediaTemplate EmbedCab="yes"/>
  <Property Id="ARPURLINFOABOUT" Value="https://github.com/guotao0628/EonLociDB"/>
  <Directory Id="TARGETDIR" Name="SourceDir">
    <Directory Id="LocalAppDataFolder">
      <Directory Id="ProgramsDir" Name="Programs">
        <Directory Id="INSTALLFOLDER" Name="EonLociDB">$directories</Directory>
      </Directory>
    </Directory>
    <Directory Id="ProgramMenuFolder">
      <Component Id="OpenFolder" Guid="{DAA335E9-99CF-48B2-91C6-DCEB91E9B936}" Win64="yes">
        $cleanup
        <RemoveFolder Id="RemoveEmptyPrograms" Directory="ProgramsDir" On="uninstall"/>
        <RemoveFolder Id="RemoveInstall" Directory="INSTALLFOLDER" On="uninstall"/>
        <Shortcut Id="OpenInstall" Name="EonLociDB" Target="[INSTALLFOLDER]" Description="打开 EonLociDB 命令行工具和示例目录"/>
        <RegistryValue Root="HKCU" Key="Software\EonLociDB\Installer" Name="Version" Type="string" Value="$version" KeyPath="yes"/>
      </Component>
    </Directory>
  </Directory>
  <Feature Id="Complete" Title="EonLociDB" Level="1">
    $refs
    <ComponentRef Id="OpenFolder"/>
  </Feature>
  <UIRef Id="WixUI_Minimal"/>
  <WixVariable Id="WixUILicenseRtf" Value="$rtf"/>
</Product>
</Wix>
"@
    Set-Content "$stage/setup.wxs" -Value $source -Encoding utf8
    & "$WixBin/candle.exe" -nologo -arch x64 -out "$stage/setup.wixobj" "$stage/setup.wxs"
    if ($LASTEXITCODE) { throw 'MSI compilation failed' }
    # ICE91 describes per-user-only files. This package supports only that scope.
    & "$WixBin/light.exe" -sice:ICE91 -nologo -spdb -ext "$WixBin/WixUIExtension.dll" -cultures:zh-cn -out "$stage/$base.msi" "$stage/setup.wixobj"
    if ($LASTEXITCODE) { throw 'MSI linking failed' }
    Copy-Item -LiteralPath "$stage/$base.msi" -Destination "target/$base.msi" -Force
    $sums=foreach ($ext in 'msi','zip') {
        $file=Get-FileHash "target/$base.$ext"
        "$($file.Hash.ToLowerInvariant())  $base.$ext"
    }
    Set-Content -LiteralPath "target/$base-SHA256SUMS.txt" -Value $sums -Encoding ascii
    $sums
} finally { Pop-Location }
