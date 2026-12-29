# 数据模型、查询与接口契约

[架构](../ARCHITECTURE.md) · [验收](DELIVERY.md) · 设计草案 v1，尚无可调用服务。示例是未来契约测试的输入。

下表的 SQL 类型名仅描述语义。时间在内核使用 UTC 微秒整数并保留原偏移；几何编码携带类型、坐标轴和 SRID。下文 SQL 用于表达预期行为，不要求安装 PostgreSQL、PostGIS 或 pgvector。

## 1. 数据模型

业务表以 tenant_id 分区授权，标识使用 UUID，时间使用 timestamptz。下表省略各表共有的 tenant_id。父子引用包含租户以及所需的 dataset_id、version_id，禁止仅凭裸 ID 跨数据集关联。

| 阶段 / 表 | 主键或唯一键（均加租户） | 关键字段、约束与索引 |
| --- | --- | --- |
| P0 dataset | dataset_id | name、current_version、schema_rev、owner、retention。当前版本须属于该数据集 |
| P0 dataset_version | dataset_id + version_id | parent_version、state、created_at、published_at、source_digest、mapping_rev、source_srid、unit、row_count。发布后内容冻结 |
| P0 ingest_batch | dataset_id + idempotency_key | input_digest、version_id、state、accepted、rejected、missing、error_ref。同键同输入复用，同键异输入冲突 |
| P0 station | dataset_id + version_id + station_id | geom geometry(Point,4326)，R-tree(geom)。迁站生成新版本，观测保留采样时位置 |
| P0 region_revision | dataset_id + version_id + region_id + revision | geom geometry(MultiPolygon,4326)、valid_from、valid_until，R-tree(geom)。同一快照同一区域的有效期不得重叠，发布前在数据集锁下核验 |
| P0 source_record | dataset_id + source_id | 源记录稳定标识，跨快照复用。快照内引用唯一；更正创建新观测修订，历史值不改 |
| P0 observation | dataset_id + version_id + observation_id | station_id、batch_id、source_id、metric、unit、observed_at、period_end、available_at、geom geometry(Point,4326)、rain_mm、quality、source_row。R-tree(geom)，B+ tree(dataset_id,version_id,observed_at,observation_id) 前加租户 |
| P0 receipt | receipt_id | request_id、subject、version_id、policy_rev、plan_rev、query_digest、result_digest、status、row_count、elapsed_ms。受控保存重放参数，不在普通日志存原始几何 |
| P1 membership / grant | subject + scope + action | 数据集范围、角色、到期与撤销时间、revision。默认拒绝，目录和统计同权 |
| P1 inspection_ticket | dataset_id + version_id + ticket_id | occurred_at、geom、body、source_id、可见字段。向量引用改为关联类型明确的工单外键，禁止跨表混用 ID |
| P1 embedding_profile / embedding | profile_id；profile_id + version_id + dataset_id + ticket_id | 固定模型修订、维度、距离度量、文本预处理版本。每个维度单独建物理列或表，服务端白名单映射 |
| P1 job / job_event | job_id；job_id + seq | kind、owner、input_version、state、lease_until、attempt、fence、cancel_requested、result_ref。状态更新与事件同事务 |
| P2 memory / evidence_link | memory_id；memory_id + evidence_id | scope、kind、valid_from/to、expires_at、review_state、evidence_id。证据引用版本与来源行 |
| G0 raster_asset | dataset_id + version_id + asset_id + revision | 受控对象键、足迹、时段、摘要、许可、CRS、仿射变换、宽高、波段、单位及 NoData，见[地图中间件契约](MAP_SERVICE.md) |
| P2 trajectory_sample / asset_ref | track_id + at + seq；asset_id + revision | 有序点、断点标记；点云等资产的受控对象键、足迹、时间、摘要和许可 |

**观测约定**：记录的 observed_at 是累计窗口起点，P0 降雨量对应一小时累计值，单位 mm。available_at 是系统获知该记录的时间，与版本发布时间分离。雨量采用定点数，可缺测，不允许负数、非有限值或未说明的精度损失。quality=missing 时值必须为空，真实 0 为有效量。默认不插值。缺测数只统计在区域、版本和时间约束内的授权记录，不能用无结果推断降雨为零。

**坐标约定**：GeoJSON 入口使用经度在前、纬度在后。P0 接受声明为 EPSG:4326 的点、矩形及有效区域多边形（含孔洞）。其他投影、反向边界和跨日界线请求返回明确错误。P1 支持经验证的坐标转换，跨日界线先切分去重。距离筛选使用 geography 米制或审定投影，禁止用经纬度差当米。保留输入 SRID、转换流水线和修订。无效几何默认拒绝。

