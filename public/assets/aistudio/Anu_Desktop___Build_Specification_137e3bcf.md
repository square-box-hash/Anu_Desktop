# Anu Desktop — Build Specification

Author: Gourav · Version 1 · December 2026

## 1. What Anu is

Anu is a personal, local-first AI workspace that runs as a fast native desktop app. It is a chat assistant with a proper agent harness: it streams answers from API-based LLMs, routes each request to the cheapest model that can handle it, calls tools through MCP servers, follows installable skills, and keeps a long-term memory (AnuMemory) that it consults deliberately instead of re-reading whole chat histories.

The owner pays only for API usage (pay-as-you-go) instead of a flat subscription, keeps full control over which models are plugged in, and can add or remove features freely. All user data lives on the user's own machine.

Anu does not train or host its own models. It is a harness, router, memory system and interface around API models.

### Goals

- Native, light and fast desktop app written fully in Rust (no Electron, no webview).
- Streaming chat with tiered model routing across Llama, Gemini Flash and Gemini Pro, with the provider layer open to more models later.
- An agent harness with explicit reasoning stages and tool use through MCP.
- AnuMemory: a structured, compressed, linkable long-term memory with a brain-like neuron map UI.
- Replies that cite numbered web sources, shown beside the claims they support.
- A distinctive "slate" visual design (described in section 9).
- Installable on Windows first, macOS later, through a normal installer.

### Non-goals (for v1)

- No cloud sync service of our own and no accounts.
- No training, fine-tuning or local model hosting in v1 (LoRA-based procedural memory is a later research item).
- No mobile app.
- No plugin marketplace; skills and MCP servers are added locally.

## 2. Architecture overview

The code is a Cargo workspace with a strict split between logic and interface, so the UI framework can be replaced without touching the core.

```
anu/
  Cargo.toml            # workspace
  crates/
    anu-core/           # all logic, no UI code
      providers/        # LLM API clients (Gemini, Llama host, ...)
      router/           # tier selection
      harness/          # agent loop, reasoning stages, tool calls
      mcp/              # MCP client, server lifecycle
      skills/           # skill loading and injection
      memory/           # AnuMemory: diary, sketch, retrieval, links
      search/           # web search + citation records
      store/            # SQLite access, migrations
      config/           # settings, paths, secrets
    anu-ui/             # iced application, screens, widgets
    anu-graph/          # GPU neuron-map renderer (wgpu)
  assets/               # fonts, icons (embedded at build time)
```

Communication: `anu-ui` calls `anu-core` through async functions and receives streamed events (tokens, tool-call progress, memory updates) over `tokio::sync::mpsc` channels mapped to iced `Subscription`s. The UI thread never does network, disk or model work.

## 3. Technology stack

| Area | Choice | Notes |
| --- | --- | --- |
| Language | Rust (stable) | Whole app |
| UI | iced | Elm-style; custom theme for slate design; markdown and canvas widgets |
| GPU rendering | wgpu (via iced or anu-graph) | Neuron map |
| Async runtime | tokio | All IO, streaming, background tasks |
| HTTP | reqwest (rustls) + eventsource/SSE parsing | Streaming LLM responses |
| Serialization | serde, serde\_json |  |
| Database | SQLite via rusqlite (bundled) | Chats, memory, settings |
| Vectors | sqlite-vec (or LanceDB if needed) | Embeddings for memory and SRag |
| Secrets | keyring crate | API keys in the OS credential store, never in files |
| Paths | directories crate | Per-user AppData folders |
| Logging | tracing + tracing-appender | Rotating log files |
| Markdown | pulldown-cmark | Parse replies; render through custom widgets |
| Syntax highlight | syntect | Code blocks |
| Packaging | cargo-packager (NSIS on Windows, DMG later) |  |

Alternatives considered for UI: gpui (fastest, unstable API), Slint (check licence), egui (fast to build but hard to make polished). iced is the default; the core/UI split keeps this reversible.

## 4. Model providers and routing

### Provider layer

Define one trait so any model can be plugged in:

```rust
#[async_trait]
pub trait Provider {
    fn id(&self) -> &str;
    fn models(&self) -> Vec<ModelInfo>;
    async fn stream(&self, req: ChatRequest) -> Result<EventStream>;
}
```

`ChatRequest` holds messages, system prompt, tool definitions, temperature and max tokens. `EventStream` yields `Token`, `ToolCall`, `Usage`, `Done` and `Error` events. v1 providers: Gemini (Google AI Studio API) and one Llama host (any OpenAI-compatible endpoint). Adding a provider must not require changes outside `providers/`.

All requests go from Rust. API keys are read from the OS keychain at request time.

### Tiered routing

Three tiers:

