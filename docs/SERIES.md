# EonLociDB v0.3.0 · 多指标时空序列 / Local time series

在可信单机目录中运行。原降雨导入、固定查询和回执接口保持独立。新增的 series 命令共享库锁和备份边界，不会把原降雨行重复导入序列。以下示例在仓库根目录运行，便携包用户将第一行改为 $cli = './eonloci-cli.exe'。

Run in a trusted single-user directory. Existing rainfall queries and receipts retain their own schema. Series use the same database lock and backup boundary. Start at the repository root or set $cli to the extracted executable.

~~~powershell
$cli = './target/release/eonloci-cli.exe'
$db = Join-Path $env:TEMP ("basin-" + [guid]::NewGuid())
& $cli --db $db init
& $cli --db $db series append fixtures/series/rows.jsonl
& $cli --db $db series info
& $cli --db $db series explain fixtures/series/query.json
& $cli --db $db series ask temperature fixtures/series/query.json
& $cli --db $db series query fixtures/series/query.json > "$db-result.json"
& $cli --db $db series verify "$db-result.json"
& $cli --db $db series export fixtures/series/query.json "$db-export.jsonl"
~~~

第一小时有一个有效值 12.25 °C 和一个空值，第二小时为 −2 °C。替换 temperature 为“气温”（输入时不带引号）会得到相同结果。保存原始 JSON，不要经会自动转换时间的工具重写。结果文件由调用方保管。重新验证会读取原版本并核对完整输出。摘要用于一致性检查，不能证明签发人身份。

Expect 12.25 °C and one missing value in the first hour, then −2 °C. Save the raw response for replay. Keep the result file separately. The digest checks consistency and does not authenticate the author.

## 数据契约 / Data contract

|字段 / Field|定义 / Contract|
|---|---|
|schema|缺省或 0 升为 1，其他未知版本与字段拒绝。Missing or 0 upgrades to 1. Unknown schemas and fields fail.|
|dataset, station, source|非空标识，分别指数据集、站点与来源。Nonempty dataset, station and source identifiers.|
|at, seconds|带偏移的 RFC 3339 整秒时间，按记录起点筛选。Instantaneous temperature and flow use 0. Rain uses a positive accumulation period up to 31,536,000 seconds.|
|metric, unit|temperature / degC，flow / m3/s，rain / mm。单位不自动换算，不合并不同周期。Units and periods must match exactly.|
|point|EPSG:4326，经度在前。Longitude first.|
|value, quality|数值或 null。0 有效，1 可疑，2 无效。Only quality 0 numeric values enter statistics. Others count as missing.|

采用逐行 JSON 交换，保留时区、来源与空值。每行至多 8192 字节，每段至多 25,000 行。append 是追加操作，重复运行会增加行数。不可直接向目录写入自制数据文件。重建索引用 series rebuild，合并相邻同数据集小段用 series compact。旧段为回放保留，整理不会收回历史空间。未完成发布可能留下未引用的段。应监测磁盘用量。

Use JSON Lines for streaming exchange. Append is additive, including duplicate input. Rebuild refreshes block metadata. Compaction merges adjacent blocks within one dataset. Historical and interrupted writes may retain files. Monitor disk usage.

## 查询和授权 / Query and access

- 参数见 fixtures/series/query.json。时间范围左闭右开，按 from 锚定秒桶，分组起点以 Unix 秒表示。矩形含边界，不跨日期变更线。zones 最多 32 个，重叠区分别计入，导出每条命中仅一次。统计按记录计算，不拆分跨桶的累计值。没有有效值时统计量为 null。查询最多 10,000 组，budget 为候选行上限，至多 5,000 万。超过预算直接停止。
- The typed plan filters the dataset, time, bounding box, metric and duration. Buckets start at the inclusive lower bound. The upper bound is exclusive. Overlapping rectangular zones contribute independently. Exports emit a matched input row once. Set version to reject intervening publications.
- 本地宿主使用 eonloci_session::series::Server 打开目录。宿主负责认证，再用 issue 分配用户、数据集和单次候选行预算。connect 返回只读 Client。describe、explain、query、cursor、next、export 和 replay 均检查授权。请求可用 AtomicBool 取消。revoke 等待已进入的请求退出，之后所有持同一凭据的会话均被拒绝，已交付的结果无法收回。重启后重新发放凭据。操作日志保存在 series.audit，需单独归档。Server::rebuild 允许已固定版本的读者继续查询。
- The embedded host authenticates users and issues in-memory capabilities. No network listener is enabled. Revocation applies to subsequent requests including cached cursor pages. The CLI is for local operators with filesystem access. Protect the database directory and audit log with operating system permissions.
- 智能体先调用 describe、explain，再执行查询并保存结果。ask 接受受控中英文指标词，范围和时间由请求文件提供。concept 可用于同义词匹配。词表 metric-lexicon-v1 支持降雨、气温、流量及对应英文同义词。未知概念或周期冲突要求澄清。精确过滤，不调用外部模型。This is a bounded bilingual vocabulary with exact filters. Free-form planning, approximate vectors and MCP are outside this release.

## 分块栅格 / Tiled grids

~~~powershell
& $cli --db $db series grid first fixtures/series/first.json
& $cli --db $db series grid last fixtures/series/last.json
& $cli --db $db series compare first last 0
~~~

EPSG:4326，按北至南逐行排列，最多 100 万像元，每块 4096 个，编号从 0 开始。以第一期像元中心在第二期做最近邻采样。类别比较返回是否变化，连续量返回后期减前期。无覆盖或缺测返回 null。样例期望 [false,true,null,true]。读取时会在内存中组装两期网格。

Use matching units and increasing timestamps. Sample the second grid at the first grid's cell centers. Results are change flags for classes and differences for continuous cells. Missing coverage stays null. Both grids are assembled in memory.

## 增量快照 / Incremental recovery

~~~powershell
$vault = "$db-points"
$point = & $cli --db $db series checkpoint $vault | ConvertFrom-Json
$stamp = $point.point.Substring(0,20)
& $cli --db $vault series recover "$db-copy" $stamp
& $cli --db "$db-copy" doctor --deep
& $cli --db "$db-copy" series verify "$db-result.json"
~~~

快照目录须独立于工作库。首次保存完整对象，后续重用相同内容。每次仍校验整个文件集。复制整个快照目录，禁止删改单个对象。恢复选择指定 Unix 纳秒时刻之前或当时最新的已完成快照。最大可能丢失量由两个成功快照间隔及异地复制延迟决定，无法恢复其间任意事务。工作库内文件、栅格和原降雨回执随快照恢复，外部导出、序列结果文件、审计日志及内存权限需另行管理。

Restore to a new directory from the last completed checkpoint at or before the supplied Unix nanosecond timestamp. Copy the entire vault. Recovery granularity depends on checkpoint frequency and off-site transfer lag. Keep exported results and audit logs separately.

升级前使用旧版备份，恢复到新目录后验证 doctor、原回执和代表查询。首次写入序列后勿用旧版处理该目录。回退用旧版恢复升级前备份，另行保存新增数据。Back up with the previous CLI, verify a separate restored copy and keep the original for rollback. Never open a series database with an older binary.
