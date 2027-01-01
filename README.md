# EonLociDB · 面向时空智能体的数据库 / A database for spatiotemporal agents

EonLociDB 是面向时空智能体的数据库。单机 CLI 支持导入观测、按时空范围查询、核验结果来源和恢复备份。

EonLociDB is a database for spatiotemporal agents. The local CLI imports observations, filters by place and time, verifies results and restores backups.

**v0.3.4 单机 CLI 源码 · Local CLI source**
[中文官网](https://guotao0628.github.io/EonLociDB-website/) · [English](https://guotao0628.github.io/EonLociDB-website/en/) · [Windows x64](https://github.com/guotao0628/EonLociDB/releases/latest) · [更新记录 / Changes](CHANGELOG.md) · [Apache-2.0](LICENSE) · [官网源码 / Website](https://github.com/guotao0628/EonLociDB-website)

限可信单用户环境和可重建数据。Windows x64 MSI 安装包和便携 ZIP 均未签名，Linux 仅验证了源码构建。请勿用于生产、多用户托管或唯一数据副本。

Use reproducible data in a trusted single-user environment. The Windows x64 MSI and ZIP are unsigned. Linux is source-tested only. Keep original data separately. Production and multi-user hosting are unsupported.

## v0.3.4 目录与跨页排序 · Catalog and sorting

[ZIP](https://github.com/guotao0628/EonLociDB/releases/download/v0.3.4/EonLociDB-v0.3.4-windows-x86_64.zip) · [MSI](https://github.com/guotao0628/EonLociDB/releases/download/v0.3.4/EonLociDB-v0.3.4-windows-x86_64.msi) · [Windows x64 · MSI / ZIP / SHA-256](https://github.com/guotao0628/EonLociDB/releases/tag/v0.3.4) · [发行规约 / Release policy](docs/RELEASE_POLICY.md)

本版的 directory 返回字段类型、单位和每个已发布观测版本的时间范围。Studio 按列名对全部匹配行排序，上限为 10,000 行。翻页、复算和完整导出共用该排序。默认查询仍采用原有翻页方式。

The directory command exposes observation columns, units and per-version time ranges. Interactive sorting applies across pages for up to 10,000 matches. Use the matching CLI build to replay sorted receipts.

在源码根目录导入并发布 rain 样例后，用 `eonloci-cli --db <目录> sql-file fixtures/studio-select.json` 分页读取站点和降雨量。Studio 的 SQL 编辑器预置同一查询。使用「导出全部 JSONL」可从任意页导出所有匹配行。CLI 使用 `export-receipt RECEIPT FILE.jsonl MAX_ROWS`。超过上限会停止，已有文件不会被覆盖。详见[查询与联合测试](docs/STUDIO.md)。

After publishing the rain fixture, run the sample with `sql-file fixtures/studio-select.json` or the built-in Studio SQL editor. Both paths support column selection, receipt replay and cursor pagination. Export the current page as JSON or all matching rows as JSON Lines. The full export replays the receipt, keeps the original columns and version, and returns a SHA-256 digest.

使用 `eonloci-cli --db <目录> directory` 获取已发布观测数据集、版本和目录代次。

在同一单机库中管理温度、流量和降雨，按矩形区域和时间桶统计。新增分段写入、分块栅格比较、只读授权会话和增量快照。智能体接口支持受控中英文指标词，时间与范围由参数指定。升级前使用旧版本备份，恢复到独立目录后核验。

Query temperature, flow and rainfall by area and time bucket. The local CLI adds segmented storage, grid comparison and incremental recovery. The embedded SDK supports scoped reads and a bounded bilingual vocabulary. Keep a separate backup before upgrading.

[序列操作手册 / Series guide](docs/SERIES.md)

~~~powershell
$cli = './eonloci-cli.exe'
$db = Join-Path $env:TEMP ("demo-" + [guid]::NewGuid())
& $cli --db $db init
& $cli --db $db series append fixtures/series/rows.jsonl
& $cli --db $db series query fixtures/series/query.json
~~~

## v0.2.0 本地会话与查询 · Local sessions and queries

[Windows MSI 与便携包 / Installation](docs/WINDOWS.md) · [会话、导出与升级指南 / Session guide](docs/SESSION.md) · [版本记录 / Changelog](CHANGELOG.md)

- 大版本按页过滤并保留当前页所需的有序候选。新增 `query QUERY --plan auto`、键集续页与查询统计。观测 CSV 支持分批验证和临时排序段归并。
- 使用 `export QUERY FILE.csv MAX_ROWS` 或 `export QUERY FILE.geojson MAX_ROWS` 导出完整结果。使用 `receipts`、`retain ID` 和 `prune DAYS` 查看回执、保留重要记录和预览清理范围。
- 本地会话库提供同一进程内的只读快照。跨进程访问仍受独占锁限制。旧版升级前保留原始输入和备份。
- Large paged queries retain bounded ordered results. Use automatic block selection, keyset pagination and explicit export limits. Receipt cleanup requires an explicit apply step. In-process snapshots require writer refresh. Keep pre-upgrade backups.

## v0.1.3 可靠性更新 · Reliability

备份增加 SHA-256 清单，恢复在校验完成后才交付目标目录。使用 `doctor --deep` 检查版本、索引与回执，使用 `staged` 查看冲突批次，管理员可通过 `discard VERSION` 撤销暂存。旧备份须确认来源并显式使用 `restore DEST --legacy`。详见[恢复与升级手册](docs/RELIABILITY.md)。

Backups now include a SHA-256 inventory. Restore publishes a fresh directory after validation. Inspect versions and receipts with `doctor --deep`. Use `staged` to inspect pending batches and `discard VERSION` to abandon one. Only use `--legacy` for known older backups. See the [recovery guide](docs/RELIABILITY.md).

## 版本与开发资源 · Releases and resources

[版本文档](https://guotao0628.github.io/EonLociDB-website/versions/) · [Workbench](https://guotao0628.github.io/EonLociDB-website/en/workbench/) · [样例数据](https://guotao0628.github.io/EonLociDB-website/samples/) · [Performance lab](https://guotao0628.github.io/EonLociDB-website/en/performance/) · [SDK](https://guotao0628.github.io/EonLociDB-website/sdk/) · [Agent case](https://guotao0628.github.io/EonLociDB-website/en/cases/) · [教学](https://guotao0628.github.io/EonLociDB-website/teaching/) · [SBOM](https://guotao0628.github.io/EonLociDB-website/sbom.cdx.json)

[贡献指南 / Contributing](CONTRIBUTING.md) · [行为准则 / Conduct](CODE_OF_CONDUCT.md) · [安全报告 / Security](SECURITY.md)

在可信单机上使用固定版本查询和回执。当前应用集成通过 CLI 完成，独立 SDK 和 MCP 服务仍在规划中。Use pinned queries and receipts on a trusted machine. Integrations use the CLI. Standalone SDKs and MCP remain planned.

## EonLoci Studio v0.1.3 · Windows x64

[EonLoci Studio 源码 / Source](https://github.com/guotao0628/EonLoci-Studio) · [下载 / Downloads](https://github.com/guotao0628/EonLoci-Studio/releases/tag/v0.1.3) · [跨仓库开发 / SDK](docs/STUDIO.md)

**本地工作台 / Local workspace** · [操作与验收指南 / Guide](docs/STUDIO.md)

- 按组保存、查找和管理本地连接。在对象树中展开数据集查看版本、字段和时间范围。
- 新建 SQL 标签独立运行查询，使用 Ctrl+Space 补全，保存或载入查询文件。点击列名排序，Shift 扩选后复制。本页筛选不改变回执。
- Group and search saved profiles, inspect dataset metadata and run independent SQL tabs. Use Ctrl+Space for completion. Click a header to sort or Shift-click to extend a selection. Page filters affect the table only.

桌面端内置 v0.3.4 引擎。已有库可通过「选择目录 → 测试连接 → 连接」打开，仅支持本地模式。选择新建库 → 导入样例 → 查询样例 → 核验回执。表格和 EonLoci Maps 预览对应 B、C 两站。先关闭连接再用 CLI 打开同一目录。

Studio embeds engine v0.3.4. For an existing local database, choose Browse → Test connection → Connect. Choose Create → Import demo → Run demo → Verify. Expect stations B and C. Close the database before using the CLI on the same folder. The new CLI directory command lists authorized datasets and the catalog generation.

## Windows x64 · v0.3.4

GitHub 仅发布正式版安装包。Only stable packages are published.

在 PowerShell 7 中核对摘要，匹配后解压，在解压目录运行自检。Compare the SHA-256 digest in PowerShell 7. Extract only after it matches, then run the self-test inside the extracted directory.

~~~powershell
Get-FileHash EonLociDB-v0.3.4-windows-x86_64.zip -Algorithm SHA256
~~~

~~~powershell
.\portable-check.ps1
~~~

自检涵盖建库、导入、发布、查询、地图输出和备份恢复。The self-test covers creation, import, publication, query, map output and recovery.

## 数据库架构与能力 · Architecture and capabilities

```mermaid
flowchart LR
    A[CSV / GeoJSON / GeoTIFF] --> B[Connect]
    B --> C[Staged version]
    C -->|publish| D[Versioned storage + WAL]
    D --> E[Catalog]
    D --> F[Spatial and temporal query]
    F --> G[Rows + receipt]
    F --> H[Maps / GeoJSON]
    D --> I[Backup and restore]
```

| 模块 / Module | 正式版支持 / Available locally | 限制 / Limits |
| --- | --- | --- |
| Connect | 批次预检与暂存 / Batch validation and staging | 单文件 64 MiB / 64 MiB per file |
| Catalog | 资产与版本 / Assets and versions | 本地目录 / Local catalog |
| Engine | 快照、WAL、备份恢复 / Snapshots, WAL and recovery | 单写 / Single writer |
| Query | 四种计划、参数化 SELECT / Four plans and parameterized SELECT | 限定语法 / Restricted syntax |
| Maps | PNG、GeoJSON、像元查询 / PNG, GeoJSON and sampling | 本地输出 / Local output |
| Verify | 回执摘要复算 / Receipt replay | 依赖原版本和策略 / Requires original version and policy |

[数据库内核](https://guotao0628.github.io/EonLociDB-website/kernel/) · [Storage](https://guotao0628.github.io/EonLociDB-website/en/storage/) · [空间索引](https://guotao0628.github.io/EonLociDB-website/indexes/) · [Query plans](https://guotao0628.github.io/EonLociDB-website/en/plans/) · [SQL](https://guotao0628.github.io/EonLociDB-website/sql/) · [CLI](https://guotao0628.github.io/EonLociDB-website/en/cli/)

## 源码构建 · Build from source

安装支持 Rust 2024 的稳定工具链。首次构建先下载锁定依赖，之后可离线运行。Use stable Rust with edition 2024 support. No external database or model key is required.

```sh
git clone https://github.com/guotao0628/EonLociDB.git
cd EonLociDB
cargo fetch --locked
cargo test --workspace --locked --offline
cargo run --locked --offline -p eonloci-cli -- example
```

在模拟流域内查找 16:00 这一个小时累计降雨量严格超过 30 mm 的站点。A、B、C 采用官网示例值 29、46、32。另加区外站、阈值相等站、缺失值和其他时间的对照记录。坐标仅为本地测试平面，时间为同一模拟日的整点，区域含边界。

```text
B 16:00 46 mm
C 16:00 32 mm
```

At 16:00 only B and C exceed 30 mm inside the watershed. The tests cover missing values, the strict threshold, spatial boundaries and the observation hour.

example 使用内置记录做内存筛选。实际数据库操作参见[操作手册](docs/P0_PREVIEW.md)。The example is an in-memory filter. Use the [local CLI guide](https://guotao0628.github.io/EonLociDB-website/en/quickstart/) for persistence.

## 持久化示例 · Persistent workflow

在上面的源码目录用 PowerShell 7 执行，使用全新数据目录。每步成功后再继续。Run from the checked-out repository in PowerShell 7 with a fresh data directory. Stop on any error.

~~~powershell
cargo build --release --locked -p eonloci-cli
$cli = ".\target\release\eonloci-cli.exe"
$env:EONLOCI_DB = "data/demo"
& $cli init
& $cli import fixtures/rain --dry-run
$batch = & $cli import fixtures/rain | ConvertFrom-Json
& $cli publish $batch.version_id
$result = & $cli query fixtures/rain/query.json --plan both | ConvertFrom-Json
$result.rows
& $cli verify $result.receipt_id
~~~

预期 B 站 46 mm、C 站 32 mm，回执验证成功。Expect 46 mm at B, 32 mm at C and a successful receipt check.

[导入教程](https://guotao0628.github.io/EonLociDB-website/import/) · [完整操作](https://guotao0628.github.io/EonLociDB-website/tutorial/) · [End-to-end guide](https://guotao0628.github.io/EonLociDB-website/en/tutorial/) · [错误诊断](https://guotao0628.github.io/EonLociDB-website/diagnostics/) · [Troubleshooting](https://guotao0628.github.io/EonLociDB-website/en/diagnostics/)

## 使用边界与恢复 · Limits and recovery

- 单输入文件上限 64 MiB，事务页集上限 256 MiB。写入时预留额外内存。Single input file limit 64 MiB, transaction page set limit 256 MiB. Allow additional memory for writes.
- --role 默认为 admin。调用者可自选角色，请用操作系统权限隔离数据库目录。Local roles are caller-selected, with admin as default. They provide no authentication. Restrict directory access through the OS.
- 普通 JSON 查询生成回执，分页游标有效 15 分钟。只读模式不写回执，--csv 仅导出当前页，完整导出使用 export。Standard JSON queries issue receipts. Cursors expire after 15 minutes. Read-only queries create no receipts. --csv writes one page. Use export for all rows.
- 升级前停写并备份。带清单的 v0.1.3 镜像使用 restore DEST，已确认的更早无清单镜像才使用 --legacy。回退使用原程序与升级前的独立备份。Stop writes, back up and restore to a fresh target. Use --legacy only for known older images without a manifest. Roll back with the original program and backup.
- 校验异常时停止写入并保留原目录。On integrity errors, stop writes and preserve the original directory.

## 开发路线图 · Roadmap

| 阶段 / Phase | 状态 / Status | 范围 / Scope |
| --- | --- | --- |
| P0 | 已交付 / Released | 单机存储、版本化查询、受限 SQL、地图输出和恢复 / Local storage, versioned queries, limited SQL, maps and recovery |
| P1 | 规划中 / Planned | 并发事务、向量检索与 MCP / Concurrent transactions, vector retrieval and MCP |
| P2 | 规划中 / Planned | 历史追溯与桌面核验 / Historical replay and desktop review |

Connect、Catalog、Maps 已提供本地导入、目录与地图功能。Compute、Events、Cube、Exchange、Routing、Scene 仍在规划中。MCP 与网络服务尚未发布。

Connect, Catalog and Maps run locally. Compute, Events, Cube, Exchange, Routing and Scene are planned. MCP and network services have not shipped.

- [架构 / Architecture](ARCHITECTURE.md) · [技术路线 / Engine design](docs/TECHNICAL_ROADMAP.md) · [数据与接口 / Contracts](docs/DATA_AND_API.md)
- [任务清单 / Backlog](docs/BACKLOG.md) · [验收计划 / Delivery](docs/DELIVERY.md)
- [产品定位 / Scope](docs/POSITIONING.md) · [地图服务 / Maps](docs/MAP_SERVICE.md) · [中间件 / Middleware](docs/MIDDLEWARE_OPTIONS.md)

## 长期开源维护 · Open-source maintenance

数据库与九个中间件独立开源维护，无需安装 GeoAgent Studio。The database and nine middleware projects are maintained as open source independently of GeoAgent Studio.

## 参与和许可 · Contributing and license

请在 [Issues](https://github.com/guotao0628/EonLociDB/issues) 提供模拟数据、复现命令和预期结果。请勿提交真实位置、密钥或客户数据。Use synthetic fixtures and include the command, expected output and actual result.

自研代码采用 [Apache-2.0](LICENSE)，详见 [NOTICE](NOTICE)。Original code is licensed under Apache-2.0. Third-party licenses and [brand guidelines](https://github.com/guotao0628/EonLociDB-website/blob/main/BRAND.md) apply separately.


## 维护者 · Maintainer

[郭涛 · Guo Tao](MAINTAINERS.md) · [guotao3s@163.com](mailto:guotao3s@163.com)
