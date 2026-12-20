# <img src="../assets/rake_logo.ico" width="42" height="42" valign="middle" alt="Rake Logo"> Rake（Rust 重写的 Scoop）

[![版本](https://img.shields.io/badge/version-0.2.2-blue?style=for-the-badge)](https://github.com/nidara-duo/rake/releases)
[![许可证](https://img.shields.io/badge/license-GPL--3.0-green?style=for-the-badge)](LICENSE)
[![平台 Windows](https://img.shields.io/badge/platform-windows-0078d7?style=for-the-badge&logo=windows)](https://www.microsoft.com/windows)
[![语言 Rust](https://img.shields.io/badge/language-Rust-ea4aaa?style=for-the-badge&logo=rust)](https://www.rust-lang.org)

<div align="center">

[🇬🇧 English](../readme.md) | 🇨🇳 简体中文

</div>

**Rake** 是一款使用 Rust 编写的 Windows **Scoop** 快速、安全伴侣工具。

Rake 专注于加速 PowerShell 版 Scoop 最慢的只读查询、搜索、状态检查、包体积预览、软件源与缓存管理等工作流，直接共享现有的 Scoop 安装路径、配置、本地软件源和下载缓存。应用的安装和更新暂时继续由 `scoop` 负责，以避免破坏现有应用状态；实验性的生命周期命令保留在代码仓库中（需通过 `--features experimental-lifecycle` 启用）。

---

## ⚡ 性能对比（Rake vs. Scoop）

得益于 Rust 的原生编译和高度优化的 I/O 操作，Rake 执行命令的速度比 Scoop 快 **数十到数百倍**。

| 命令 | Scoop（平均） | Rake（平均） | 提速 |
| :--- | :--- | :--- | :--- |
| `list`（列出已安装应用） | ~582.90 ms | **~19.80 ms** | **~30 倍** |
| `status`（检查更新） | ~4341.90 ms | **~28.10 ms** | **~154 倍** |
| `search rustup`（搜索软件源） | ~2531.05 ms | **~282.55 ms** | **~9 倍** |
| `bucket list`（列出存储库） | ~400.40 ms | **~196.00 ms** | **~2 倍** |
| `bucket add nonportable` | ~38063.15 ms | **~102.25 ms** | **~372 倍** |
| `bucket rm nonportable` | ~102.90 ms | **~12.75 ms** | **~8 倍** |

---

## ✨ 功能特性

- **极速性能** — 告别冷启动 PowerShell 的漫长等待。
- **纯自主运行** — 仅需单个独立的 `rake.exe` 二进制文件，默认命令无需启动 PowerShell（`checkup` 仅在 Win32/注册表查询无法判定时回退至 PowerShell）。
- **安全的 Scoop 伴侣** — 开箱即用，自动继承现有 Scoop 的安装路径、配置、本地软件源和下载缓存。变更应用状态的生命周期命令默认禁用（可通过 `--features experimental-lifecycle` 启用），可放心与 `scoop` 配合使用。
- **下载体积预览** — 通过 `rake info -s <app>`（或 `rake info -v <app>`）在用 Scoop 安装前先查看远程下载大小与本地缓存状态。
- **缓存去重与归档** — 使用 `rake sift` 清理 Scoop 缓存中的旧版本，并将最新版本移动或复制到归档目录（支持 `--dry-run`、`--cache-only`、`--recycle-bin` 及 `sift.*` 设置）。
- **默认安全** — 对所有远程资源和内部发布版本实施严格的 SHA-256 校验。

---

## ⚙️ 架构设计

项目由一组高度解耦的模块化 crate 组成，以确保代码的可维护性和可测试性：

- `rake-domain` — 纯领域类型、清单解析和严格的校验规则（完全独立于 I/O 和网络层）。
- `rake-core` — 核心中枢，负责异步执行、状态管理、包操作和内部事件总线。
- `rake-cli` — 终端前端，使用 `Clap` 进行参数解析（`Indicatif` 进度条仅在启用 `--features experimental-lifecycle` 时编译）。
- `rake-hash` — 高效的文件哈希计算后端。
- `rake-shim-bin` — 超轻量级的 Windows 可执行文件模板，用于低开销的应用 shim（仅在启用 `--features experimental-lifecycle` 时内嵌）。

---

## 📋 前置条件

- **Windows 10 / 11**（`x86_64`、`i686` 或 `aarch64`）。
- 已安装 **[Scoop](https://scoop.sh/)**（`irm get.scoop.sh | iex`）— Rake 是现有 Scoop 安装的伴侣工具，直接共享其根目录、软件源、配置与下载缓存，并将包安装与更新继续交给 `scoop`。

---

## 🚀 安装方法

### 方法一：自动引导脚本（推荐）

通过一条 PowerShell 命令即可安装 Rake。脚本会自动检测您的 CPU 架构（`x86_64`、`i686`、`aarch64`），下载最新发布版本，校验哈希值，并更新系统 `PATH` 环境变量：

```powershell
powershell -ExecutionPolicy Bypass -Command "iwr -useb https://raw.githubusercontent.com/nidara-duo/rake/main/scripts/bootstrap.ps1 | iex"
```

### 方法二：从源码手动构建

如果您希望自行编译，请确保已安装 Rust 工具链：

克隆仓库：

```bash
git clone https://github.com/nidara-duo/rake.git
cd rake
```

编译发布版本：

```bash
cargo build --release
```

编译后的二进制文件位于 `target/release/rake.exe`。

---

## 🔄 自我更新

Rake 将包管理与自身二进制文件的更新清晰分离。要安全地将 `rake.exe` 更新至最新稳定版（无需担心文件占用锁定），只需运行：

```powershell
rake self update
```

该命令将触发后台引导程序，自动获取、校验并干净地替换当前可执行文件。

---

## 🛠️ 可用命令

Rake 默认提供一组精简、安全的 CLI 命令：

```plaintext
Commands:
  bucket      管理软件源（add, list, known, remove/rm）
  cache       管理下载缓存
  cat         查看指定清单内容
  checkup     检查潜在问题
  home        打开包的主页
  info        查看包信息（使用 -s/-v 查看下载与缓存大小）
  list        列出已安装的应用
  search      搜索可用包（支持正则与二进制名匹配）
  self        管理 Rake 自身（安装、更新、卸载）
  settings    获取、设置或重置用户偏好
  sift        对 Scoop 缓存去重并可选同步最新版本到归档目录
  status      查看状态并检查应用的新版本
  which       定位 shim 或可执行文件
```

实验性生命周期命令和占位命令（`install`、`update`、`uninstall`、`download`、`reset`、`cleanup`、`hold`、`unhold`、`shim`、`config`、`alias`、`export`、`import` 及 `bucket hold`/`unhold`）保留在源码树中，需通过 `--features experimental-lifecycle` 启用。日常安装和更新请继续使用 `scoop`。

---

## 🤝 参与贡献

欢迎贡献代码！请在提交 Pull Request 之前仔细阅读我们的 `CONTRIBUTING.md` 指南。

为保证代码库健康，请确保您的代码在提交前通过所有本地验证：

```powershell
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

---

## 📄 许可证

本项目采用 **GPL-3.0-or-later** 许可证发布。欢迎在许可证条款许可的范围内自由使用、修改和分发。
