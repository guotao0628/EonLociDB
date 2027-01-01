# Windows x64 · EonLociDB CLI

本版本提供当前用户 MSI 和便携 ZIP 两种构建方式。两者均未签名，只在可信的单用户环境中使用可重建数据。先核对来源和 SHA-256，再打开文件。校验和用于检查文件完整性，无法证明发布者身份。

The unsigned per-user MSI and portable ZIP carry the same CLI. Verify the source and compare the SHA-256 digest with the accompanying checksums before use. Use only reproducible data in a trusted single-user environment.

## 安装与验证 / Install and verify

在下载目录运行以下命令，核对摘要后双击 MSI，按中文向导操作。开始菜单中的 EonLociDB 打开安装目录。安装不会设置 PATH、启动服务或创建数据库。

Compare the hashes in the download directory, then double-click the MSI. The Chinese wizard installs for the current user. The Start menu shortcut opens the installation directory. No PATH changes, service or database setup are required.

~~~powershell
Get-FileHash .\EonLociDB-v0.3.0-windows-x86_64.msi
Get-Content .\EonLociDB-v0.3.0-windows-x86_64-SHA256SUMS.txt
~~~

安装后在 PowerShell 中运行以下示例。使用 ZIP 时，将第一行改为解压目录。每次运行都会创建独立样例库，预期查询返回 B、C 两站。

Run in PowerShell after installation. For ZIP, set $app to the extracted folder. Each run creates a separate sample database and returns stations B and C.

~~~powershell
$app = Join-Path $env:LOCALAPPDATA 'Programs\EonLociDB'
$cli = Join-Path $app 'eonloci-cli.exe'
& $cli --version
$db = Join-Path $env:LOCALAPPDATA "EonLociDB-Data\demo-$([guid]::NewGuid())"
& $cli --db $db init
$batch = & $cli --db $db import "$app\fixtures\rain" | ConvertFrom-Json
& $cli --db $db publish $batch.version_id
& $cli --db $db query "$app\fixtures\rain\query.json"
~~~

## 维护 / Maintenance

停止使用 CLI，在 Windows 已安装的应用中卸载，或重新打开 MSI 修复安装。数据库和备份请保存在程序目录之外。升级前用旧版本备份，在新目录恢复并核验。保留旧程序和旧库，勿用旧版本打开新版工作库。详见 SESSION.md。

Close the CLI, then uninstall from Windows installed apps or reopen the MSI for repair. Store databases and backups outside the installation folder. Back up with the old CLI and verify a restore in a new directory before switching. Keep the original CLI and database for rollback. See SESSION.md.

## 从源码打包 / Build from source

在 Windows x64 仓库根目录使用 PowerShell 7.2 或更高版本，准备好项目工具链和 WiX Toolset 3.14.1。最后一步仅在没有已有安装的专用测试账户运行，会实际安装、修复、卸载并检查外部样例库。

Use PowerShell 7.2+ in the repository root on Windows x64 with the project toolchain and WiX Toolset 3.14.1. Run the last command only on a clean test account. It installs, repairs and removes the package and checks the external sample database.

~~~powershell
cargo fetch --locked
& { Push-Location; try { ./scripts/preview.ps1 } finally { Pop-Location } }
./scripts/msi.ps1 -WixBin "$env:WIX\bin"
./scripts/msi-check.ps1 -Package ./target/EonLociDB-v0.3.0-windows-x86_64.msi
~~~
