# EonLociDB v0.2.0 · 本地查询和运维

适用于可信、单用户的本地数据库。数据页格式 1、目录模式 1。保留原始数据和升级前独立备份。本文说明源码行为，历史下载和历史性能记录仅适用于各自版本。

## 一次可复查的查询

在仓库根目录运行以下 PowerShell 示例。示例创建独立目录，任何一步退出码非零都应停止。需预先构建 Release CLI。

~~~powershell
$cli = './target/release/eonloci-cli.exe'
$root = Join-Path 'target' ('session-' + [guid]::NewGuid())
$db = Join-Path $root 'db'
$q = 'fixtures/rain/query.json'
function Invoke-LocalDatabase([string[]]$Arguments) {
    $json = & $cli --db $db @Arguments
    if ($LASTEXITCODE) { throw "Database command failed ($LASTEXITCODE)" }
    $json | ConvertFrom-Json
}
Invoke-LocalDatabase @('init')
$batch = Invoke-LocalDatabase @('import','fixtures/rain')
Invoke-LocalDatabase @('publish',$batch.version_id)
$page = Invoke-LocalDatabase @('query',$q,'--plan','auto')
$page.rows
$page.stats.execution
Invoke-LocalDatabase @('verify',$page.receipt_id)
Invoke-LocalDatabase @('export',$q,(Join-Path $root 'rain.csv'),'10000')
Invoke-LocalDatabase @('export',$q,(Join-Path $root 'rain.geojson'),'10000')
~~~

原样例按顺序返回 B、C，范围内缺测 1 条。分页时用 next_cursor 调用 next，直至 truncated 为 false。读取旧回执仍使用原偏移。新回执记录观察时间、站点及观测编号组成的最后一个排序键，重放时使用原页下界。SQL 投影即使省略排序键也可续页。当前实现每页重新精确统计命中和缺测，深分页减少保留的行数，仍可能重复读页。

## 查询路径和性能口径

- 默认计划 both。可指定 scan、time、space、both 或 auto。小版本载入观测后按可用索引查询。超过 256 条观测且含摘要的版本按块读取。auto 比较时间、空间及交集预计命中块数。若无法跳块则扫描。时间有序时可按每 16 块的首尾时间跳过整组。
- 历史区域仅在有效期覆盖整个窗口时使用区域包围盒并集预筛，精确判断仍按每条观测的有效边界进行。有效期缺口保留 REGION_GAP。时间窗口须容纳完整小时累计时段。
- 对大版本，普通分页扫描逐行解码并只保留指定页长的有序候选。目录、摘要、块区间、站点、区域、栅格和页缓存仍占内存。旧偏移分页、管理命令和全量会话的内存特征不同。
- stats.execution 给出请求与实际计划、降级原因、摘要大小、选中块数、分组跳过数、候选行上限、逻辑访问及页缓存未命中加载数。page_loads × 8192 表示页加载量，系统缓存与预读会使实际磁盘读量不同。read_decode_other_us 是扣除元数据、访问、过滤和排序后的剩余时间。
- stats.open_us 统计从启动打开阶段到查询调度前的用时，stats.receipt_us 覆盖回执处理，before_output_us 截止输出前。设置 EONLOCI_TIMING=1 时另在标准错误输出 JSON 序列化及写出时间、命令总时间，单位微秒。进程启动成本须从外部计时。

## 导入、布局和写入

| 设置 | 取值和含义 |
|---|---|
| EONLOCI_SORT_ROWS | 1–65536，默认 65536。超出缓冲后创建临时排序段，最多 24 路归并。过小会增加临时写入 |
| EONLOCI_LAYOUT | time 默认按时间和原行序排列。spatial 在同一时刻按经度、纬度和原行序聚簇。对新批次生效 |
| EONLOCI_BLOCK_ROWS | 64、128、256、512、1024，默认 256。大版本记录实际块长，重开与重建读取该值 |
| EONLOCI_BUFFER_PAGES | 1–4096，默认 32 帧。每帧 8192 字节，进程退出后缓存释放 |

观测 CSV 在读取时同步校验与计算摘要。变更排序段大小或布局不更改源行号、批次摘要和查询顺序。spill_bytes 为排序段累计写入量。全局去重集合、事务记录和编码页集仍驻留内存。单文件 64 MiB、批次默认 128 MiB、事务页集 256 MiB。导入前应确认临时目录和目标盘空间。dry-run 为校验流程，还会还原完整样例对象。

