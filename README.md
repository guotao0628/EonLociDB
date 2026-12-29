# EonLociDB · 时空智能体数据库

[项目官网](https://guotao0628.github.io/EonLociDB-website/) · [官网源码](https://github.com/guotao0628/EonLociDB-website) · [架构与开放计划](ARCHITECTURE.md)

**开发预览，尚未发布。** 本仓库为数据库产品工作区。当前仅有离线查询基准及其测试。官网、安装程序和生产数据库均不在该示例中。

EonLociDB is a spatiotemporal database project for AI agents. This pre-release workspace contains a deterministic reference query only. It does not connect to a database or provide a production server.

## 运行首个基准

安装支持 Rust 2024 的稳定工具链。从本仓库根目录执行以下命令，无须外部数据或服务。

```sh
cargo test --workspace --locked --offline
cargo run --locked --offline -p eonloci-cli -- example
```

在模拟流域内查找 16:00 这一个小时累计降雨量严格超过 30 mm 的站点。A、B、C 采用官网示例值 29、46、32。另加区外站、阈值相等站、缺失值和其他时间的对照记录。坐标仅为本地测试平面，时间为同一模拟日的整点，区域含边界。

```text
B 16:00 46 mm
C 16:00 32 mm
```

## 开源计划

自研代码采用 [Apache-2.0](LICENSE)。当前仓库保持私有，产品可安装、测试可复现、第三方许可核查完成后，再单独决定公开时间。请勿提交真实观测位置、访问密钥、客户数据或未经许可的第三方资产。
