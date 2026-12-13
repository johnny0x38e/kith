# Changelog

All notable changes to Kith are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Each version keeps `### English` and `### 简体中文` notes.

Alpha and beta releases are recorded here too. When the first formal release ships, this file is reset and starts from that release; pre-release entries are removed.

## [Unreleased]

### English

- Settings is organized into General, Models, Permissions, Plugins, Memory, Remote devices, and About. Project settings open from the sidebar.
- Interface language and color mode can follow the system, or be set to English, 简体中文, light, or dark.
- Memory has a global switch and a per-project switch, and a project can follow, use, or skip the global layer. The memory row on the plugin page uses the same switches. `kith memory on|off` changes the global switch; add `--project` to change the project that contains the current directory.

### 简体中文

- 设置分为通用、模型、权限、插件、记忆、远程设备和关于。侧栏可以打开项目设置。
- 界面语言和颜色模式可以跟随系统，也可以指定 English、简体中文、浅色或深色。
- 记忆有全局开关和项目开关，项目还可以跟随、使用或不用全局记忆。插件页的记忆行读写同一组开关。`kith memory on|off` 改全局开关，加上 `--project` 则改当前目录所在的项目。
