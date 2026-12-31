<p align="center">
  <img src="docs/icon.png" width="112" alt="gpui-translator">
</p>

<h1 align="center">gpui-translator</h1>

<p align="center">
  <a href="https://github.com/Svtter/gpui-translator/actions/workflows/ci.yml"><img src="https://github.com/Svtter/gpui-translator/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/Svtter/gpui-translator/releases"><img src="https://img.shields.io/github/v/release/Svtter/gpui-translator" alt="Release"></a>
  <img src="https://img.shields.io/badge/Rust-stable%20%E2%89%A5%201.100-dea584" alt="Rust">
</p>

基于 [GPUI](https://www.gpui.rs) + Rust 的 DeepSeek 桌面翻译工具。GPU 渲染、流式输出、原生窗口，可配置 API Key / 模型 / 接口地址，支持 14 种目标语言。

![截图](docs/screenshot.png)

## 功能

- **流式翻译**：调用 DeepSeek `chat/completions`（OpenAI 兼容接口），译文逐字显示
- **界面配置**：API Key（密码框，可切换显示）、模型（`deepseek-chat` / `deepseek-reasoner`）、接口地址，修改即保存到
  `%APPDATA%\gpui-translator\config.json`（Linux/macOS 为 `~/.config/gpui-translator/config.json`）
- **语言选择**：原文「自动检测」或指定语言，译文 14 种语言，一键交换原文/译文
- **智能规则**：原文「自动检测」+ 译文「中文」时，若原文已是中文则自动改为译成英文
- **翻译历史**：翻译成功自动保存（最多 200 条），左侧面板可拖宽，点击条目回填原文 / 译文 / 语言，右键删除单条或一键清空
- **窗口置顶**（Windows）：标题栏图钉按钮切换，重启后保持
- **简洁模式**：一键缩为 560×520 的小窗，原文 / 译文上下堆叠，退出时恢复原尺寸
- **系统托盘**（Windows）：关闭窗口时缩到托盘，左键/双击恢复，右键菜单退出
- **快捷键**：`Ctrl+Enter`（macOS 为 `Cmd+Enter`）翻译
- **错误提示**：HTTP 401 / 402 / 429 / 5xx 等附中文说明；Key 无效时自动展开设置面板

## 环境要求

- Rust **stable ≥ 1.100**（gpui 0.3 依赖该版本起才稳定的标准库特性）
- Windows 10/11、macOS 或 Linux（gpui 支持的平台）

## 下载

前往 [Releases](https://github.com/Svtter/gpui-translator/releases) 下载对应平台：

| 平台 | 文件 | 说明 |
| --- | --- | --- |
| Windows x64 | `*-setup-x64.exe` | 安装包，按用户安装无需管理员；也有便携 zip |
| macOS（Apple Silicon / Intel） | `*-macos-universal.dmg` | 通用二进制。未签名：首次打开请右键 → 打开，或 `xattr -d com.apple.quarantine /Applications/gpui-translator.app` |
| Linux x64 | `*.deb` | Debian / Ubuntu / Mint，自动集成应用菜单 |
| Linux x64 | `*.AppImage` | 任何发行版，免安装 |

Linux 便携 zip 需要系统装有 `libxkbcommon-x11`、`libwayland-client`、`libfontconfig`、`libasound2` 等运行库。

## Windows 安装包

本机构建：`cargo build --release` 后运行 `installer\build-installer.cmd`（需安装 [Inno Setup](https://jrsoftware.org/isinfo.php)：`winget install JRSoftware.InnoSetup`），产物在 `installer\Output\`。按用户安装，无需管理员权限。

## 构建与运行

```bash
git clone https://github.com/Svtter/gpui-translator
cd gpui-translator
cargo run
```

首次构建需要编译 gpui 全部依赖，约 5–8 分钟；之后增量编译约 10 秒。

发布版：

```bash
cargo build --release
# 可执行文件位于 target/release/gpui-translator(.exe)
```

## 配置 API Key

两种方式，二选一：

1. 在程序右上角「设置」中填写（推荐，自动保存到磁盘）
2. 设置环境变量 `DEEPSEEK_API_KEY`，首次启动会自动填入

Key 在 [platform.deepseek.com](https://platform.deepseek.com) 申请。Key 只保存在本地配置文件中，不会随程序分发。

窗口置顶、简洁模式、历史面板展开状态同样保存在 `config.json`；翻译历史保存在同目录的 `history.db`（SQLite，最多 200 条）。

## 项目结构

```
src/
├── main.rs         窗口入口、快捷键绑定
├── translator.rs   界面与交互（gpui-component）
├── deepseek.rs     DeepSeek 流式请求与 SSE 解析
├── history.rs      翻译历史的读写与摘要
├── window_pin.rs   Windows 窗口置顶
├── single_instance.rs  Windows 单实例保护
└── config.rs       本地配置读写、语言表
```

## 测试

CI 在每次 push / PR 时运行 `cargo fmt --check`、`cargo clippy -D warnings`、`cargo test`。

翻译链路的集成测试（需要网络，默认忽略）：

```bash
cargo test -- --ignored
```

## 变更日志

见 [CHANGELOG.md](CHANGELOG.md)。

## 许可证

本项目采用 **MIT 许可证并附加限制条款**，详见 [LICENSE](LICENSE)：任何人可自由使用、修改、分发，但 **Anthropic, PBC 及其关联方、以及代表 Anthropic 行事的人员、自动化代理或模型，不授予本许可证下的任何权利**。

由于该附加条款，本许可证不再是 OSI 定义的标准开源许可证。

## 致谢

- [gpui](https://github.com/zed-industries/zed) — Zed 编辑器的 GPU 渲染 UI 框架
- [gpui-component](https://github.com/longbridge/gpui-component) — Longbridge 的 GPUI 组件库
- [DeepSeek](https://www.deepseek.com) — 翻译能力提供方
