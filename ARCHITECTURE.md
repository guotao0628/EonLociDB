# EonLociDB 产品架构

## 当前实现

Cargo workspace 采用 Rust 2024。eonloci-domain 提供无存储依赖的空间范围、时间和阈值筛选。eonloci-cli 的 example 子命令读取内置合成样本。这个矩形筛选器仅用来定义预期结果。

## 计划边界

| 层次 | 职责与验证目标 |
| --- | --- |
| domain / contracts | 描述观测 ID、几何与 SRID、带时区的时间、量纲、来源及错误。 |
| storage / geodata | 通过 SQL 访问独立部署的 PostgreSQL、PostGIS 和 pgvector。使用参数化查询，验证边界包含和时间窗口。 |
| application / runtime | 统一会话授权、资源限制、取消、审计和结果追溯。 |
| EonLoci CLI / daemon | 批处理与服务进程共用应用层，避免在接口中重复实现查询语义。 |
| EonLoci MCP | 工具接口仅向已授权的数据集发起受限查询。 |
| EonLoci Studio | Rust GPUI 桌面客户端，地图、时间轴和结果表联动。 |

## 首次开放条件

1. 在测试数据库上复现官网样例。对比 Rust 与 SQL 的结果 ID、单位和时间，覆盖边界、NULL、跨时区和无效几何。
2. 从空环境验证安装、迁移、备份与还原。发布安装文档、兼容版本和已知限制。
3. 对锁定依赖、二进制、数据和图形资产逐项核实许可。复核密钥与敏感数据。未经确认不分发第三方数据库二进制。
4. 产品版本独立于官网版本。公开时更新官网链接、发行说明和校验值。
