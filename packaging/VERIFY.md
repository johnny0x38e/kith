# 校验 Kith 发行包 / Verify Kith release packages

把要校验的发行包和同一版本的 `SHA256SUMS` 放在同一目录，然后在该目录执行对应系统的命令。

## Linux

```sh
sha256sum -c SHA256SUMS --ignore-missing
```

## macOS

```sh
shasum -a 256 -c SHA256SUMS --ignore-missing
```

`--ignore-missing` 会跳过没有下载的文件；已下载文件必须输出 `OK`，出现 `FAILED` 时不要安装。

如果只想核对某一个文件，可以用文件名筛选后再校验：

```sh
grep 'Kith-Desktop-' SHA256SUMS | sha256sum -c -
```

## Windows（PowerShell）

```powershell
Get-FileHash .\Kith-Desktop-<版本>-windows-x86_64-setup.exe -Algorithm SHA256
```

把输出的哈希与 `SHA256SUMS` 中对应文件那一行比较，不一致时不要运行安装程序。

## 说明

`SHA256SUMS` 记录的是发布者打包时各文件的 SHA-256。下载后的文件和它一致，说明文件在传输、保存过程中没有损坏或被替换。请从可信来源获取发行包和 `SHA256SUMS`；如果两者被同时替换，校验和无法发现。预发布版没有代码签名和公证，校验和只用于确认文件完整性。
