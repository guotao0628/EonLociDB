# EonLociDB · 面向智能体与地理应用的 Rust 原生时空数据库

按地点、时间、数据版本和访问权限查询观测与地理资产，让地图、计算任务和智能体回答都能追溯到同一批数据。

[中文官网](https://guotao0628.github.io/EonLociDB-website/) · [English site](https://guotao0628.github.io/EonLociDB-website/en/) · [官网源码](https://github.com/guotao0628/EonLociDB-website) · [开发路线图](ROADMAP.md) · [Apache-2.0](LICENSE)

**源码已公开，处于开发预览阶段。** 目前提供可离线运行的 Rust 查询示例及测试。持久化数据库、服务端和桌面端仍在规划中。

EonLociDB is a Rust spatiotemporal database project for agents and GIS applications. The public preview runs a deterministic query on synthetic observations in memory. Persistent storage, a server and a desktop client are planned.

EonLociDB 计划参考 PostgreSQL、PostGIS 和 pgvector 的源码，用 Rust 独立实现关系数据库内核、空间计算和向量检索。运行时无需安装这三个项目。

## 快速开始 · Quick start

安装支持 Rust 2024 的稳定工具链。克隆后可以离线运行。Use stable Rust with edition 2024 support. No external database or model key is required.

```sh
git clone https://github.com/guotao0628/EonLociDB.git
cd EonLociDB
cargo test --workspace --locked --offline
cargo run --locked --offline -p eonloci-cli -- example
```

在模拟流域内查找 16:00 这一个小时累计降雨量严格超过 30 mm 的站点。A、B、C 采用官网示例值 29、46、32。另加区外站、阈值相等站、缺失值和其他时间的对照记录。坐标仅为本地测试平面，时间为同一模拟日的整点，区域含边界。

```text
B 16:00 46 mm
C 16:00 32 mm
```

## 长期开源维护

EonLociDB 作为独立开源数据库长期维护。数据库可独立安装和使用，不要求 GeoAgent Studio 账号或商业授权。GeoAgent Studio 是独立应用产品，教育版免费，企业版收费。应用分版不改变数据库许可证。

自研代码采用 [Apache-2.0](LICENSE)。当前仓库保持私有，产品可安装、测试可复现、第三方许可核查完成后，再单独决定公开时间。请勿提交真实观测位置、访问密钥、客户数据或未经许可的第三方资产。At 16:00 only B and C exceed 30 mm inside the watershed. Tests cover missing values, the strict threshold, spatial boundaries and the observation hour.

## 开发路线图 · Roadmap

| 阶段 / Phase | 验收目标 | What to verify |
| --- | --- | --- |
| P0 · 单机内核 | CLI 建库、导入观测，重启后重现时空查询 | Persist observations and reproduce the query after restart |
| P1 · 智能体检索 | 并发快照、权限控制、向量排序，核对 CLI 与 MCP 结果 | Verify isolation, scoped vector search and CLI/MCP parity |
| P2 · 历史追溯 | 按当时边界回查历史记录，在 Studio 核对证据 | Replay historical boundaries and review evidence in Studio |

以上为计划目标，尚未确定发布日期。These are planned milestones without fixed release dates.

- [架构 / Architecture](ARCHITECTURE.md) · [技术路线 / Engine design](docs/TECHNICAL_ROADMAP.md) · [数据与接口 / Contracts](docs/DATA_AND_API.md)
- [任务清单 / Backlog](docs/BACKLOG.md) · [验收计划 / Delivery](docs/DELIVERY.md)
- [产品定位 / Scope](docs/POSITIONING.md) · [地图服务 / Maps](docs/MAP_SERVICE.md) · [中间件 / Middleware](docs/MIDDLEWARE_OPTIONS.md)

## 参与和许可 · Contributing and license

请在 [Issues](https://github.com/guotao0628/EonLociDB/issues) 提供模拟数据、复现命令和预期结果。请勿提交真实位置、密钥或客户数据。Use synthetic fixtures and include the command, expected output and actual result.

自研代码采用 [Apache-2.0](LICENSE)，详见 [NOTICE](NOTICE)。Original code is licensed under Apache-2.0. Third-party licenses and [brand guidelines](https://github.com/guotao0628/EonLociDB-website/blob/main/BRAND.md) apply separately.

## 维护者 · Maintainer

[郭涛 · Guo Tao](MAINTAINERS.md) · [guotao3s@163.com](mailto:guotao3s@163.com)