- Tier 1 — Llama: quick replies, rewording, classification, memory tagging.
- Tier 2 — Gemini Flash: normal questions, light tool use, summaries.
- Tier 3 — Gemini Pro: hard reasoning, long multi-step tool use, code, maths.

The router decides per request using a cheap tier-1 classification call plus simple signals (message length, presence of code or maths, tools likely needed, user override). The user can force a model with the model pill in the composer; "Auto" lets the router decide. Every reply records which tier answered and the latency, shown in the reply's routing footnote.

If a call fails (network, rate limit), retry with backoff, then fall back one tier down and tell the user in the trace line.

## 5. Agent harness

The harness runs a loop around the model with explicit reasoning stages. The stage tokens are part of Anu's design:

1. `<think>` — understand the request and choose the route.
2. `<plan>` — decide which tools and memory lookups are needed.
3. tool calls — execute through MCP, with approval for anything that writes, deletes or sends.
4. `<verify>` — re-read tool results and sources; check the answer against them.
5. `<reframe>` — if a contradiction appears (with memory or sources), compare and correct before answering.

Limits: maximum tool calls per turn (default 8, configurable), maximum wall time per turn, and a hard stop button that cancels the stream and any running tool.

Approvals: tools are tagged read-only or side-effecting. Side-effecting calls pause and show an approval card (Approve / Deny / Always allow for this tool). The setting can be changed per tool in Settings.

Trace: each turn stores a step list (stage, tool, arguments summary, duration, result size, error). The UI shows it as one collapsed line ("Called 2 tools, then wrote the answer · 3.1 s") that expands into the step list.

## 6. MCP connectors

Anu is an MCP client.

- Transports: stdio (local servers spawned as child processes) in v1; streamable HTTP for remote servers next.
- Lifecycle: servers start lazily on first use, not at app launch, and shut down after an idle timeout. Crashes are caught, logged and shown as a status in Settings → Connectors.
- Discovery: list tools from each server and convert them to the provider's tool-call format.
- Config: stored in SQLite (name, command, args, env, enabled, approval policy). Secrets for servers go in the keychain.
- Settings UI: a Connectors tab listing each server with status (Connected / Off / Error), tool count, and Manage / Connect buttons, plus "Add MCP server".

Planned connectors:

