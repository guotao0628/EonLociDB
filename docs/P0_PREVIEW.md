# EonLociDB v0.2.0 单机 CLI

新增会话、分批导入、键集分页、执行统计与完整导出。参见[会话指南](SESSION.md)。

新增清单校验、暂存撤销、降级读取及资源预算。请先阅读[恢复与升级手册](RELIABILITY.md)。下方标注旧版的测量保留原适用范围。

## 目录更新与容量

大于 256 条观测的导入批次在排序后生成时空块摘要。发布已准备好的版本、切换当前版本及授权变更时，数据库只加载目录和必要的元数据。若目录占用页数保持不变且增量日志更小，按原页序编码目录区，只有内容变化的页进入日志。布局变化、小库、旧批次和未准备好的索引可回到完整提交。

检查点在提交日志落盘后分批处理目标槽。未修改的观测无需重新序列化。为保持格式 1 的代次和校验，仍需顺序校验源页，更新目标槽中可复用页的代次及校验码。首次填充目标槽时仍可能写入整个页集。提交后的旧槽截尾回收不再使用的尾页，不保证安全擦除。

写入输出中的 encoded_pages 表示编码页数，dirty_pages 表示进入日志的数据页数，完整日志按全部页计。wal_bytes 和 data_bytes_written 表示日志和目标数据槽写入字节。drop-version 的 reclaimed_bytes 单列旧槽截尾量。查询输出 stats.buffer_pages 和 sequential_reads 表示缓存容量和连续读取次数。环境变量 EONLOCI_BUFFER_PAGES 接受 1 至 4096，默认 32。顺序读取最多预读 8 页。

单输入文件限 64 MiB，事务页集限 256 MiB。大批量首次导入仍可能占用较多内存。千万行单文件用于超限拒绝与原库完整性验证。十个百万行临时库用于累计处理验证，不能据此宣称单库支持千万行。

在仓库根目录构建 Release 后运行以下命令。容量脚本会在 target 中保留测试输入和数据库，准备数 GiB 可用空间。

```powershell
./scripts/capacity.ps1 -Previous <旧版程序路径> -Candidate ./target/release/eonloci-cli.exe -TenMillion
cargo run --release --locked --offline --example p0_import -- ./target/release/eonloci-cli.exe --ten-million
```

