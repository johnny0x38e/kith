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
  任一可写根（`canonicalize` 后比较）。不落任何可写根就返回该路径；挂空的链接（`canonicalize`
  失败）视为无害。
- Windows 的 `FileType::is_symlink` 同时覆盖符号链接（`IO_REPARSE_TAG_SYMLINK`）和目录 junction
  （`IO_REPARSE_TAG_MOUNT_POINT`），所以不需要另外判断 reparse tag；扫描用可移植的 `std`
  接口，测试在 Linux 上也能跑。
- 扫描读不了某个子目录（`read_dir` 出错）直接返回错误，不放行。
- `windows.rs` 的 `run_restricted` 在 `create_token` 和 `grant_write` 之前调用它；发现逃逸链接
  就返回包含该路径的错误，命令不启动。Windows 沙箱失败即阻止命令（K-224），不会改用无沙箱。
- 沙箱的探测（`--probe` / `--check-restricted-token`）不扫描可写根，探测只确认受限令牌能启动。

测试：

- `reparse::tests` 覆盖四种情况：根内指向根外的符号链接被报告、仍指向根内的放行、第二个可写根
  也算「根内」、嵌套目录里的逃逸也会被找到。Windows 上用的是目录符号链接，同一份代码即覆盖
  junction。

## 仍然存在 / 不做

- 运行中（命令已经起来之后）新建的链接不会被这次的扫描看到：继承 ACE 的传播只发生在设置 DACL
  的时刻，而 `write`/`edit` 和后续 `shell` 走的是同一个 helper，每次启动都会重新扫描，所以命令
  自己新造的链接要等到下一次 `shell` 才会被拦；在它被拦之前，那次命令里对链接目标的写入仍受
  原有限制（受限令牌没有目标上的 ACE，写不进去）。
- 网络过滤（见上）。

## 相关

- 状态行见 `crates/kith-sandbox/src/status.rs`：Windows 上 restricted + restricted 输出
  `network not enforced`。
- 实现位置：`crates/kith-sandbox/src/reparse.rs`、`crates/kith-sandbox/src/windows.rs`
  （`run_restricted`）。
