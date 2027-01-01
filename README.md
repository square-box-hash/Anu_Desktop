# Anu Desktop

A fast, native Rust AI workspace. Anu routes your questions across the models you choose, keeps local conversation history in SQLite, and stores API keys securely in your OS credential store.

It is **bring-your-own-key (BYOK)**: you add your own API keys, requests go straight from your machine to each provider, and keys are never written to `config.json`, SQLite, or logs.

[![Download Latest Release](https://img.shields.io/badge/Download-Latest%20Release-7b9cf5?style=for-the-badge&logo=github)](https://github.com/<your-username>/<repo-name>/releases/latest)
[![Platform](https://img.shields.io/badge/Platform-Windows%20%7C%20Linux%20%7C%20macOS-1d1d20?style=for-the-badge)](https://github.com/<your-username>/<repo-name>/releases/latest)

> **Status: Milestone 2 + OTA Updates.** Replace `<your-username>/<repo-name>` in the badge and links above with your GitHub repository slug after pushing.

---

## Download & Install

### Option 1: Pre-built binary (recommended once a release is published)

1. Click **[Download Latest Release](https://github.com/<your-username>/<repo-name>/releases/latest)**.
2. Grab the binary for your platform (each release also includes `.sha256` files and `SHA256SUMS.txt`):

| Platform | File | Notes |
|---|---|---|
| Windows 10/11 (x64) | `anu-windows-x86_64.exe` | Run directly, or place it in a folder you own (e.g. `%LOCALAPPDATA%\Anu\`) so in-app updates can swap it |
| Linux (x64) | `anu-linux-x86_64` | Run `chmod +x anu-linux-x86_64 && ./anu-linux-x86_64` |
| macOS (Apple Silicon) | `anu-macos-aarch64` | Run `chmod +x anu-macos-aarch64 && ./anu-macos-aarch64` |
| macOS (Intel) | `anu-macos-x86_64` | Run `chmod +x anu-macos-x86_64 && ./anu-macos-x86_64` |

3. Optional: verify the SHA-256 checksum before launching:

```powershell
# Windows (PowerShell)
Get-FileHash .\anu-windows-x86_64.exe -Algorithm SHA256
```

```bash
# Linux / macOS
sha256sum -c anu-linux-x86_64.sha256
```

### Option 2: Build from source

**Requirements**
- **Windows 10 or 11 (64-bit)**: [Rust](https://rustup.rs/) (`x86_64-pc-windows-msvc`) + Visual Studio Build Tools with **Desktop development with C++**
- **Linux**: Rust + `libxkbcommon-dev libwayland-dev libgtk-3-dev libsecret-1-dev pkg-config`
- **macOS**: Rust + Xcode Command Line Tools (`xcode-select --install`)
- An API key from any supported provider (OpenAI-compatible, Gemini, or Anthropic)

```powershell
git clone https://github.com/<your-username>/<repo-name>.git
cd <repo-name>

# Run the tests
cargo test -p anu-core
cargo test -p anu-graph
cargo test -p anu-ui

# Run the app (debug)
cargo run -p anu-ui

# Build the release binary
cargo build --release -p anu-ui
.\target\release\anu.exe
```

---

## Over-the-Air (OTA) Updates

Anu includes a built-in updater backed by **GitHub Releases**:

1. Open **BYOK CONFIG → UPDATES**.
2. Release binaries built by `.github/workflows/release.yml` automatically know their GitHub repository via `ANU_GITHUB_REPO`. For source builds, enter `owner/repo` in the **GITHUB REPO** field.
3. Click **CHECK FOR UPDATES** (or toggle **CHECK ON STARTUP: ON**).
4. When a newer stable SemVer release is found, click **DOWNLOAD & INSTALL**:
   - Downloads the asset over **HTTPS** from allowed GitHub hosts only.
   - Verifies the binary against the release's **SHA-256** checksum (`.sha256` or `SHA256SUMS.txt`) and refuses unverified or mismatched binaries.
   - Stages the verified binary next to the running executable and swaps it safely without invoking a shell (on Windows, moves the running `.exe` to `.old` with automatic rollback on failure and cleans up `.old` on next launch).
5. Click **RESTART NOW** to launch the upgraded version.

### Publishing a new release

Push a SemVer tag to trigger the included GitHub Actions workflow (`.github/workflows/release.yml`):

```bash
git tag v0.2.0
git push origin v0.2.0
```

GitHub Actions builds Windows, Linux, and macOS binaries with `ANU_GITHUB_REPO` set, generates per-asset `.sha256` files plus `SHA256SUMS.txt`, and publishes them to GitHub Releases.

---

## Providing an API key

Either:

1. **Enter it in the app** under **BYOK CONFIG → PROVIDERS & MODELS** and click **SAVE KEY**. Keys are stored per provider in your OS credential store (`anu/openai-compatible`, `anu/gemini`, `anu/anthropic`).
2. **Set a per-provider environment variable** before launching:
   - `OPENAI_API_KEY` (for OpenAI-compatible)
   - `GEMINI_API_KEY` (for Gemini)
   - `ANTHROPIC_API_KEY` (for Anthropic)

```powershell
$env:OPENAI_API_KEY = "sk-..."
cargo run -p anu-ui
```

Local data paths:
- Config (non-secret): `dirs::config_dir()/Anu/config.json`
- Conversations (SQLite WAL): `dirs::data_dir()/Anu/anu.db`

---

## What works now

- Native window built with [iced](https://github.com/iced-rs/iced) in the "Slate" theme
- Collapsible conversation sidebar backed by SQLite (create, rename, delete with confirm, reopen last chat)
- Multi-turn chat history with configurable character budget (default 24,000; preserves newest user message, skips empty assistant messages)
- Streaming BYOK providers: OpenAI-compatible, Gemini, and Anthropic
- Per-provider saved models, Manual / Rules routing, and ordered fallback chain
- Markdown rendering with code blocks, per-message `COPY` (`COPIED` badge), and `SELECT` toggle (read-only selectable `text_editor`)
- Per-provider OS keychain storage with env-var fallback
- Built-in over-the-air updates with GitHub Releases + SHA-256 verification

## What is not built yet

- Agent harness, tool calls and approvals
- MCP connectors (stdio and HTTP)
- Web search and citations
- Skills
- AnuMemory and the GPU neuron map
- Signed installers (MSI/DMG/AppImage)

---

## Project layout

```
crates/
  anu-core/   # providers, router, store, config, secrets, OTA updater (no UI code)
  anu-ui/     # iced application and widgets
  anu-graph/  # GPU neuron-map renderer (planned)
assets/fonts/ # embedded Unbounded, Inter, JetBrains Mono
.github/workflows/release.yml  # cross-platform release & SHA-256 builder
```

`anu-core` must never depend on `iced`, `winit`, or `wgpu`. Check with:

```powershell
cargo tree -p anu-core | Select-String -Pattern "iced|winit|wgpu"
```

No output means the split is intact.

## Design

The "Slate" theme uses near-black surfaces, square corners, hairline dividers, mono uppercase labels, and a single blue accent used sparingly. Colours live in theme tokens, never hardcoded in widgets.

## Roadmap

1. **Spike**: native chat window, one streaming provider *(done)*
2. **Core chat**: providers, routing, storage, history *(done)*
3. **OTA updates**: GitHub Releases checker, SHA-256 verification, atomic swap *(done)*
4. Agent harness and MCP connectors, with approvals
5. AnuMemory v1 (partitions, sketch, retrieval)
6. Neuron map (GPU)
7. Web search with citations, skills
8. Packaged installers and performance pass

## Security

- API keys are never written to `config.json`, SQLite, logs, or exports.
- OTA updates require HTTPS from GitHub hosts, verify SHA-256 checksums before replacing the binary, cap download size (150 MiB), and never invoke a shell.
- Logs redact keys and do not contain message text by default.

Report security issues privately by opening a GitHub security advisory on this repository.

## License

Apache-2.0 — see [LICENSE](LICENSE), [NOTICE](NOTICE), and [trademark.md](trademark.md).