- SRag (Gourav's local-first RAG library) as the retrieval layer, exposed through MCP or called directly from `anu-core`.
- Craft apps (PdfCraft, PhotoCraft and others from the open-source ArtCraft suite). These apps already ship MCP servers, so Anu should connect to them rather than fork them.
- Filesystem (read-only scoped folders by default).
- Google Drive and similar remote services later.

## 7. Skills

A skill is a folder with a `SKILL.md` (instructions) and optional resources. Skills are stored under the app data folder and listed in Settings → Skills with on/off toggles.

- Loading: at the start of a turn, the harness matches the request against enabled skill descriptions and injects only the matching skills' instructions into the system prompt.
- Examples planned: JEE step checker (checks each step of a worked solution), CBSE lab record (observation tables and calculations), code review.
- Skills can declare which tools they need; missing tools are flagged in the UI.

## 8. AnuMemory

AnuMemory is the core differentiator. Its goal is to avoid re-reading the full growing conversation every turn (which costs money and causes drift and hallucination) by keeping a compressed understanding and doing targeted lookups only when needed.

### 8.1 The sketch

A small, always-present summary of the current conversational state: a running centroid embedding plus a short structured summary (current topic, focus, open threads). The sketch is included in context every turn instead of raw history.

### 8.2 The Mental Model Diary

After each exchange, a background step decides whether anything is worth retaining. Retained items are routed into typed partitions:

| Partition | Behaviour |
| --- | --- |
| fact\_store | Append-only facts |
| decision\_log | Append-only decisions and their reasons |
| thread\_tracker | Open/closed flags for unfinished threads |
| entity\_registry | Overwrite on correction, not append |
| dead\_end\_log | Append-only record of approaches that failed |

Anything else is discarded as noise.

### 8.3 Classifier cascade

Partition tagging runs as a cascade, cheapest first: centroid similarity against partition centroids → LLM self-tagging (tier 1 model, with the last 2–3 turns as context) → a fine-tuned classifier later. Keyword or rule-based tagging is not used; it proved too brittle for real writing.

### 8.4 Agency-driven retrieval

The model decides per query:

- The sketch is enough → answer directly.
- More detail needed → query the specific partition.
- Something feels inconsistent → run a mental-model comparison against the relevant entity or decision before answering.

Expose this to the model as memory tools (`memory.search`, `memory.get`, `memory.compare`) inside the harness.

### 8.5 Notebook and links

Memory works like a notebook: the model jots quickly during chat, and a background sync step cleans and stores it. It stores topics and how they connect using Obsidian-style `[[links]]`, not every detail of the chat.

- Each chat has its own memory.
- Summaries of each chat link into one main memory.
- When a model needs another chat's context, it reads the interlinked main summary, not that chat's small details.
- Optional later: export or mirror non-core notes into an Obsidian vault as a local "second brain".

### 8.6 Storage schema (starting point)

```sql
CREATE TABLE memory_item (
  id INTEGER PRIMARY KEY,
  chat_id INTEGER,            -- NULL for main memory
  partition TEXT NOT NULL,    -- fact_store, decision_log, ...
  title TEXT NOT NULL,
  body TEXT NOT NULL,
  status TEXT,                -- open/closed for threads
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  superseded_by INTEGER       -- for entity corrections
);
CREATE TABLE memory_link (
  from_id INTEGER NOT NULL,
  to_id INTEGER NOT NULL,
  kind TEXT                   -- related, supports, contradicts
);
CREATE VIRTUAL TABLE memory_vec USING vec0(
  item_id INTEGER PRIMARY KEY,
  embedding FLOAT[768]
);
CREATE TABLE sketch (
  chat_id INTEGER PRIMARY KEY,
  summary TEXT NOT NULL,
  centroid BLOB NOT NULL,
  updated_at INTEGER NOT NULL
);
```

Runs entirely locally. No Firebase in the desktop app.

### 8.7 Neuron map UI

AnuMemory is shown as a brain: every memory item is a glowing neuron (dot) on a near-black background.

- Neurons cluster by topic similarity; similar ones sit near each other, and some are joined by faint lines (links).
- Colour per partition: fact\_store blue, decision\_log pink, thread\_tracker periwinkle, entity\_registry violet, dead\_end\_log orange.
- At default zoom it looks only like clusters of light. Names appear only when zoomed in past a threshold.
- Clicking a neuron selects it (faint ring) and opens it in a right-side panel: partition, title, body, linked items, source chat.
- Controls: zoom in/out, reset, partition legend/filter, search that flies the camera to a neuron.

Implementation: render on the GPU (wgpu) with instanced circles. Compute positions with a force layout (embedding similarity + links) in a background Rust task and cache them in SQLite, so the map opens instantly. Draw labels only for neurons on screen above the zoom threshold.

## 9. Visual design: the "slate" theme

Inspired by getartcraft.com. Its character comes from square corners, monospace uppercase labels, hairline framing and scroll-aware navigation.

### Tokens

| Token | Value |
| --- | --- |
| bg | #131316 |
| sunken | #0a0a0b |
| panel | #16161a |
| surface / user bubble | #1d1d20 |
| hover | #1f1f23 |
| line (hairline) | white at 9% |
| line-strong | white at 22% |
| ink | #ffffff |
| muted | #a1a1aa |
| faint | #5c5c66 (check contrast for text) |
| accent | #7b9cf5 (use sparingly) |
| warn bg / line | amber at 7% / 25% |
| radius | 0 everywhere (except app icons) |
| shadows, glows | none |

### Typography

- Display: very wide heavy grotesk (Unbounded or Clash Display) for screen titles.
- Labels: JetBrains Mono, 11 px, uppercase, letter-spacing 0.16em, muted colour. Used for nav, trace lines, source strips, meta and section headers.
- Body: Inter, generous line height (\~1.7 for replies).
- Optional accent: italic serif (Instrument Serif) for one phrase in empty states.

All fonts are embedded in the binary.

### Signature elements

- Section header bar on every screen: `03 / CHAT TITLE` (muted number, bright title), meta on the right fading out with a gradient mask, hairline below.
- Rail: icon column; active item is a white filled square with a black icon. No glow.
- Buttons: primary is solid white with black bold mono uppercase text; secondary is transparent with a 1 px light border.
- Frame lines: hairlines dividing areas, with small `+` crosshair marks where lines cross (settings window corners, frame edges).
- Scroll ruler on the thread's right edge: tick marks every 5% with tiny mono numbers and a blue window showing the current position percentage.
- Turn index (scroll-spy): list of the user's messages on the right edge; the active one is enlarged, others small; clicking jumps to it.

### Screens

1. Chat: rail, chat list sidebar, header bar, thread column (\~720 px), composer, scroll ruler.
   - Assistant reply: plain text, no container.
   - User message: right-aligned square block, max \~78% width, hairline border.
   - Trace: single collapsible mono line.
   - Sources: "Searched the web" strip that expands into hairline rows (favicon or domain initial, title, domain). Numbered citations in the text link to these.
   - Margin notes: short muted notes beside cited paragraphs, separated by a hairline.
   - Approval card: warn-tinted panel with one hairline, no heavy border.
   - Composer: one square bar; attach (+) on the left; model pill (Auto / specific model), Tools popover and Send (white block) on the right; footer hint line underneath. Send becomes Stop while streaming.
2. Settings: centred floating square window over a blurred, dimmed backdrop. Tabs: General, Models, Connectors, Skills, Memory, About.
3. Skills & harness: installed skills list; harness view showing the four stages and limits.
4. AnuMemory: neuron map with a detail panel (section 8.7).

Other themes (dark, light, plum, lumen) can be added later as token sets; components must never hardcode colours, radii or shadows.

## 10. Web search and citations

- Search runs as a tool (provider configurable). Results are stored as source records: id, url, title, domain, retrieved\_at, snippet.
- The model must cite with numbered markers. The UI renders markers as accent superscripts that highlight the matching source row, and shows margin notes beside cited paragraphs.
- Sources are saved with the message so old chats still show them.

## 11. Performance requirements

- Cold start to usable chat screen: under 1 second on a mid-range laptop.
- Idle memory: under 150 MB.
- Installer size: under \~20 MB (excluding optional models).
- Streaming: batch token updates per frame; never re-layout the whole thread per token.
- Long chats: virtualise the message list (only visible messages laid out).
- Neuron map: smooth zoom and pan at 5,000+ neurons.
- Lazy work: MCP servers, skills and the memory map load only when used.
- Measure each release: startup time, idle RAM, binary size. Keep a simple benchmark log.

## 12. Data, paths and security

- All data in the per-user app folder from the `directories` crate (Windows: `%APPDATA%\Anu\`): `anu.db`, `logs\`, `skills\`, `cache\`.
- Never use paths relative to the working directory.
- API keys and server secrets only in the OS keychain (`keyring`). Never written to the database, logs or config files.
- Logs must redact keys and must not contain full message text by default.
- Database migrations are versioned and run at startup with a backup copy taken first.
- Export / import: one command zips the database and skills folder for moving to another machine (for example a future MacBook). Store relative paths only so the export is portable across Windows and macOS.

## 13. Build, packaging and install

- Release build: `cargo build --release` → `target\release\anu.exe`.
- Static C runtime on Windows so it runs on any PC: in `.cargo\config.toml` set `rustflags = ["-C", "target-feature=+crt-static"]` for `x86_64-pc-windows-msvc`.
- Assets (fonts, icons) embedded with `include_bytes!`.
- Installer: cargo-packager with NSIS on Windows (Start menu entry, desktop shortcut, uninstaller, app icon); DMG for macOS later.
- Unsigned builds will show the Windows SmartScreen prompt; code signing only if the app is distributed.
- Updates in v1: reinstall over the old version; data in AppData survives. Auto-update is a later item.

## 14. Testing

- Unit tests in `anu-core` for router decisions, memory partition logic, link handling and citation parsing.
- Provider tests against recorded responses (no live API calls in CI).
- MCP tests with a small fake stdio server.
- Memory regression set: sample conversations with the expected diary entries, to catch tagging drift.
- Manual checklist per release: install on a clean Windows user, first-run setup, add API key, chat, tool call with approval, memory map opens, export/import round trip.

## 15. Milestones

1. Spike (1 weekend): iced window with composer, one streamed Gemini reply rendered as markdown, text selection working. Decide whether iced is good enough.
2. Core chat: providers, routing, chat storage, slate theme, sidebar, header bar.
3. Harness and MCP: agent loop with stages, approvals, trace line, stdio MCP client, Connectors settings.
4. AnuMemory v1: diary partitions, sketch, LLM tagging, agency-driven retrieval tools, notebook links.
5. Neuron map: GPU renderer, cached layout, zoom-to-reveal labels, detail panel.
6. Search and citations, skills, scroll ruler and turn index.
7. Packaging, export/import, performance pass, first installer.
8. Later: Craft app connectors, Obsidian mirroring, graph neural network work on memory, LoRA procedural memory, macOS build.

## 16. Open questions

- Final choice between iced and gpui after the spike.
- Embedding model for memory (API embeddings vs a small local model).
- Which Llama host to use for tier 1.
- Exact zoom threshold and clustering method for the neuron map.
- Whether to support Bengali and Hindi input in v1 (test IME early).

## 17. Rules for anyone working on this

- Keep logic in `anu-core` and UI in `anu-ui`; no network or disk work on the UI thread.
- Never hardcode a colour, radius or shadow in a component; use theme tokens.
- Never store secrets outside the keychain.
- Every side-effecting tool call needs an approval path.
- Prefer small, reviewable changes with clear commit messages.
- Measure performance before and after anything that might slow startup or streaming.
