# EonLoci Studio 与本地 SDK

[EonLoci Studio 源码](https://github.com/guotao0628/EonLoci-Studio) · [操作手册](https://github.com/guotao0628/EonLoci-Studio/blob/v0.1.3/docs/STUDIO.md) · [统一官网](https://guotao0628.github.io/EonLociDB-website/)

EonLociDB v0.3.4 在 sdk 提供 eonloci-sdk。EonLoci Studio v0.1.3 独立维护 GPUI 窗口、连接配置、查询标签和表格。客户端通过 SDK 使用本地会话、回执、备份及 EonLoci Maps。数据库源码和 CLI 可单独构建，不需要桌面工具链。

本地会话仅面向可信单用户。Db::local 创建或打开库并持有独占锁，释放实例后其他客户端才能访问。SDK 不提供网络认证。交互排序最多 10,000 行，保持相同版本和排序的回执可用 CLI 复核。恢复旧版本请用升级前备份。

## 联合验收

在同一父目录下按以下名称检出两仓。在 Windows x64 使用 Rust stable、MSVC 和 PowerShell 7。

~~~powershell
git clone --branch v0.3.4 https://github.com/guotao0628/EonLociDB.git database
git clone --branch v0.1.3 https://github.com/guotao0628/EonLoci-Studio.git "EonLoci Studio"
cargo fetch --locked --manifest-path database/Cargo.toml
Set-Location "EonLoci Studio"
cargo fetch --locked --target x86_64-pc-windows-msvc
./scripts/joint.ps1 -WorkspaceCheck
~~~

Studio pins the sibling database SDK. Test both lockfiles and fixture hashes, replay Studio receipts in the CLI and compare ordered pages and JSONL digests. The optional workspace check needs an interactive Windows session. Releases and issue trackers are independent.
