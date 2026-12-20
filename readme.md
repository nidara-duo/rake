# <img src="assets/rake_logo.ico" width="42" height="42" valign="middle" alt="Rake Logo"> Rake (Scoop in Rust)

[![Version](https://img.shields.io/badge/version-0.2.2-blue?style=for-the-badge)](https://github.com/nidara-duo/rake/releases)
[![License](https://img.shields.io/badge/license-GPL--3.0-green?style=for-the-badge)](LICENSE)
[![Platform Windows](https://img.shields.io/badge/platform-windows-0078d7?style=for-the-badge&logo=windows)](https://www.microsoft.com/windows)
[![Language Rust](https://img.shields.io/badge/language-Rust-ea4aaa?style=for-the-badge&logo=rust)](https://www.rust-lang.org)

<div align="center">

[🇬🇧 English](readme.md) | [🇨🇳 简体中文](language/readme_cn.md)

</div>

**Rake** is a fast, safe companion for the **Scoop** package manager on Windows, written in Rust.

Engineered to accelerate the read-heavy and everyday inspection workflows where PowerShell-based Scoop is slowest, Rake shares your existing Scoop installation paths, configuration, local buckets, and download cache. Package installation and updates stay with `scoop` for now so Rake never risks corrupting app state; experimental lifecycle commands remain in the repository behind `--features experimental-lifecycle`.

---

## ⚡ Benchmarks (Rake vs. Scoop)

Thanks to Rust's native compilation and highly optimized I/O operations, Rake executes commands **tens to hundreds of times faster** than Scoop.

| Command | Scoop (Mean) | Rake (Mean) | Speedup |
| :--- | :--- | :--- | :--- |
| `list` (List installed apps) | ~582.90 ms | **~19.80 ms** | **~30x faster** |
| `status` (Check for updates) | ~4341.90 ms | **~28.10 ms** | **~154x faster** |
| `search rustup` (Search buckets) | ~2531.05 ms | **~282.55 ms** | **~9x faster** |
| `bucket list` (List repositories) | ~400.40 ms | **~196.00 ms** | **~2x faster** |
| `bucket add nonportable` | ~38063.15 ms | **~102.25 ms** | **~372x faster** |
| `bucket rm nonportable` | ~102.90 ms | **~12.75 ms** | **~8x faster** |

---

## ✨ Features

- **Blazing Fast Performance** — No more waiting for cold PowerShell startup overhead.
- **Pure Autonomy** — Ships as a single standalone `rake.exe` binary. No PowerShell session is spawned for default commands (`checkup` falls back to PowerShell only when Win32/registry checks cannot answer).
- **Safe Scoop Companion** — Instantly inherits existing Scoop installation paths, configuration, local buckets, and downloaded cache. Mutating package lifecycle commands are disabled by default (available only behind `--features experimental-lifecycle`) so you can safely use `scoop` for installs/updates and `rake` for everything fast.
- **Download-Size Preview** — Check remote download sizes and cache status with `rake info -s <app>` (or `rake info -v <app>`) before installing with Scoop.
- **Cache Sifting & Archiving** — Deduplicate old cached downloads and move or copy the newest versions to an archive folder with `rake sift` (supports `--dry-run`, `--cache-only`, `--recycle-bin`, and `sift.*` settings).
- **Secure by Default** — Strict SHA-256 validation for all remote assets and internal releases.

---

## ⚙️ Architecture

The project is split into a set of highly decoupled, modular crates to ensure code maintainability and testability:
- `rake-domain` — Pure domain types, manifest parsing, and strict validation rules (completely decoupled from I/O and network layers).
- `rake-core` — The heavy-lifter. Handles async execution, state management, package operations, and the internal Event Bus.
- `rake-cli` — Terminal frontend powered by `Clap` for argument parsing (`Indicatif` progress bars are compiled only with `--features experimental-lifecycle`).
- `rake-hash` — Highly efficient file hashing backend.
- `rake-shim-bin` — Ultra-lightweight Windows executable templates for low-overhead application shimming (embedded only with `--features experimental-lifecycle`).

---

## 📋 Prerequisites

- **Windows 10 / 11** (`x86_64`, `i686`, or `aarch64`).
- **[Scoop](https://scoop.sh/)** installed (`irm get.scoop.sh | iex`) — Rake is a companion for an existing Scoop installation, sharing its root directory, buckets, configuration, and download cache while leaving package installs and updates to `scoop`.

---

## 🚀 Installation

### Method 1: Automated Bootstrap Script (Recommended)

You can install Rake via a single PowerShell command. The script automatically detects your CPU architecture (`x86_64`, `i686`, `aarch64`), pulls the release, verifies hashes, and updates your system `PATH`:

```powershell
& ([scriptblock]::Create((iwr -useb https://raw.githubusercontent.com/nidara-duo/rake/main/scripts/bootstrap.ps1)))
```

The command runs the script in a child scope rather than piping it into `Invoke-Expression`, so its variables and helper functions do not leak into your session.

GitHub's "latest release" endpoint never returns pre-releases, so if you want to try one, ask for it explicitly — either the newest pre-release:

```powershell
& ([scriptblock]::Create((iwr -useb https://raw.githubusercontent.com/nidara-duo/rake/main/scripts/bootstrap.ps1))) -Prerelease
```

or a specific tag:

```powershell
& ([scriptblock]::Create((iwr -useb https://raw.githubusercontent.com/nidara-duo/rake/main/scripts/bootstrap.ps1))) -Version v0.2.2
```

> Run these from PowerShell. From `cmd.exe`, keep the wrapper so a throw still yields a non-zero exit code:
> `powershell -ExecutionPolicy Bypass -Command "& ([scriptblock]::Create((iwr -useb https://raw.githubusercontent.com/nidara-duo/rake/main/scripts/bootstrap.ps1)))"`

Method 2: Manual Build from Source
If you prefer building it yourself, ensure you have the Rust toolchain installed:

Clone the repository:

```Bash
git clone https://github.com/nidara-duo/rake.git
cd rake
```

Compile the production release:

```Bash
cargo build --release
```

Your compiled binary will be available at `target/release/rake.exe`.

🔄 Self-Updating
`rake self` manages Rake's own binary — `install`, `update` and `uninstall` are implemented in Rust, so no external script is involved:

```PowerShell
rake self update          # fetch the latest release, verify its SHA-256, swap the binary
rake self uninstall       # remove the binary and its PATH entry
```

Windows locks a running executable, so the current one cannot be overwritten in place. Rake renames it aside, writes the replacement, and removes the leftover on its next start — the same approach Scoop takes with its old version directory.

To exercise these commands against a local build instead of a published release:

```PowerShell
rake self install --local target\release\rake.exe
rake self update  --local target\release\rake.exe
```

🛠️ Available Commands
Rake ships with a focused set of safe CLI commands by default:

```Plaintext
Commands:
  bucket      Manage buckets (add, list, known, remove/rm)
  cache       Manage download cache
  cat         Show content of specified manifest
  checkup     Check for potential problems
  home        Browse the homepage of a package
  info        Show package(s) basic information (and download/cache size with -s/-v)
  list        List installed apps
  search      Search available packages (regex & binary matching)
  self        Manage Rake itself (install, update, uninstall)
  settings    Get, set or reset user preferences
  sift        Deduplicate Scoop cache and optionally sync newest archives to a folder
  status      Show status and check for new app versions
  which       Locate a shim/executable
```

Package lifecycle and experimental commands (`install`, `update`, `uninstall`, `download`, `reset`, `cleanup`, `hold`, `unhold`, `shim`, `config`, `alias`, `export`, `import`, plus `bucket hold`/`unhold`) remain in the tree behind `--features experimental-lifecycle`. Use `scoop` for installing and updating apps in daily use.

🤝 Contributing
Contributions are welcome! Please read our `CONTRIBUTING.md` guide **before opening a Pull Request**.

To keep the codebase healthy, make sure your code passes all local validation pipelines before submitting:

```PowerShell
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

📄 License
This project is licensed under the **GPL-3.0-or-later** license. Feel free to use, modify, and distribute it under the terms of the license.