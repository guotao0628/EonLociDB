# 参与贡献 · Contributing to EonLociDB

先搜索已有 Issues。缺陷请注明版本、平台、最小复现、预期与实际结果。只上传合成数据。涉及安全问题请使用[私密报告流程](SECURITY.md)。

Search existing issues. Include versions, platform, a minimal reproduction and expected and actual behavior. Share synthetic data only. Use the [private reporting process](SECURITY.md) for security concerns.

## 单机与集群开发规约 · Deployment modes

遵守[分布式架构规约](ARCHITECTURE.md#分布式架构规约)。修改存储、目录、事务、查询、传输或 SDK 时，在变更说明中列出单机行为、分片与故障影响、兼容边界和对应测试。涉及持久格式时附迁移及恢复验证。尚无集群实现时记录待验证项，保留本地回归测试。

Distributed deployment is a required long-term goal. Keep standalone operation independent of external services. Document compatibility, failure behavior and test evidence for affected interfaces. Track pending cluster tests separately.

## 前端开发规约 · Frontend policy

[EonLoci Studio](docs/STUDIO.md) 桌面端使用 Rust + GPUI，地图引擎为 EonLoci Maps。桌面变更需运行格式、静态检查、交互测试和构建。Web 界面及中间件 Web 控制台使用严格模式 TypeScript，提交前完成类型检查、测试和构建。在 PR 中记录实际命令与结果。仅修改数据库时无需安装桌面或 Web 工具链。

Build EonLoci Studio in Rust with GPUI and use EonLoci Maps for map rendering. Run formatting, lint, interaction tests and a desktop build for desktop changes. Use strict TypeScript for web interfaces and web consoles. Record the relevant checks, tests and build results in the PR. Database-only work does not require desktop or web dependencies.

## 提交前 · Before opening a pull request

1. 从 main 创建分支，一次处理一个问题。Branch from main and keep the change focused.
2. 变更查询行为时附带边界、缺测、版本和恢复测试。Cover boundaries, missing values, version pinning and recovery when changing query behavior.
3. 在仓库根目录运行检查，并在 PR 中附上结果和已知限制。Run the checks below from the repository root. Include results and limitations in the PR.

~~~sh
cargo test --workspace --locked
cargo run --locked -p eonloci-cli -- example
~~~

遵守[行为准则](CODE_OF_CONDUCT.md)，保留许可和第三方声明。Follow the code of conduct and preserve applicable licenses and notices.

## 独立客户端与 SDK / Client boundary

本仓库维护数据库、CLI、SDK 和中间件。桌面源码、安装脚本及工作台测试在 [EonLoci Studio](https://github.com/guotao0628/EonLoci-Studio)。两仓使用独立版本、锁文件和 vX.Y.Z 标签，共用一个中英文官网。自研代码采用 Apache-2.0。变更公共契约时先验证旧库、旧回执和权限边界，再按[联合验收](docs/STUDIO.md)核对两个仓库的精确提交。数据库是样例权威来源，变更时同步 Studio 副本并复查许可与摘要。文档区分可用功能和规划。禁止提交本机配置、用户数据、密钥、未核实的兼容与性能承诺。

Run database checks independently. Test SDK changes with the matching client before release. Keep generated binaries and credentials out of Git. Publish only tested stable assets with checksums.
