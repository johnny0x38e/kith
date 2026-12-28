# K-181：Windows 网络强制与重解析点加固

> 状态：已实现（2026-12-25）。结论去向：[`architecture.md`](../architecture.md) §7.6、[`research/os-sandbox.md`](os-sandbox.md)、[`TASKS.md`](../plan/TASKS.md) K-181。

日期：2026-12-25（Asia/Singapore）。

## 问题

K-099 用 `WRITE_RESTRICTED` 令牌限制写入，只给可写根授予合成 SID 的写入 ACE。留下两个缺口：

1. **网络不强制**：不提升权限时做不到过滤，状态写 `network not enforced`。
2. **重解析点逃逸**：写入 ACE 是可继承的，`SetNamedSecurityInfoW` 会把它传播给已有的子对象，
   传播时跟随符号链接和目录 junction（NTFS 重解析点）。可写根里如果有一个指向根外的链接，
   它的目标就会拿到 ACE，受限进程也就能在可写根之外写入，绕过「只写可写根」。

## 实现

### 网络：保持现状

不提升权限时没有官方支持的过滤器：WFP 需要管理员或服务，AppContainer 会改变令牌与网络身份
且与现有 restricted token 方案不兼容，Job Object 不提供网络过滤。Codex 的 Windows 沙箱用
专用沙箱用户 + 防火墙实现网络限制，需要提升权限（provisioning），不满足 K-181「不提升权限」
的前提。

结论：保持 `network not enforced`，状态行不改、不声称已限制；联网命令仍由 Auto 分类器或审批
把关。以后若要强制网络，需要单独立项（提权、服务或自定义防火墙）。

### 重解析点：helper 赋权前扫描并拒绝

- `crates/kith-sandbox/src/reparse.rs` 的 `find_escaping_link` 递归扫描每个可写根：
  `std::fs::read_dir` + `std::fs::symlink_metadata`，遇到符号链接就解析目标，看它是否落在
  任一可写根（`canonicalize` 后比较）。不落任何可写根就返回该路径。`canonicalize` 失败分两种
  处理：真挂空的链接按 `read_link` 词法解析判断（指向根内才放行），指向根外——包括暂时
  不可达的 UNC junction——一律报告，不能因目标离线就放行。
- Windows 的 `FileType::is_symlink` 同时覆盖符号链接（`IO_REPARSE_TAG_SYMLINK`）和目录 junction
  （`IO_REPARSE_TAG_MOUNT_POINT`），所以不需要另外判断 reparse tag；扫描用可移植的 `std`
  接口，测试在 Linux 上也能跑。
- 扫描 fail-closed：读不了某个子目录、条目 `symlink_metadata` 出错（条目在扫描中途消失
  除外）、超过 64 层嵌套、或没有任何根能规范化时都返回错误、拒绝启动；错误保留原始
  `ErrorKind` 以便定位。根自身先解析再判包含，故根自身是 junction 时按解析后目标判断。
- Windows 不再把共享的 `%TEMP%` 加入可写根，也不再跳过临时目录扫描。改为使用 Kith 私有临时目录（`<KITH_HOME>/tmp`，无 `KITH_HOME` 时回退到 `%TEMP%\kith-sandbox-tmp`）：
    - 该目录作为唯一可写临时目录纳入 `writable_roots`，与其他可写根一起接受 `find_escaping_link` 全量扫描；
    - `windows.rs` 在启动子进程时通过 `CREATE_UNICODE_ENVIRONMENT` 将子进程的 `TEMP` 与 `TMP` 指向该私有目录；
    - 受限令牌的合成 SID 从 `S-1-5-21-19841984-1-1-1` 升至 `S-1-5-21-19841984-1-1-2`，旧版本留在共享 `%TEMP%` 或其它路径上的旧 ACE 自动失效，无需递归清理共享 `%TEMP%` 的 ACL。
- 只读子路径（`.git/hooks`、`.git/config`）：`windows.rs` 在给可写根授予写 ACE 之后，对存在的 `read_only_subpaths` 添加显式 `DENY_ACCESS` ACE（覆盖从项目根继承的写/删权限；目录同时附带 `OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE`），并对直接父目录（如 `.git`，且不是可写根本身）添加非继承的 `FILE_DELETE_CHILD | DELETE | WRITE_DAC | WRITE_OWNER` 拒绝 ACE，防止通过父目录删除或重命名只读子路径，同时不影响 `.git/index.lock` 等普通文件的创建与删除。
- `windows.rs` 的 `run_restricted` 在 `create_token` 和 `grant_write` 之前调用它；发现逃逸链接
  就返回包含该路径的错误，命令不启动。Windows 沙箱失败即阻止命令（K-224），不会改用无沙箱。
- 沙箱的探测（`--probe` / `--check-restricted-token`）不扫描可写根，探测只确认受限令牌能启动。

测试：

- `reparse::tests` 覆盖：根内指向根外的符号链接被报告、仍指向根内的放行、第二个可写根
  也算「根内」、嵌套目录里的逃逸、挂空链接内外有别、根自身是链接、根不存在时放行、
  不可读目录 fail-closed。Windows 上用的是目录符号链接，同一份代码即覆盖 junction
  （真实 `mklink /J` 的覆盖仍依赖 std 对名称替换型 tag 的判定）。

## 仍然存在 / 不做

- 运行中（命令已经起来之后）新建的链接不会被这次的扫描看到：继承 ACE 的传播只发生在设置 DACL
  的时刻，而后续 `shell` 每次启动都会重新扫描，所以命令自己新造的链接要等到下一次 `shell`
  才会被拦；在它被拦之前，那次命令里对链接目标的写入仍受原有限制（受限令牌没有目标上的 ACE，
  写不进去）。`write`/`edit` 不走这个 helper，不重新扫描。
- 扫描与授予之间存在 TOCTOU 窗口：并发者若在扫描后、授予前把已扫目录换成 junction，
  利用者需要已有特权并发进程。范围小但非零，不做原子化处理。
- 旧版本留在共享 `%TEMP%` 等路径上的旧 SID（`S-1-5-21-19841984-1-1-1`）ACE 不递归清理，但新版本使用新 SID（`S-1-5-21-19841984-1-1-2`），因此旧 ACE 不再对新受限令牌生效。
- 尚未创建的只读子路径（例如不存在的 `.git/hooks`）无法预先附加 NTFS ACE（文档不应宣称 NTFS 只读子路径等价于挂载级只读绑定）。项目根的写入 ACE 已移除 `FILE_DELETE_CHILD`（普通子文件经继承的 `DELETE` 仍可正常增删），且私有临时目录本身若被替换为软链接或 junction 会直接拒绝启动。
- 硬链接和非名称替换型重解析点（云盘/去重 tag）不检测：硬链接与目标共用 DACL，`std` 无可移植
  的文件索引比较。
- 网络过滤（见上）。

## 相关

- 状态行见 `crates/kith-sandbox/src/status.rs`：Windows 上 restricted + restricted 输出
  `network not enforced`。
- 实现位置：`crates/kith-sandbox/src/reparse.rs`、`crates/kith-sandbox/src/windows.rs`
  （`run_restricted`）。