格式 1 的目录快速路径复用最多 512 页尾部数据，减少检查点重复读取。发布与切换报告 source_bytes、syncs、wal_bytes 和 data_bytes_written。source_bytes 仅统计提交算法处理的源页字节，不含目录定位、目标槽比较和文件系统放大。首次填充或布局变化仍可能完整写入。已提交日志先分段校验再逐页重放，未提交尾部仍按原规则检查。备份在交付前逐页检查副本。

## 回执与导出

- 分页游标有效 15 分钟。过期后仍可在原版本、角色及授权策略有效时通过 verify 复算。撤权、删除版本和清除回执会限制复算。
- 管理员使用 receipts 查看文件统计和按过期后 30 天计算的候选数。retain ID 保护独立回执，unretain ID 解除保护。备份包含保护标记。保护不延长游标，不阻止历史版本被删除。
- prune DAYS 只预览。核对已备份的待清理范围后，再按实际需要显式加入 --apply。DAYS 从游标到期时间算起。未到期、受保护及旧目录内嵌回执不清除。逐文件删除，中断后应重新预览。默认没有后台清理。
- query --csv 仅写当前页，范围、版本、总命中、输出量与截断信息写入标准错误。geojson 按页输出，map 拒绝截断结果。export QUERY FILE MAX_ROWS 支持 .csv 和 .geojson，忽略请求页长，固定版本分批写入。超过行数上限或目标已存在时报错。临时文件完成同步后才交付，强制中断后请检查临时目录。
- EPSG:4326 矩形包含边界。经度跨越日期变更线的反向矩形和跨线多边形须拆分。区域洞内部排除、边界包含。栅格西、北边界包含，东、南边界排除。零值保留，NoData 对应空值，覆盖范围外返回 OUTSIDE_RASTER。地图要求时段一致，时间不符返回 MISSING_FRAME。

## 嵌入会话与升级

工作区的 eonloci_session 库和 CLI 使用同一套导入、发布、查询和回执实现。Db::open 的 partial 参数为 true 时用于按页查询，写入和共享内存快照使用 false。一个写操作对应一次持久提交。操作失败后丢弃该会话并重新打开，再按批次和版本确认结果。多条命令不构成组合事务。

Readers 供同一可信进程内的读线程共享不可变快照。单写者负责在发布、切换、撤权后调用 refresh。已取得的旧快照保持有效，直到最后一个引用释放。需要即时撤销的服务不能将此接口用作权限边界。多进程同时打开仍使用独占锁，忙时返回 DATABASE_BUSY。

升级前停写并保留原程序和独立备份。v0.1.3 的带清单备份直接使用 restore DEST。只有确认来自更早版本且原本没有清单的镜像才使用 --legacy。先在新目录运行 doctor --deep、catalog、verify，再切换工作目录。新版回执和非默认块长不能由旧版可靠解释。回退使用升级前备份另行恢复，保留新写入的原始批次。

## 可重复检查

~~~powershell
./scripts/check.ps1 -Full
cargo test --release --locked --offline --workspace
cargo run --release --locked --offline --example session_bench -- $db $q
cargo run --release --locked --offline --example endurance -- $cli 86400 90
~~~

session_bench 分别预热扫描与自动计划后各测 30 次，记录分位数、摘要与加载量。endurance 使用临时目录交替切换两个版本，每轮重试同一批次、查询、备份、还原并复算，第二个参数为秒数，第三个参数为周期间隔秒数。它验证单机间歇负载，不代表持续满载、硬件断电或多进程并发能力。

## English quick reference

Use the same CLI as in the example above. Choose `--plan auto` for block selection, inspect `stats.execution` and use the returned cursor for the next page. Use `export QUERY FILE MAX_ROWS` for a bounded, complete CSV or GeoJSON export. Preview receipt cleanup with `prune DAYS` and protect required receipts with `retain ID`. Keep the original input and pre-upgrade backup. Restore v0.1.3 images into a fresh directory and verify known receipts before switching. Never use an older writer on the upgraded store. Shared readers are in-process snapshots, with explicit refresh by the writer. The database still requires an exclusive process lock.