## 2. 基准与可执行语义

保留已有单日整数网格样例。数据库对照夹具为合成映射，明确令 lon=110+x/100、lat=30+y/100，以十进制定点构造，再生成几何。其目的仅是把边界测试映射到合法经纬度，不代表地理坐标转换。模拟日期取 2026-01-01，时区 +08:00，B 的另一条记录起点为 12:00。统一使用半开时间窗口，闭合空间边界和严格数值阈值。

| 来源行 | 网格 | 本地整点 | mm | 预期 |
| --- | --- | --- | --- | --- |
| 1 A | 1,5 | 16 | 29 | 低于阈值 |
| 2 B | 5,5 | 16 | 46 | 命中 |
| 3 C | 10,4 | 16 | 32 | 命中，东边界 |
| 4 D | 11,5 | 16 | 50 | 区外 |
| 5 E | 3,8 | 16 | 30 | 等于阈值 |
| 6 F | 4,3 | 16 | NULL | 缺测计数 1 |
| 7 B | 5,5 | 12 | 37 | 时间窗外 |

### 请求示例

下例包含用于夹具的固定 UUID。身份、预算上限和策略修订由执行端绑定。坐标数组依次为西、南、东、北。

```json
{
  "schema": "eonloci.query.v1",
  "dataset_id": "00000000-0000-4000-8000-000000000001",
  "version_id": "00000000-0000-4000-8000-000000000002",
  "area": {"srid": 4326, "bbox": [110, 30, 110.1, 30.1]},
  "time": {"from": "2026-01-01T16:00:00+08:00", "until": "2026-01-01T17:00:00+08:00"},
  "period_seconds": 3600,
  "filter": {"field": "rain_mm", "op": "gt", "value": 30},
  "limit": 100
}
```

### 参数化查询模板

```sql
SELECT observation_id, station_id, observed_at, rain_mm, source_row
FROM observation
WHERE tenant_id = $1 AND dataset_id = $2 AND version_id = $3
  AND observed_at >= $4 AND observed_at < $5 AND period_end <= $5
  AND metric = 'rain' AND unit = 'mm' AND period_end = observed_at + interval '1 hour'
  AND ST_Covers(ST_MakeEnvelope($6,$7,$8,$9,4326), geom)
  AND quality = 'valid' AND rain_mm > $10
ORDER BY observed_at, station_id, observation_id
LIMIT $11;
```

上述 SQL 仅作语义参考，由 Rust 原生执行器执行等价计划，无需外部 SQL 服务。模板展示矩形加一小时累计值的第一页筛选逻辑。area 也可仅给 region_id，此时改用同租户、同数据版本的 region_revision，按 valid_from <= observed_at < valid_until 选取（空结束表示持续），以 ST_Covers(区域, 观测点) 精筛。未覆盖的时段明确报告缺口。回执按观测附区域修订号。不能用当前边界解释历史事件。执行前在同一一致性快照中验证主体和已发布版本。绑定 $11 为受限页长加一，探测下一页。缺测统计复用同一范围并去掉数值阈值，单独计数。后续页增加 (observed_at,station_id,observation_id) 的字典序严格下界，禁止客户端拼接字段、排序或表达式。所有排序列非空。P1 引入 as_of 后同时约束 published_at 和 available_at 不晚于 as_of。

### 结果投影与回执

```json
{
  "rows": [
    {"station_id":"B","observed_at":"2026-01-01T08:00:00Z","rain_mm":46,"source_row":2},
    {"station_id":"C","observed_at":"2026-01-01T08:00:00Z","rain_mm":32,"source_row":3}
  ],
  "missing_in_scope":1,
  "next_cursor":null,
  "mode":"exact",
  "truncated":false
}
```

完整响应还包括 period_end、schema、request_id、receipt_id、dataset_id、version_id、units、warnings 及每行 observation_id。游标为仅服务端可解释的随机引用，关联主体、版本、策略修订、过滤摘要、排序末键和过期时间。过期或参数不符须重新查询。结果摘要按 UTC、固定精度、稳定字段与记录顺序生成，排除请求 ID 与耗时。回放时重新授权，版本被删除返回 VERSION_GONE，不自动替换为最新版。近似检索保留当时的实际结果与索引修订，重新执行只做差异比较。

## 3. 调用面与兼容性

