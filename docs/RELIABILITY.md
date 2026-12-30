# EonLociDB v0.1.3 恢复与运维手册 · Recovery guide

适用单机、单用户、可信目录。数据页仍为格式 1，目录模式仍为 1。新目录可包含 removed 版本集合。保留原始输入与独立备份，回退请用原程序和升级前的备份。不要用旧程序改写新库或清单备份。

## 备份、恢复与升级

以下命令在仓库根目录的 PowerShell 7 执行，假定已有 data/local 数据库。为每一次备份和试恢复选择尚不存在的目录，父目录应已存在。每步检查退出状态，任一步失败都停止切换。

~~~powershell
$ErrorActionPreference = 'Stop'
$cli = './target/release/eonloci-cli.exe'
function Invoke-CheckedDatabase([string[]]$Arguments) {
    $result = & $cli @Arguments
    if ($LASTEXITCODE) { throw "Database command failed ($LASTEXITCODE)" }
    $result | ConvertFrom-Json
}
Invoke-CheckedDatabase @('--db','data/local','doctor','--deep')
Invoke-CheckedDatabase @('--db','data/local','backup','data/image-013')
Invoke-CheckedDatabase @('--db','data/image-013','doctor','--deep')
Invoke-CheckedDatabase @('--db','data/image-013','restore','data/recovered-013')
Invoke-CheckedDatabase @('--db','data/recovered-013','doctor','--deep')
Invoke-CheckedDatabase @('--db','data/recovered-013','catalog')
~~~

- 用 `verify RECEIPT` 重放有权限的代表回执，对照归档版本与原查询后才切换。不要把备份当成工作库。新版备份包含 backup.json，核验库标识、代次、六个主体文件及所有 .receipt 文件的长度和 SHA-256。清单只检测不一致，不证明来源可信。锁、临时文件和其他用户文件不属于备份。
- 备份和恢复先在目标同级临时目录复制、校验并打开副本，最后重命名。中断可能留下 .eon-transfer- 临时目录。先核对进程和原库，不把临时目录用作工作库。目标已存在时拒绝覆盖。发布后的目录同步失败也可能留下完整目标，需独立复核。
- 旧版先停写、完成正常恢复、用旧版 backup 并保留独立清单。确认来源确为旧备份后，运行 `--db OLD_IMAGE restore FRESH_DIR --legacy`。仅核验现存文件，返回 verified=false、scope=legacy_files_only。新清单存在时无法用该选项跳过校验。新版清单丢失时应从可信副本重新取得。旧备份中的 WAL 必须为空。
- 工作库没有历史清单，深检明确返回 unknown_without_manifest。对备份镜像返回 verified。两者均检查实际存在的回执结构、版本、撤权和分页到期状态。游标超时不禁止独立 verify。深检不重算每条查询，也无法从现存文件推断历史遗失的回执。常规打开仍可能执行已提交日志恢复。
- 单槽缺失或校验无效时，另一槽须通过代次、完整数据及空 WAL 检查，才可降级读取。doctor 返回 degraded=true 时停止写入，使用 reader 导出可验证数据，再从完整备份恢复。双槽失效、外库、读权限错误或代次冲突时不要手工拼接。初始化出现 INIT_INCOMPLETE 时在原创建目录重新执行 init，禁止自行添加 .initializing 标记。
- 文件内容在交付前同步。Unix 还显式同步目录，Windows 不提供相同的目录同步保证。故障注入只模拟进程中断和特定 I/O 失败，未验证物理断电。

## 暂存、删除和时间查询

管理员运行 `staged` 查看版本、父版本、批次、逻辑字节与 parent_conflict。确认数据不再需要后用 `discard VERSION` 撤销未发布版本。逻辑字节不等于物理可回收空间。已发布非当前版本仍使用 `drop-version VERSION`。两种操作均保留批次与版本标识，重复删除返回 VERSION_GONE。同一已删除批次重导返回 BATCH_REMOVED_USE_NEW_BATCH_AND_VERSION。重新导入请换用新版本、新批次及正确父版本。旧库缺少明确删除记录时深检列为 legacy_missing_or_deleted，需对照归档。

SQL 推荐使用 `observed_at >= $4 AND period_end <= $5`。16 时开始的一小时累计值可进入 16–17 时窗口，不能进入 15:30–16:30 窗口。旧模板 `observed_at < $5` 仍按完整累计区间处理，JSON 输出说明 time_semantics。复算摘要不含该提示。CSV 沿用原列格式。

## 预算与故障处置

| 变量 | 默认上限 | 作用 |
|---|---:|---|
| EONLOCI_INPUT_BYTES | 134217728 | 批次内约定文件名的合计字节，单文件仍限 64 MiB |
| EONLOCI_IMPORT_BYTES | 2147483648 | 估算输入、解码、排序、观测与栅格开销，不保证进程峰值 |
| EONLOCI_WRITE_BYTES | 268435456 | 完整提交编码页集字节，最低 8192 |

变量仅可调低。批次输入目录须保持不变。预算不包含同时驻留的全部历史版本、操作系统缓存或所有临时副本。写入和复制前按文件系统可用空间保守检查，磁盘可用量可能随其他进程变化。空间不足时保留原目录和日志，腾出空间后重开并深检，按批次查询结果决定是否重试。禁止删除 WAL。诊断前保留原始副本。

## v0.1.3 验收索引

| 任务 | 核对重点 |
|---|---|
| P0-01、02 | verified_transfer_and_legacy_scope、interrupted_delivery_and_write_errors 检查清单、兼容范围、失败隔离和重试 |
| P0-03 | single_metadata_mirror_is_diagnostic_only 覆盖两槽分别缺失、截断、双槽失效和日志冲突 |
| P0-04、05 | stale_batch_and_conflicting_stages 检查父版本冲突、撤销权限、删除重导、回执与新批次 |
| P0-06 | explicitly_contained_periods 比较新旧模板、错位窗口、端点、时区和跨日 |
| P0-07 | doctor --deep 检查目录引用、批次、行号、块摘要、索引和回执分类 |
| P0-08 | 调试构建的初始化、日志、回执、复制与交付故障测试，另有完整及增量提交中断矩阵 |
| P0-09 | bounded_import_never_changes_generation、transaction_limits 检查限额及原库代次 |
| P0-10 | every_page_at_block_boundaries 核对六个边界规模、四种计划及多页结果。执行 scripts/check.ps1 -Full、Release 工作区测试与升级演练 |

## English summary

Keep reproducible inputs. Run `doctor --deep`, then `backup IMAGE`. Use the image as the source of `restore NEW_DIR`, check the restored catalog and replay known receipt IDs before switching. Images carry a SHA-256 inventory and require a fresh target. Use `--legacy` only for independently identified older images. Their receipt completeness is unknown. Roll back using the original program and pre-upgrade backup. A degraded store permits diagnostic reads only. Administrators can inspect pending batches with `staged` and abandon a pending version with `discard VERSION`. Reuse neither removed batch IDs nor version IDs. Hourly SQL requires full interval containment. Memory budgets are estimates. Physical power loss has not been tested.
