# 预发布版开发库迁移

开发期间需要保留本机 SQLite 数据时，手动运行 `migrate-db`。Kith 不会在启动、安装或打包时调用它。配置文件和其他落盘数据不在处理范围内。

在仓库根目录执行。需要支持 FTS5 和 trigram 的 SQLite 命令行工具，Windows 用 `sqlite3.exe`。macOS 和 Linux 正式执行时还需要 `lsof`。

| 平台               | 在副本上预演                     | 预演通过后更新原库                       |
| ------------------ | -------------------------------- | ---------------------------------------- |
| macOS、Linux       | `bash scripts/dev/migrate-db.sh` | `bash scripts/dev/migrate-db.sh --apply` |
| Windows PowerShell | `.\scripts\dev\migrate-db.ps1`   | `.\scripts\dev\migrate-db.ps1 -Apply`    |

先确认输出的数据库路径和预演结果。正式执行前退出 Kith，停止使用该库的 kithd。安装了用户服务时可用 `kith service stop`。路径遵循[数据目录规则](../../docs/data-model.md)。如果服务单独指定了路径，用 `bash scripts/dev/migrate-db.sh --preview /path/to/kith.db` 或 `.\scripts\dev\migrate-db.ps1 -Database 'D:\Kith\database\kith.db'` 指定数据库。正式执行时也要传入相同路径。

每次运行都会在数据库旁新建独立目录。`original.db` 是迁移前的完整备份，`preview.db` 是预演副本。备份含会话等私有数据，请妥善保管。正式执行会重新备份、预演，再在原库事务中运行同样的步骤。需要恢复时，先停用数据库，将当前库和同名的 `-wal`、`-shm` 文件一起移到其他目录，再把备份的 `original.db` 复制回原路径并改名为 `kith.db`，使用匹配旧结构的程序启动。

## 开发时新增迁移

1. 照常原地修改 [0001_init.sql](../../crates/kith-store/migrations/0001_init.sql)。需要保留旧开发库时，在 `scripts/dev/migrations/` 增加下一个编号的 SQL 文件，明确哪些数据要转换或保留。不要在步骤内自行提交事务。
2. 在 [run.sql](migrations/run.sql) 的结构比较之前追加一组 `.once`、`SELECT CASE` 和 `.read`。根据当前库的结构或数据判断是否适用，输出固定脚本名。每步都能看到上一步的结果。已迁移的库应跳过该步。应用版本号和 `schema_migrations` 中的 `0001_init` 无法区分同一版本内的不同开发库。
3. 用旧库预演，检查要保留的数据，再对预演副本重复预演，确认不会重复转换。缺少步骤或有未知结构时，脚本会列出与新库不一致的对象并中止。比较使用 SQLite 保存的建表、索引、视图和触发器 SQL，仅忽略回车符，格式差异也可能导致中止。

首个步骤 [001-memory-status.sql](migrations/001-memory-status.sql) 将待审核记忆归档，保留原有生效和归档状态，移除 `confirmed_at` 并重建全文索引。历史确认时间保留在备份中。