| 阶段 | CLI 或桌面意图 | HTTP v1（P1 起） | MCP 工具 | 权限 |
| --- | --- | --- | --- | --- |
| P0 | doctor / migrate | 无远程迁移 | 不暴露 | 环境检查 / 独立管理员 |
| P0 | import / publish | 暂只允许本地管理员执行 | 不暴露 | dataset.write / publish |
| P0 | catalog / describe | GET /v1/datasets，GET /v1/datasets/{id} | datasets_list、dataset_describe | dataset.read |
| P0 | query | POST /v1/query | observations_query | dataset.read |
| P0 | verify | GET /v1/receipts/{id} | receipt_get | receipt.read 且仍有源数据权限 |
| P1 | job status / cancel | GET /v1/jobs/{id}，POST /v1/jobs/{id}/cancel | 首批不暴露 | 所有者或授权管理员 |
| P1 | search | POST /v1/search | semantic_search（独立开关） | dataset.read + semantic.use |
| P2 | memory add / recall | POST /v1/memories、/v1/memories/search | 先只开放 memory_recall | memory.write 或 memory.read，另核证据 |

CLI 默认输出人类可读结果，--json 的 stdout 只输出契约，诊断写 stderr。HTTP 与 MCP 只转换传输格式。未知输入字段拒绝，响应可加可选字段，变更单位、默认边界和字段含义需新主版本及升级夹具。写入请求要求幂等键。远程长查询超出同步预算时仅在明确请求异步模式后创建任务。

| 错误族 | HTTP / CLI 退出码 | 客户端行为 |
| --- | --- | --- |
| INVALID_INPUT、BAD_SRID、BAD_TIME | 400 / 2 | 展示字段与允许范围，修正后再提交 |
| UNAUTHENTICATED、DENIED | 401 或 403 / 3 | 更新身份或申请权限。对隐藏对象统一外显 404 |
| VERSION_CONFLICT、CURSOR_STALE | 409 / 4 | 重新获取版本或重新分页 |
| VERSION_GONE | 410 / 4 | 只对获准查看历史的主体返回失效说明 |
| QUOTA、TIMEOUT、CANCELLED | 429、504、409 / 5 | 明示结果不完整，缩小范围或等待，取消不自动重试 |
| STORAGE_UNAVAILABLE、MODEL_UNAVAILABLE | 503 / 6 | 受限重试只读请求，写入先查回执 |

## 4. 一致性与作业

作业从 queued 到 running，终态为 succeeded、failed 或 cancelled。排队时可直接取消；执行时先置取消标志，工作者在提交前锁行核对标志和租约代次。完成与取消只允许一个终态生效。超时租约经核查结果后才能重新排队，旧工作者不可提交。初始策略为最多三次执行，仅重试短暂依赖故障。输出先写临时对象，成功事务才发布结果引用。后台清理失效对象，永不删除已发布引用。

**向量约定**：请求指定文本或向量之一、profile、k、允许的执行模式和硬条件；输出记录模型修订、距离、候选数、实际模式和不足原因。初期采用余弦距离升序，ID 破同分。拒绝维度错误、非有限数和零向量。不同模型空间不得直接比较。模型迁移旁建、双读核验、切活动配置，旧索引保留到回滚窗口结束。

## 5. 地块历史与证据

P2 增加 parcel_lineage(parent_revision, child_revision, change_kind, effective_at, source_id)。每条边引用同一租户内可核查的区域修订，要求时间前进、禁止环。拆分为一对多，合并为多对一，同名和空间重叠不能单独证明沿革。以本次巡查开始时刻为严格上界，先追踪授权的历史分支，再筛选各事件发生时有效的边界与可见证据。按观测时刻倒序、ID 升序。无唯一关系时返回 ambiguous 和候选分支，未授权分支不显示。晚到记录只能在其可用时刻之后影响 as_of 结果。

## 6. 实现依据

- [PostGIS ST_Covers](https://postgis.net/docs/ST_Covers.html) 与 [ST_Transform](https://postgis.net/docs/ST_Transform.html) 说明边界包含和真实坐标转换。
- [PostgreSQL 事务隔离](https://www.postgresql.org/docs/current/transaction-iso.html) 与 [行级安全](https://www.postgresql.org/docs/current/ddl-rowsecurity.html) 支撑快照和运行角色设计。
- [pgvector](https://github.com/pgvector/pgvector) 说明精确、近似检索、条件过滤与迭代扫描。具体能力按最终锁定版本验证。
