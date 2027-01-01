# 版本记录

## v0.3.4 · 本地 SDK / Local SDK

- 首次独立交付 EonLoci Studio v0.1.3。数据库 SDK 位于 sdk，桌面端单独构建。v0.3.1 至 v0.3.3 为未单独发行的开发迭代，本版包含其功能。从 v0.3.0 升级前，请保留旧版备份。
- 目录新增 columns 与 observed_range。排序回执记录排序字段和方向，同值时按观测编号等稳定键排序。此前无排序信息的回执沿用原查询路径。数据页格式不变。
- Studio v0.1.3 增加连接分组与搜索、可展开对象树、表格列操作和矩形选区、独立 SQL 标签、语法高亮、前缀补全及查询文件保存与载入。
- The desktop workspace now supports local profiles, schema inspection, grid selection and query tabs. Use v0.3.4 to replay or export sorted receipts. Interactive sorting is limited to 10,000 matching rows.

## v0.3.3 · 开发中 / Unreleased

- 新增 export-receipt。按原回执固定的数据版本、筛选条件和列导出全部匹配行。支持行数上限、拒绝覆盖与 SHA-256 校验。磁盘格式不变。
- Studio v0.1.2 增加本地连接测试、占用提示、全部 JSONL 导出和取消按钮，保留当前页 JSON 导出。
- CLI and Studio share a bounded full-result JSONL export. Studio supports cooperative cancellation. No database migration is needed.

## v0.3.2 · 开发中 / Unreleased

- CLI 新增 sql-file，和 Studio v0.1.1 共用参数化 SELECT、选列、分页与回执核验。没有磁盘格式变更。
- Studio adds a restricted SQL editor and verified current-page JSON export. This development build is unpublished.

## v0.3.1 · 开发中 / Unreleased · 本地目录与共享访问接口 / Local directory API

- 新增 directory，返回可见的已发布观测数据集、版本和目录代次。原 catalog 继续返回数组。CLI 与 Studio 使用同一会话库。磁盘格式不变。
- Studio v0.1.0 开发版支持按回执翻页、重算历史页、备份和当前页地图预览。CLI 完整地图导出仍拒绝截断结果。
- The local directory API exposes published observation versions and generation. Series remain available through series info.

## v0.3.0 · 多指标时空序列 / Local time series

- 新增独立的多指标查询接口、分段读写、分桶统计、区域关联和分块栅格分析。保留原降雨查询契约。
- 增加进程内授权会话、受限双语查询、精确语义过滤、增量快照和按发布点恢复。升级前请独立备份，旧程序不得打开新版工作库。
- Local analytics, scoped read sessions and incremental checkpoints. See [Series](docs/SERIES.md) for limits and migration.

## v0.2.0 · 本地会话、分页和数据运维

- 提供可复用的本地会话、进程内共享快照、自动计划选择和执行统计。大版本逐行筛选，新回执使用末行键续页。
- 观测 CSV 分批验证并归并排序。新增可选空间聚簇和块长，默认沿用时间布局与 256 行摘要。
- 提交复用部分已校验页，已提交日志分段重放，备份副本按页验证。支持回执清理预览和显式保留。
- 完整 CSV 和 GeoJSON 导出要求提供行数上限。页级 CSV 的附加统计写入标准错误。补充区域缺口、栅格边界、分页与恢复测试。
- 升级前使用旧程序创建独立备份，旧程序不应直接读写新版本工作库。详见[会话与升级指南](docs/SESSION.md)。
- Windows x64 新增当前用户 MSI 构建和安装、修复、卸载检查。See [Windows installation](docs/WINDOWS.md) for the unsigned MSI and ZIP.
- Local CLI and library updates include streaming queries, bounded exports and receipt management. See the [session guide](docs/SESSION.md) for compatibility limits.

## v0.1.3 · 数据完整性、版本管理与故障恢复