升级前用 v0.1.1 停写并备份，用 v0.1.2 恢复到新目录，执行 doctor 和 verify。回退时用旧程序恢复升级前备份。Windows 便携包未签名，下载与校验见 [v0.1.2 发行页](https://github.com/guotao0628/EonLociDB/releases/tag/v0.1.2)。

## v0.1.1 历史基线

## 写入和查询

- 提交时将新页与活动槽逐页比较。增量日志比完整页集小时仅记录变化页及恢复信息，否则保留完整日志。检查点单独比较目标槽，内容一致的页只更新代次和校验码。首次填充、布局变化或大批量写入仍可能写入完整数据文件。wal_bytes 和 data_bytes_written 分别统计本次日志与数据文件写入字节，不含元数据或文件系统放大。
- 32 帧缓冲池按最近使用顺序淘汰未占用页。stats.cache_hits 和 cache_evictions 反映当前进程的缓存行为。
- 超过 256 条观测的版本按块筛选，再逐条复核。区间读取逐页解码，排序只保留分页需要的候选和当前批次。普通分页查询逐行解码，管理命令和全量会话仍可能将全部观测载入内存。reindex 核验并更新当前版本的索引，移除大版本冗余树。changed 为 false 表示未触发写入。
- 数据页格式与目录模式仍为 1。升级前用 v0.1.0 备份，升级后先运行 doctor 和 verify。若存在未回放的新式增量日志，须使用 v0.1.1 完成恢复。回退请用 v0.1.0 将升级前备份还原到新目录。

正式包及 SHA-256 见 [v0.1.1 发行页](https://github.com/guotao0628/EonLociDB/releases/tag/v0.1.1)。

## v0.1.0 历史基线

## 升级和回退

正式版限定为可信单机、单写、可再生输入的本地工作流。格式和 schema 保持 1，旧库无需转换。停止写入，用旧 CLI 执行 backup 到新目录并保留原始输入。用新 CLI 从备份 restore 到独立目录，依次执行 doctor、migrate、verify 旧回执和查询对照。旧大版本可选用 reindex 建立块摘要。回退时使用旧程序恢复升级前备份，核对 doctor 和原回执。旧程序无法读取新式独立回执，不要直接用旧版覆盖升级后的库。

在仓库运行 ./scripts/upgrade.ps1 -Previous 旧程序路径 -Candidate 新程序路径 可用合成样例重现。beta.1 和 rc.1 为内部验证构建，分别以发布的 alpha.1 和 alpha.2 Windows 程序建库，完成升级、回执复核、恢复和旧版回退。两版均通过 26 项调试测试、24 项 Release 测试和三轮 13 项集成复测。rc.1 另通过便携包解压自检。

| 内部 Windows x64 构建 | 本地 CLI SHA-256 |
| --- | --- |
| beta.1 | 62A4C4DF0B9E26C36231FF33484D7F81AD92BC59B1ED8DDABD406F13DED7221D |
| rc.1 | E9ED66AAC1B29F40A4A5A0115C6EE90F86AA35D6FBA2EB95B95308144FBEEC6C |

正式 ZIP 摘要以 [GitHub Releases](https://github.com/guotao0628/EonLociDB/releases/tag/v0.1.0) 的 SHA256SUMS.txt 为准。

## alpha.2 按需读取

query、sql、map、geojson、next 和 verify 按版本读页。页内校验只覆盖访问到的页，定期运行 doctor 做完整检查。写事务、管理命令和已提交 WAL 恢复仍可能加载全库。新回执为库目录下的 .receipt 文件，请使用本版 backup 和 restore 保留回执，回退使用升级前备份。

本地 Windows Release 单次运行 p0_import，在百万条合成观测、1% 时间窗下，两种分布均加载 10048 条，数据页读取 226 次（总页数 20110 和 20111），新进程查询分别为 42 和 32 ms，四组查询摘要均与扫描一致。未清空系统缓存，不作为延迟保证。stats.database_pages 为活动文件页数，operators[0].pages 为数据页缓存未命中次数，loaded_rows 为解码观测数。下文保留首版基线。

本版为 **v0.1.2**，面向开发者的单机 CLI 正式版。实际发行状态以 GitHub Releases 为准。

## 首版交付边界

面向开发者，在单用户可信环境重现一条从原始数据到可复查结果的流程。优先提供源码、Windows x64 CLI、合成样例及操作手册。首版可附 Connect、Catalog、Maps 的本地功能。网络服务、完整 SQL、并发写、向量检索、MCP、桌面端、九个中间件全量功能及生产支持不属于首版承诺。

| 发布前检查 | 当前依据与放行条件 |
| --- | --- |
| 独立可运行 | 本机空目录建库、导入、发布、查询、出图、备份、恢复与回执复算已实测。已在独立 Windows 运行器解压并复测同一包，详见页末 |
| 正确性 | 原始七行、全扫描、时间索引、空间索引、组合计划和参数 SQL 均需返回 B、C，缺测 1。按下文运行全套检查 |
| 数据安全 | 进程中断恢复测试已覆盖八个切点。仅限可再生数据。已复查最终构建的迁移和备份恢复，保留原始输入。未做物理断电、硬件故障或多用户对抗测试 |
| 构建验证 | 本机运行格式检查、Clippy、单元与集成测试。工作流已写入仓库，Windows 和 Ubuntu 均通过。仅声明通过的平台 |
| 发行审查 | 核查提交差异、敏感数据、锁定依赖的许可证、再分发声明与制品清单。确定支持范围后更新版本、变更说明、源码对应提交、二进制与 SHA-256。签名状态须披露 |
| 发布操作 | 发布后须核对 ZIP 与 SHA256SUMS.txt |

## 从源码复现

在 database 仓库根目录，使用稳定 Rust 2024 工具链。实测 rustc 1.100.0。首次下载依赖需要联网。后续命令只依赖本地缓存，无需外部数据库或 GIS 服务。

~~~powershell
cargo fetch --locked
./scripts/check.ps1 -Full
./scripts/smoke.ps1 -Release
~~~

smoke.ps1 每次使用新的输出目录，在其中保留 live、backup、restored 三个库、evidence.jsonl、rain.png、rain.geojson、依赖清单 components.json 和 backup-manifest.json。也可用以下命令逐步运行。请选用新目录和不存在的输出文件。

~~~powershell
cargo build --release --locked --offline -p eonloci-cli
$cli = ".\target\release\eonloci-cli.exe"
$env:EONLOCI_DB = "data/demo"
& $cli init
& $cli doctor
& $cli migrate
& $cli import fixtures/rain --dry-run
$batch = & $cli import fixtures/rain | ConvertFrom-Json
& $cli publish $batch.version_id
& $cli catalog
& $cli describe $batch.version_id
$result = & $cli query fixtures/rain/query.json | ConvertFrom-Json
$result.rows
& $cli verify $result.receipt_id
& $cli query fixtures/rain/query.json --plan scan --csv
& $cli sample $batch.version_id 110.025 30.075
& $cli map fixtures/rain/query.json data/rain.png
& $cli geojson fixtures/rain/query.json data/rain.geojson
& $cli backup data/backup
& $cli --db data/backup restore data/restored
& $cli --db data/restored verify $result.receipt_id
~~~

配置优先级为 --db、EONLOCI_DB、data/local。成功退出 0，操作错误退出 2。目录被其他进程持有时报告 DATABASE_BUSY。不要手动删除锁文件。调试测试的故障注入使用退出码 86，发布构建不启用。错误时先读 stderr，保存源库，禁止用 init 覆盖已有数据。

### 导入与查询

- 以 [rain](../fixtures/rain) 为模板。manifest.json 指定数据集、版本、新批次键、预期父版本、坐标系与可选栅格。stations.csv、observations.csv 和 regions.geojson 为必填文件。可选 mapping.json 使用源列名到标准列名的映射。降雨单位 mm，最多三位小数，固定一小时累计。时间戳必须带偏移，查询窗最长 366 天，页长 1–1000。
- 区域输入为 EPSG:4326 的 GeoJSON FeatureCollection，支持 Polygon、MultiPolygon、线及与站点表一致的点。区域有效期左闭右开，空间包含边界和洞边界，排除孔内。范围查询将 area 设为带 srid 和 bbox 的对象；历史区域查询改用 {"srid":4326,"region_id":"basin"}。
- G0 仅支持北向上、单帧单波段、带 NoData 的无符号 8/16 位 GeoTIFF，最多 400 万像元。asset 存在时须提供 grid.tif，读入后保存像元和源摘要。渲染使用原始时次、固定 512×512 视窗与 16 像素留边。未实现通用地图服务器。
- import 只暂存，publish 原子发布。相同批次与摘要可重试，修改输入须用新批次和版本。switch VERSION 切换已发布版本；drop-version 仅用于经确认可丢弃的非当前版本。回放不会自动改查最新版。
- 普通 JSON 查询生成回执。next RECEIPT 继续固定版本的下一页，游标有效 15 分钟。verify RECEIPT 重算并核对摘要。revoke DATASET、grant DATASET 更新策略修订，先前回执失效。只读模式不写回执，不支持跨进程翻页。--csv 仅导出当前页，export 可按行数上限导出完整结果。
- 支持参数化 SELECT 子集。投影可为星号或已登记列，六个 AND 条件必须齐全，可换序。固定排序。依次绑定数据集、版本、矩形、开始、结束、雨量下界、页长。只接受严格类型的 JSON 参数数组。禁止多语句与任意执行。示例如下。

~~~powershell
$sql = 'SELECT station_id,rain_mm FROM observations WHERE dataset_id=$1 AND version_id=$2 AND bbox($3) AND observed_at >= $4 AND period_end <= $5 AND rain_mm > $6 ORDER BY observed_at,station_id,observation_id LIMIT $7'
$params = '["00000000-0000-4000-8000-000000000001","00000000-0000-4000-8000-000000000002",[110,30,110.1,30.1],"2026-01-01T08:00:00Z","2026-01-01T09:00:00Z",30,100]'
& $cli sql $sql $params
~~~

### 存储、备份及限制

模式 0 为空库，migrate 升级到模式 1。升级前在独占状态制作独立备份，核对备份清单并试恢复到新目录。若迁移失败，保留原目录，使用匹配版本程序在新目录恢复备份，经 doctor、catalog 和 verify 成功后再切换 --db。发现校验错误时停止写入，不手工拼接日志和数据页。

当前采用 8 KiB 槽页、默认 32 帧只读缓存、单写预写日志和双元数据槽。目录更新按布局选择增量编码或完整编码，回执独立落盘。全量管理和写入路径将记录载入内存，拥有大型数据时内存开销高于文件大小。事务页集上限 256 MiB，单输入文件 64 MiB，单观测必须装入一页。大块元数据按片段存储。不超过 256 条观测的版本使用时间 B+ 树和空间 R 树，超过该数量使用时空块摘要，支持 reindex VERSION；不提供在线增量分裂。备份包含历史段，删除版本不等于安全擦除。

--role admin、publisher、reader 是可信本机调用的角色约束，默认 admin。用户能选择角色，不能用它实现身份认证或隔离不可信用户。目录权限须由操作系统控制。禁止使用生产凭据、唯一副本或未经脱敏的数据。

### 证据与复测

- [集成测试](../apps/eonloci-cli/tests/p0.rs) 通过独立进程运行。覆盖发布前后重复打开、迁移锁、页损坏、错误 WAL 尾、撤权、小时窗口、孔洞、索引回退、换版分页、文件替换和恢复。中断点为 before、partial、append、synced、page、data、meta、reclaim。
- [基准脚本](../scripts/benchmark.ps1) 生成 target/p0-results.jsonl 和 target/p0-usage.json。使用种子 42、10 万和 100 万条合成观测，两种分布、三种时间选择率、并发 1 与 8。每组预热 20 次、采样 200 次，重复 3 轮。对照扫描后再计时。
- 该基准采用专用紧凑二进制块写入页引擎，重开后建立共享只读内存快照，再测时间索引路径。该专用基准本身没有测试百万条 CSV 整批发布、每次打开库、写回执或网络端到端性能。不能用它证明生产吞吐或把内存快照的并发读等同于多进程并发写。

## 本地验收记录

基线为本地 0.1.0-alpha.1 工作区，Windows x64，rustc 1.100.0。使用已提交的 Cargo.lock。调试构建 24 项通过（10 项单元、14 项集成），Release 构建 22 项通过，另两项强停测试只在调试构建启用。格式、Clippy 严格检查和工作区许可检查通过。单独修改 Maps 时选择 Maps 与 CLI，修改共享契约时选择七个包。

| 清单范围 | 证据与边界 |
| --- | --- |
| P0-01 至 05、F01–F02 | example、domain 的 contract、core 的 topology 与合成夹具。输入顺序打乱后核对实际输出；用共享值对象约束输入，未建立独立契约 crate |
| P0-06 至 10、F03–F04 | slots、pins、migration_lock_and_page_damage、schema_upgrade_interruption、crash_matrix、import_failures、mappings_and_assets、invalid_geometry_and_overlap。单进程独占，锁竞争返回忙；发布回执提供版本及代次 |
| P0-11、11a、11b、12–14 | integration、spatial_temporal_index_and_cancellation、versions_and_cursor、expiry、backup_and_index_corruption。首次发布批量切分索引节点，时间叶层按物理顺序连续读取。计划中的更新式节点分裂尚无需要它的增量写路径 |
| P0-16、F05–F07 | maps_and_backup、smoke.ps1 和 check.ps1。恢复后两次出图字节一致，七行样例重算摘要 eba701c3f705def58ae0770e56e34ca1c40792f771fec7003a52c073dba527d1。独立目录已验证，未把本机当作第二台机器 |
| P0-11c 本机通过 | projection_and_replay 已覆盖参数绑定、列选择、条件重排、类型与非法语句。执行统计已有输入、候选、匹配、耗时，尚缺逐算子读页统计 |
| P0-15 通过 | 本地工作流通过，已测试锁竞争与取消。远程 Windows、Ubuntu 与重复争用测试通过 |
| P0-17 本机通过 | 已完成 72 组专用快照基准与超限后短查询恢复。缺少常规批量导入路径的同量级端到端验证。百万行合成样本不能视为支持百万条普通 CLI 导入 |
| P0-18、F08 通过 | 本机 Debug 与 Release 均完成空目录演练。独立 Windows 运行器完成解压与全流程复算。仅按预览范围放行 |

本机基准总 CPU 时间 101.98 秒，峰值工作集 293515264 字节。百万行、时间选择率 1%、并发 8、首屏 100 行的 6 组热查询 P95 为 5.543–12.721 ms。此结果仅限上述采样程序和本机。原始数据由脚本生成，提交前应检查证据中不含用户路径或凭据。

### 常规 CSV 导入与独立进程验证

构建 Release 后执行 `cargo run --release --locked --offline --example p0_import -- ./target/release/eonloci-cli.exe`。固定六个合成站点，分别采用均匀与偏向 B 站的抽样。每种规模和分布各一次，包括导入、发布、全新 CLI 进程只读查询和扫描对照。各进程使用相同的本机文件系统缓存，不能视为物理冷盘测试。

| 行数 | 站点分布 | 导入含发布（行/秒） | 重新打开并查询（毫秒） |
| ---: | --- | ---: | ---: |
| 100000 | 均匀 | 40019 | 610 |
| 100000 | 偏向 B | 40936 | 884 |
| 1000000 | 均匀 | 42517 | 7448 |
| 1000000 | 偏向 B | 47995 | 4857 |

以上为 alpha.1 历史基线。测试数据字段短，不能保证任意百万行文件均能在输入与页集限额内发布。

### 便携包复测

在 Windows x64 使用 PowerShell 7 运行 `./scripts/preview.ps1`，脚本将打包、输出 SHA-256、解压并调用 portable-check.ps1。新机器解压后直接执行 `.\portable-check.ps1`，无需安装 Rust。脚本保留新建的 run 目录和 log.jsonl。本版 Windows 包未签名，依赖清单及许可见 components.json 和 licenses 目录。

## 首版独立验收

[GitHub Actions 52554155657](https://github.com/guotao0628/EonLociDB/actions/runs/52554155657) 对应 [df0c2db](https://github.com/guotao0628/EonLociDB/commit/df0c2db1bad2db9921389b0c93ce4a5868248969)。[首轮 Linux 失败记录](https://github.com/guotao0628/EonLociDB/actions/runs/52553636240) 暴露了共享文件描述符的锁释放问题。改为显式解锁，增加保留重复句柄的回归测试，未放宽锁冲突检查。

- **P0-15**。Windows 与 Ubuntu 均通过格式检查、Clippy、工作区单元和集成测试、Release 测试、三轮重复集成及空库恢复。未经验证的系统不列入支持范围。
- **P0-18**。Windows 构建产物在独立托管运行器中解压，不检出项目、不执行 Cargo 构建。检查清单覆盖 153 份文件和 77 个包条目，包括自研包、锁定依赖与构建依赖。第三方许可随包提供。Windows x64 未签名，仅面向可信环境中可重建的样例。
- **P0-F08**。同一便携包独立完成初始化、导入、发布、目录、零值像元、站点 B 和 C、缺测 1、PNG、备份恢复和回执重放。独立日志中的复算结果与预期一致。

alpha.1 历史验证包（已下架） 的 Windows ZIP 为 1377517 字节，SHA-256 为 `2712fb8ac7b6fb30e27e8573813bdc204072bab7844b32ab71931abde39cf374`。已核对独立任务、上传响应和公开下载文件的摘要。Linux 仅验证源码构建。
