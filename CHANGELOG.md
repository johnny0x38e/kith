# Changelog

All notable changes to Kith are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Each version keeps `### English` and `### 简体中文` notes.

Alpha and beta releases are recorded here too. When the first formal release ships, this file is reset and starts from that release; pre-release entries are removed.

## [Unreleased]

### English

- Settings is organized into General, Models, Permissions, Plugins, Memory, Projects, Remote devices, and About. The Projects tab has a project picker and holds every per-project setting: project memory and whether to use global memory, project memories, plugin overrides, a read-only list of skills, default work mode, and sandbox override. The separate project settings page and its sidebar button are gone.
- Interface language and color mode can follow the system, or be set to English, 简体中文, light, or dark.
- Memory has a global switch and a per-project switch, and a project can follow, use, or skip the global layer. The memory row on the plugin page uses the same switches. `kith memory on|off` changes the global switch; add `--project` to change the project that contains the current directory.

### 简体中文

- 设置分为通用、模型、权限、插件、记忆、项目、远程设备和关于。「项目」标签顶部可以选项目，下面是该项目的全部设置：项目记忆和是否使用全局记忆、项目记忆列表、插件覆盖、只读的 skills 列表、默认工作模式和沙箱覆盖。原来单独的项目设置页和侧栏按钮已去掉。
- 界面语言和颜色模式可以跟随系统，也可以指定 English、简体中文、浅色或深色。
- 记忆有全局开关和项目开关，项目还可以跟随、使用或不用全局记忆。插件页的记忆行读写同一组开关。`kith memory on|off` 改全局开关，加上 `--project` 则改当前目录所在的项目。
