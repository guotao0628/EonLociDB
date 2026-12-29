# EonLoci 中间件规划

与 Maps 合计九个开源中间件，自研代码统一采用 [Apache-2.0](../LICENSE)，已纳入[产品家族路线](POSITIONING.md)。优先建设 DB、Connect、Catalog、Maps 和 Compute。沿用 Rust 自研路线。名称暂定，具体排期未定。当前 P0 使用锁定的 Rust 依赖，未要求安装外部数据库或地图服务器。选型前按模块固定参考提交，记录接口、行为、测试和许可。

## 先用一个问题决定开发顺序

流域管理员收到雨量站记录和多期降雨栅格，希望查找同一小时的资料，计算各子流域面平均雨量，并在地图上查看结果和依据。现有[数据库规划](../ROADMAP.md)负责事务、时空查询与版本，[地图服务](MAP_SERVICE.md)负责发布和显示。缺少的是多源数据接入、跨数据集发现、可重复的计算及持续更新。

| 中间件 | GitHub 参考 | 第一项交付与边界 | 建议形态 |
| --- | --- | --- | --- |
| Connect 数据接入与转换 | [Re:Earth Flow](https://github.com/reearth/reearth-flow)、[Geozero](https://github.com/georust/geozero)、[GDAL](https://github.com/OSGeo/gdal) | 把站点 CSV、流域 GeoJSON、降雨 GeoTIFF 组织为一批，映射字段、单位和坐标，生成质量报告。调用已有导入事务 | 首先做 CLI 模块，持续采集时再启用常驻进程 |
| Catalog 时空资产目录 | [rustac](https://github.com/stac-utils/rustac)、[stac-fastapi](https://github.com/stac-utils/stac-fastapi)、[OpenLineage](https://github.com/OpenLineage/OpenLineage) | 按足迹、时间和波段发现资料，追踪输入、作业、成果。由数据库版本和 raster_asset 生成目录视图，影像优先映射 STAC | 首先做只读 API，跨库联合检索时再拆服务 |
| Compute 空间计算 | [Geo Engine](https://github.com/geo-engine/geoengine)、[GeoRust geo](https://github.com/georust/geo)、[OGC API Processes](https://github.com/opengeospatial/ogcapi-processes)、[pygeoapi](https://github.com/geopython/pygeoapi) | 注册可重复执行的分区统计、缓冲区和叠加分析，记录参数与算法版本。复用数据库几何谓词与任务运行时 | 首选独立工作进程，限制内存、CPU 和并发，避免大任务拖慢查询 |
| Events 实时事件与订阅 | [FROST-Server](https://github.com/FraunhoferIOSB/FROST-Server)、[Tile38](https://github.com/tidwall/tile38)、[NATS Server](https://github.com/nats-io/nats-server) | 观测订阅、窗口阈值、进入或离开围栏、事件回放。采集由 Connect 负责，事件基于已提交版本产生 | 有持续数据源和时延目标后启用，先做数据库事件表与消费游标 |
| Cube 遥感数据立方体 | [Open Data Cube](https://github.com/opendatacube/datacube-core)、[Geo Engine](https://github.com/geo-engine/geoengine) | 按时间、波段、网格对齐多期影像，计算月合成、变化量与有效像元比例 | Compute 算子包，复用 Catalog 与 Maps 的栅格读取库 |
| Exchange 批量数据交换 | [Arrow Rust](https://github.com/apache/arrow-rs)、[Iceberg Rust](https://github.com/apache/iceberg-rust) | 按授权快照导出列式数据和清单，校验行数、类型、空间参考与摘要 | 先做导出适配器，外部数据湖有明确互操作要求后再扩展 |
| Routing 路网分析 | [Valhalla](https://github.com/valhalla/valhalla) | 以固定路网版本计算巡检路线、服务区和等时圈，记录断路与限行条件 | 有路网数据和实际任务后再建立图索引与服务 |
| Scene 三维与点云发布 | [3D Tiles 规范](https://github.com/CesiumGS/3d-tiles)、[PotreeConverter](https://github.com/potree/PotreeConverter) | 分层细节、空间分块、点云预处理和按视域加载。分别评估两种格式的客户端兼容性 | Compute 负责离线转换，Maps 负责交付，按需独立扩容 |

## 第一条可验收流程

1. **Connect** 使用源摘要、映射版本与目标数据集生成幂等键。复用现有 7 行站点样例与 G0 栅格。验证同批重跑无重复、无效坐标拒绝发布、导入失败不改变当前版本。
2. **Catalog** 用流域范围与 16 时窗口查找影像，返回稳定资产 ID、时段、单位和版本。目录筛选、计数与资产读取采用同一权限。跨租户不得暴露足迹、数量或文件路径。
3. **Compute** 固定输入版本、处理范围、算法版本和缺测策略。先取 G0 全幅 2×2 栅格做算术均值测试。有效值为 0、40、32，期望均值 24 mm，有效像元占 75%。四个像元全部缺测时返回无有效数据。真实面平均另用等面积坐标与像元覆盖面积加权，单列有效面积比例，禁止直接套用经纬度网格算术均值。
4. **Maps** 发布派生结果，保留计算任务与原始资产引用。换版后旧任务仍能按旧输入复查。撤权后禁止通过成图缓存或派生数据绕过授权。
5. **Events 可选扩展** 用重复、迟到和修订记录回放。使用规则版本、对象和时间窗标识事件，重投按事件 ID 去重，修订产生关联更正。先写入本地事件记录，外部通知另行配置。

## 工程取舍

- 数据库 P0 期间先定义 Connect 和 Catalog 的最小输入输出，以夹具测试。持久化和快照可用后完成真实导入与检索。运行时具备任务租约、取消和限额后接入 Compute。
- 共用身份、权限、版本、审计、任务 ID 和 MCP 入口。只有需要独立扩容、隔离故障或常驻连接时才增加进程。地图缓存继续归 Maps。通用消息代理、对象存储和集群调度器暂不自研。
- 重计算任务使用有期限的受限读取权限，输出先写暂存区，由应用层复核权限再发布。重复提交、工作进程中断、取消和权限撤销都要验证无半成品发布。
- 首轮只验收一条端到端流程，记录每阶段耗时、峰值内存、输入输出数量及失败原因。是否拆分、并行化或增加新服务由测量结果和实际用户场景决定。