- 新备份增加库标识、代次、文件大小和 SHA-256 清单。恢复到新目录前校验副本。已知旧备份需显式使用 restore DEST --legacy，返回 verified=false。
- 单元数据槽失效时限制写入，增加 doctor --deep、staged、discard VERSION。删除或撤销后保留批次及版本 ID，重导需换用两个新标识。
- 参数 SQL 推荐 period_end <= $5，旧语法保留完整时段语义。增加导入、完整提交及磁盘预算检查。
- 页格式 1、目录模式 1 保持不变。回退请使用升级前备份及原程序。新增故障注入、清单损坏和分块分页回归测试。详见[运维手册](docs/RELIABILITY.md)。
- Scope remains a trusted single-user CLI. Backup inventories, staged-version controls, resource checks and diagnostics are detailed in the [recovery guide](docs/RELIABILITY.md).

## v0.1.2 · 单机数据库增量编码与检查点优化

- 发布已准备的大版本、切换版本和变更授权时，布局允许则只编码目录区，按脏页记日志。
- 预先生成时空块摘要，分批写入检查点，缩小时回收旧槽尾部空间。
- 缓冲池容量可配置，新增连续读取、编码页数、脏页和空间回收统计。
- 保持数据格式和原有容量上限。升级前先备份，详见[使用与迁移](docs/P0_PREVIEW.md)。

## v0.1.2-rc.1 · 单机候选版（内部构建）

- 冻结目录更新和检查点实现，复验恢复、升级与便携包。

## v0.1.2-beta.1 · 增量提交与兼容性验证（内部构建）

- 复核旧库升级、脏页写入与同一版本的跨计划查询。

## v0.1.2-alpha.1 · 增量编码验证（内部构建）

- 追踪目录脏页，分批处理检查点和大版本发布。

## v0.1.1 · 单机数据库性能优化

- 提交时按页记录变化，数据槽按内容差异写入。保留完整日志回退路径。
- 缓冲池按最近使用时间淘汰未占用页。按页解码大范围查询，限制排序候选数量。
- 超过 256 条观测的版本使用时空块摘要。重复维护相同索引不再提交新一代数据。
- 数据页格式保持不变。升级前先备份，回退用旧程序恢复升级前备份。详见[使用与迁移](docs/P0_PREVIEW.md)。

## v0.1.1-rc.1 · 单机候选版（内部构建）

- 复核块摘要查询、回执、备份恢复及便携包。

## v0.1.1-beta.1 · 兼容性验证（内部构建）

- 验证 0.1.0 库升级、旧回执复核和增量日志故障恢复。

## v0.1.1-alpha.1 · 写入与查询优化（内部验证）

- 增量日志、检查点差异写入、LRU 缓冲和块索引维护。

## v0.1.0 · 首个单机 CLI 正式版

- 交付 Rust 页存储、版本化降雨查询、受限 SQL、地图输出和回执复算。保留 alpha.2 按需读取，目录查询和栅格抽样按版本加载。
- 仅用于可信环境与可重建数据。Windows x64 未签名便携包，Linux 从源码构建。升级前先备份，详见[使用与迁移](docs/P0_PREVIEW.md)。

## v0.1.0-rc.1 · 单机候选版（内部验收）

- 保持 beta 功能冻结，复测旧库、升级前备份回退、便携包和崩溃恢复。

## v0.1.0-beta.1 · 冻结单机 CLI 范围（内部验收）

- 目录、描述和栅格点查按版本读取。大版本目录从发布记录读取观测数。
- 增加跨版本升级回退脚本和版本递增检查。

## v0.1.0-alpha.2 · 按需读页

- 查询按有序页范围定位，新增时间聚簇和每 256 条观测的时空摘要。全扫描作为结果基线。doctor 仍检查完整活动页集。
- 新回执单独持久化，备份和恢复包含回执。旧库可直接查询，超过 256 行的旧版本执行 reindex 后可利用块摘要。回退请使用升级前备份。
- 增加 CLI --version，构建检查工作区、版本记录与标签。

## v0.1.0-alpha.1 · 首个开发预览

- 增加单机存储引擎、恢复、版本化导入、索引、受限 SELECT 与回执验证。
- 新增 Connect、Catalog、Maps 本地原型及合成数据、恢复测试和性能基准。
- 查看 [P0 使用说明与限制](docs/P0_PREVIEW.md)。

- 创建产品独立工作区和 Apache-2.0 许可文件。
- 增加时空降雨查询离线基准、命令行示例和边界测试。
