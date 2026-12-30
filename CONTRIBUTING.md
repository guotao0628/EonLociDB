# 参与贡献 · Contributing to EonLociDB

先搜索已有 Issues。缺陷请注明版本、平台、最小复现、预期与实际结果。只上传合成数据。涉及安全问题请使用[私密报告流程](SECURITY.md)。

Search existing issues. Include versions, platform, a minimal reproduction and expected and actual behavior. Share synthetic data only. Use the [private reporting process](SECURITY.md) for security concerns.

## 前端开发规约 · Frontend policy

EonLociDB 及配套中间件新增的 Web 界面、管理控制台和 EonLoci Studio 桌面界面统一使用 **TypeScript（TS）**。界面组件、状态管理、接口调用和前端测试使用 TypeScript，启用严格类型检查。框架和桌面容器按后续需求选定。数据库内核、CLI、后台服务及原生宿主保持各自的技术路线。

前端变更须在提交前通过类型检查、前端测试和构建，并在 PR 中附上实际命令与结果。无前端变更时沿用下方数据库检查。具体边界见[技术路线](docs/TECHNICAL_ROADMAP.md)。

Use **TypeScript** with strict type checking for new web, admin and desktop interfaces across EonLociDB and its middleware. This covers UI components, state, client API calls and frontend tests. Document the type check, test and build results in the PR. Framework and desktop host choices remain open. Database, CLI and backend development retain their existing toolchains.

## 提交前 · Before opening a pull request

1. 从 main 创建分支，一次处理一个问题。Branch from main and keep the change focused.
2. 变更查询行为时附带边界、缺测、版本和恢复测试。Cover boundaries, missing values, version pinning and recovery when changing query behavior.
3. 在仓库根目录运行检查，并在 PR 中附上结果和已知限制。Run the checks below from the repository root. Include results and limitations in the PR.

~~~sh
cargo test --workspace --locked
cargo run --locked -p eonloci-cli -- example
~~~

遵守[行为准则](CODE_OF_CONDUCT.md)，保留许可和第三方声明。Follow the code of conduct and preserve applicable licenses and notices.
