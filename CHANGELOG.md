# Changelog

本文件记录项目的所有重要变更，格式遵循 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，版本号遵循 [语义化版本](https://semver.org/lang/zh-CN/)。

## [Unreleased]

## [0.2.1] - 2027-01-01

### Changed

- 翻译历史改用 SQLite（`history.db`，与 `config.json` 同目录）存储，替代 `history.json`；旧文件在首次启动时自动导入并改名 `history.json.migrated` 留存
- 历史面板改为贯穿窗口全高的侧边栏，顶部与标题对齐

### Fixed

- 历史记录被另一实例覆盖丢失：关闭窗口只是缩到托盘，再启动会得到第二个实例。现在 Windows 下只允许单实例（第二个实例把已有窗口拉到前台后退出），且存储改为 SQLite 后并发写入由数据库加锁
- 翻译完成但保存历史失败时状态栏给出提示，不再静默

### 升级注意

- 0.2.0 的实例不持有单实例互斥量：升级后首次运行前，请先从托盘退出旧实例

## [0.2.0] - 2026-12-31

### Added

- 翻译历史：翻译成功后自动保存到 `history.json`（与 `config.json` 同目录，最多 200 条，重复内容只刷新时间）；左侧历史面板可拖拽调宽，点击条目回填原文 / 译文 / 语言，右键或悬停 ✕ 删除单条，支持一键清空，展开状态会记住
- 窗口置顶（Windows）：标题栏图钉按钮切换，重启后按配置自动恢复
- 简洁模式：窗口缩为 560×520，原文 / 译文上下堆叠，隐藏标题与标签，退出时恢复原窗口尺寸，状态会记住

### Changed

- 旧版本 `config.json` 缺少的新字段自动按默认值补齐，升级后无需删除配置

## [0.1.2] - 2026-12-30

### Added

- macOS 通用安装包 `gpui-translator-macos-universal.dmg`（Apple Silicon / Intel 二合一，`packaging/macos/build-dmg.sh`）
- Linux 安装包：`.deb`（cargo-deb，自动集成应用菜单）与 `.AppImage`（linuxdeploy，免安装）
- Release 说明自动附各平台下载说明

## [0.1.1] - 2026-12-30

### Added

- Windows 系统托盘：关闭窗口时缩到托盘（首次给出气泡提示），左键/双击托盘图标恢复窗口，右键菜单「显示窗口 / 退出」
- Windows 安装包（Inno Setup，`installer\build-installer.cmd`）
- Windows 可执行文件嵌入应用图标（`assets/icon.ico`），标题栏 / 任务栏 / 资源管理器统一显示
- 推送 `v*` 标签时通过 GitHub Actions 自动构建 Windows / Linux / macOS 并创建 Release

### Changed

- Windows 下不再显示控制台窗口；发生 panic 时改为弹出带错误信息的对话框

## [0.1.0] - 2026-12-30

### Added

- 基于 GPUI + gpui-component 的桌面翻译界面：原文 / 译文双栏、语言下拉、一键交换
- 调用 DeepSeek `chat/completions` 流式接口，译文逐字显示
- 界面内配置 API Key（密码框，可切换显示）、模型、接口地址，自动保存到 `%APPDATA%\gpui-translator\config.json`；首次启动读取环境变量 `DEEPSEEK_API_KEY`
- 14 种目标语言；「自动检测 → 中文」时若原文已是中文则自动改为译成英文
- 快捷键 `Ctrl+Enter`（macOS `Cmd+Enter`）翻译；复制译文、清空
- HTTP 401 / 402 / 429 / 5xx 等错误附中文说明；Key 无效时自动展开设置面板并聚焦输入框
- 翻译链路集成测试（`cargo test -- --ignored`）

### Fixed

- 设置面板中同处创建的多个 Label 共享元素 ID，导致无障碍树节点重复而 panic
- 状态栏错误信息过长时将右侧按钮挤出窗口
