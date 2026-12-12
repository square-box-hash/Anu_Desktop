# Anu Desktop

A fast, native Rust AI workspace. Anu routes your questions across the models you choose, runs an explicit agent loop with tools, cites its web sources, and keeps a local, linkable memory you can explore as a neuron map.

It is **bring-your-own-key (BYOK)**: you add your own API keys, requests go straight from your machine to each provider, and keys are stored in the OS credential store, never in files or the database.

> **Status: Milestone 1 (spike).** This version proves the native chat window. It is not the finished app. See [Roadmap](#roadmap).

---

## What works now

- Native window built with [iced](https://github.com/iced-rs/iced), styled in the "Slate" theme
- Streaming replies from one BYOK provider (OpenAI-compatible, Gemini or Anthropic formats)
- Markdown rendering: bold, lists, and syntax-highlighted code blocks
- Selectable, copyable text
- API key storage in Windows Credential Manager, with environment-variable fallback

## What is not built yet

- Chat history, multiple chats
- Tier routing (Fast / Standard / Strong), usage and cost tracking
- Agent harness, tool calls and approvals
- MCP connectors (stdio and HTTP)
- Web search and citations
- Skills
- AnuMemory and the neuron map
- Installer and auto-update

---

## Requirements

- Windows 10 or 11 (64-bit)
- [Rust](https://rustup.rs/) with the `x86_64-pc-windows-msvc` toolchain
- Visual Studio Build Tools with the **Desktop development with C++** workload
- An API key from any supported provider (for example [OpenRouter](https://openrouter.ai/))

## Run from source

```powershell
git clone https://github.com/<your-username>/<repo-name>.git
cd <repo-name>

# Run the tests
cargo test --workspace

# Run the app (debug)
cargo run -p anu-ui

# Build the release binary
cargo build --release -p anu-ui
.\target\release\anu.exe
```

## Providing an API key

Either:

1. **Enter it in the app** and click **SAVE KEY**. It is stored in Windows Credential Manager (service `anu-desktop`).
2. **Set an environment variable** before launching. The app checks, in order:
   - `ANU_API_KEY`
   - `OPENROUTER_API_KEY` / `OPENAI_API_KEY`
   - `GEMINI_API_KEY` / `GOOGLE_API_KEY`
   - `ANTHROPIC_API_KEY`

```powershell
$env:OPENROUTER_API_KEY = "sk-or-v1-..."
cargo run -p anu-ui
```

The UI shows where the active key came from, masked.

## Project layout

```
crates/
  anu-core/   # providers, config, secrets, logic. No UI code.
  anu-ui/     # iced application and widgets
  anu-graph/  # GPU neuron-map renderer (planned)
assets/fonts/ # embedded Unbounded, Inter, JetBrains Mono
```

`anu-core` must never depend on `iced`, `winit` or `wgpu`. Check with:

```powershell
cargo tree -p anu-core | findstr /i "iced winit wgpu"
```

No output means the split is intact.

## Design

The "Slate" theme is inspired by getartcraft.com: near-black surfaces, square corners, hairline dividers, mono uppercase labels, and a single blue accent used sparingly. Colours live in theme tokens, never hardcoded in widgets.

## Performance targets

| Metric | Target |
|---|---|
| Cold start to usable window | under 1 s |
| Idle RAM | under 150 MB |
| Installer size | under 20 MB |

Measure these on each release; the spike's numbers are recorded in the release notes.

## Roadmap

1. **Spike**: native chat window, one streaming provider *(current)*
2. Core chat: providers, routing, storage, history
3. Agent harness and MCP connectors, with approvals
4. AnuMemory v1 (partitions, sketch, retrieval)
5. Neuron map (GPU)
6. Web search with citations, skills
7. Packaging, export/import, performance pass
8. Signed auto-updates

## Security

- Keys are never written to SQLite, logs or exports.
- Side-effecting tools will require approval.
- Logs redact keys and do not contain message text by default.

Report security issues privately by opening a GitHub security advisory on this repository.

## License

Apache-2.0 — see [LICENSE](LICENSE), [NOTICE](NOTICE), and [trademark.md](trademark.md).
