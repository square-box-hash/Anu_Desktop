import React, { useEffect, useMemo, useRef, useState } from 'react';
import { SlidersHorizontal, Plus, ChevronDown, ChevronRight, Paperclip, Download, Play, X } from 'lucide-react';
import {
  ApiFormat,
  ChatThread,
  ChatTurn,
  HarnessConfig,
  McpConnector,
  MemoryItem,
  MemoryLink,
  ProviderEntry,
  RoutingSlots,
  SearchProviderConfig,
  SkillItem,
  UsageEntry,
  createSamplePreviewData,
} from './types/anu';
import { MarkdownRenderer } from './components/MarkdownRenderer';
import { AnuMemoryCanvas } from './components/AnuMemoryCanvas';
import { SkillsHarnessView } from './components/SkillsHarnessView';
import { SettingsModal } from './components/SettingsModal';

type NavView = 'chats' | 'memory' | 'skills';
type PreviewMode = 'spike' | 'v1';

const STORAGE_KEY = 'anu_desktop_preview_v1';

export default function App() {
  const [mode, setMode] = useState<PreviewMode>('v1');
  const [nav, setNav] = useState<NavView>('chats');
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsTab, setSettingsTab] = useState<
    'GENERAL' | 'MODELS' | 'CONNECTORS' | 'SKILLS' | 'MEMORY' | 'ABOUT'
  >('MODELS');

  // Blank initial workspace state
  const [chats, setChats] = useState<ChatThread[]>([]);
  const [activeChatId, setActiveChatId] = useState<string | null>(null);
  const [neurons, setNeurons] = useState<MemoryItem[]>([]);
  const [links, setLinks] = useState<MemoryLink[]>([]);
  const [skills, setSkills] = useState<SkillItem[]>([]);
  const [connectors, setConnectors] = useState<McpConnector[]>([]);
  const [providers, setProviders] = useState<ProviderEntry[]>([]);
  const [slots, setSlots] = useState<RoutingSlots>({
    fast: '',
    standard: '',
    strong: '',
    memory: '',
    embedding: '',
    fallbackEnabled: true,
    maxRetries: 2,
  });
  const [searchConfig, setSearchConfig] = useState<SearchProviderConfig>({
    provider: 'Brave',
    baseUrl: 'https://api.search.brave.com/res/v1/web/search',
    maskedKey: '(none)',
    hasKey: false,
    enabled: false,
    geminiNativeGrounding: true,
  });
  const [usage, setUsage] = useState<UsageEntry[]>([]);
  const [harness, setHarness] = useState<HarnessConfig>({
    maxToolCalls: 8,
    maxWallSeconds: 60,
    requireWriteApproval: true,
    centroidThreshold: 0.78,
  });

  // Ephemeral in-memory key vault (never exported or persisted to backup JSON)
  const keyVaultRef = useRef<Record<string, string>>({});

  // Milestone 1 Spike state
  const [spikeConfigOpen, setSpikeConfigOpen] = useState(true);
  const [spikeFormat, setSpikeFormat] = useState<ApiFormat>('OpenAiCompatible');
  const [spikeBaseUrl, setSpikeBaseUrl] = useState('https://openrouter.ai/api/v1');
  const [spikeModel, setSpikeModel] = useState('meta-llama/llama-3.3-70b-instruct');
  const [spikeKey, setSpikeKey] = useState('');
  const [spikeTurns, setSpikeTurns] = useState<ChatTurn[]>([]);
  const [spikeInput, setSpikeInput] = useState('');
  const [spikeStreaming, setSpikeStreaming] = useState(false);

  // V1 Chat UI state
  const [composerText, setComposerText] = useState('');
  const [selectedTierOverride, setSelectedTierOverride] = useState<string>('AUTO');
  const [tierMenuOpen, setTierMenuOpen] = useState(false);
  const [toolsMenuOpen, setToolsMenuOpen] = useState(false);
  const [webSearchEnabled, setWebSearchEnabled] = useState(true);
  const [memoryEnabled, setMemoryEnabled] = useState(true);
  const [isStreaming, setIsStreaming] = useState(false);
  const [expandedTraces, setExpandedTraces] = useState<Record<string, boolean>>({});
  const [expandedSources, setExpandedSources] = useState<Record<string, boolean>>({});
  const [selectModeTurns, setSelectModeTurns] = useState<Record<string, boolean>>({});
  const [scrollPct, setScrollPct] = useState(0);
  const [statusToast, setStatusToast] = useState<string | null>(null);
  const [videoOpen, setVideoOpen] = useState(false);

  const streamTimerRef = useRef<number | null>(null);
  const threadScrollRef = useRef<HTMLDivElement | null>(null);

  // Restore non-secret workspace state from localStorage if present
  useEffect(() => {
    try {
      const raw = localStorage.getItem(STORAGE_KEY);
      if (!raw) return;
      const parsed = JSON.parse(raw);
      if (Array.isArray(parsed.chats)) setChats(parsed.chats);
      if (parsed.activeChatId) setActiveChatId(parsed.activeChatId);
      if (Array.isArray(parsed.neurons)) setNeurons(parsed.neurons);
      if (Array.isArray(parsed.links)) setLinks(parsed.links);
      if (Array.isArray(parsed.skills)) setSkills(parsed.skills);
      if (Array.isArray(parsed.connectors)) setConnectors(parsed.connectors);
      if (Array.isArray(parsed.providers)) setProviders(parsed.providers);
      if (parsed.slots) setSlots(parsed.slots);
      if (parsed.searchConfig) setSearchConfig(parsed.searchConfig);
      if (Array.isArray(parsed.usage)) setUsage(parsed.usage);
      if (parsed.harness) setHarness(parsed.harness);
    } catch {
      // Ignore corrupt local state
    }
  }, []);

  useEffect(() => {
    try {
      localStorage.setItem(
        STORAGE_KEY,
        JSON.stringify({
          chats,
          activeChatId,
          neurons,
          links,
          skills,
          connectors,
          providers,
          slots,
          searchConfig,
          usage,
          harness,
        }),
      );
    } catch {
      // Ignore quota errors
    }
  }, [
    chats,
    activeChatId,
    neurons,
    links,
    skills,
    connectors,
    providers,
    slots,
    searchConfig,
    usage,
    harness,
  ]);

  const showToast = (msg: string) => {
    setStatusToast(msg);
    window.setTimeout(() => setStatusToast(null), 2600);
  };

  const activeChat = useMemo(
    () => chats.find((c) => c.id === activeChatId) ?? null,
    [chats, activeChatId],
  );

  const availableToolNames = useMemo(() => {
    const list = ['memory.search', 'memory.get', 'memory.compare', 'search.web'];
    for (const c of connectors) {
      if (c.enabled) {
        for (const t of c.tools) {
          list.push(t.name);
        }
      }
    }
    return list;
  }, [connectors]);

  const loadSampleData = () => {
    const sample = createSamplePreviewData();
    setChats(sample.chats);
    setActiveChatId(sample.chats[0].id);
    setNeurons(sample.neurons);
    setLinks(sample.links);
    setSkills(sample.skills);
    setConnectors(sample.connectors);
    setProviders(sample.providers);
    setSlots(sample.slots);
    setUsage(sample.usage);
    showToast('Loaded reference preview data (NCSC chat + 230 neurons).');
  };

  const clearToBlankSlate = () => {
    setChats([]);
    setActiveChatId(null);
    setNeurons([]);
    setLinks([]);
    setSkills([]);
    setConnectors([]);
    setProviders([]);
    setUsage([]);
    setSlots({
      fast: '',
      standard: '',
      strong: '',
      memory: '',
      embedding: '',
      fallbackEnabled: true,
      maxRetries: 2,
    });
    keyVaultRef.current = {};
    localStorage.removeItem(STORAGE_KEY);
    showToast('Workspace reset to blank slate.');
  };

  const handleExportWorkspace = () => {
    const payload = {
      exportedAt: new Date().toISOString(),
      note: 'API keys are stored exclusively in OS keychain and excluded from exports.',
      chats,
      neurons,
      links,
      skills,
      connectors,
      providers: providers.map(({ maskedKey: _mk, ...rest }) => rest),
      slots,
      usage,
    };
    const blob = new Blob([JSON.stringify(payload, null, 2)], {
      type: 'application/json',
    });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = 'anu-workspace-export.json';
    a.click();
    URL.revokeObjectURL(url);
    showToast('Exported workspace JSON (keys excluded).');
  };

  const stopStreaming = () => {
    if (streamTimerRef.current !== null) {
      window.clearInterval(streamTimerRef.current);
      streamTimerRef.current = null;
    }
    setIsStreaming(false);
    setSpikeStreaming(false);
    setSpikeTurns((prev) =>
      prev.map((t) => ({ ...t, streaming: false })),
    );
    if (activeChatId) {
      setChats((prev) =>
        prev.map((c) =>
          c.id === activeChatId
            ? {
                ...c,
                turns: c.turns.map((t) => ({ ...t, streaming: false })),
              }
            : c,
        ),
      );
    }
  };

  // Milestone 1 Spike simulated/BYOK stream
  const sendSpikePrompt = (customPrompt?: string) => {
    const prompt = (customPrompt ?? spikeInput).trim();
    if (!prompt || spikeStreaming) return;
    setSpikeInput('');

    const turnId = `spike-${Date.now()}`;
    const newTurn: ChatTurn = {
      id: turnId,
      userPrompt: prompt,
      assistantMarkdown: '',
      streaming: true,
      modelLabel: spikeModel,
    };
    setSpikeTurns((prev) => [...prev, newTurn]);
    setSpikeStreaming(true);

    const sampleReply = `### Streamed Response (${spikeFormat})\n\nReceived prompt: **${prompt.slice(0, 80)}**\n\nThis mirrors \`anu-ui\` (\`iced 0.14\`) receiving \`StreamEvent::Token\` chunks from \`anu-core\` over \`tokio::sync::mpsc\`:\n\n- **Embedded Typography**: \`Unbounded\` headings, \`Inter\` body prose, and \`JetBrains Mono\` labels\n- **Selection**: Toggle \`SELECT TEXT\` below to drag-select across lines and \`Ctrl+C\` copy\n\n\`\`\`rust\n// anu-core::providers::Provider stream loop\nwhile let Some(event) = rx.recv().await {\n    match event {\n        StreamEvent::Token(tok) => markdown.push_str(&tok),\n        StreamEvent::Done => break,\n        _ => {}\n    }\n}\n\`\`\``;

    const tokens = sampleReply.split(/(?<=\s)/);
    let idx = 0;
    const started = performance.now();

    streamTimerRef.current = window.setInterval(() => {
      if (idx >= tokens.length) {
        if (streamTimerRef.current !== null) {
          window.clearInterval(streamTimerRef.current);
          streamTimerRef.current = null;
        }
        const elapsed = Number(((performance.now() - started) / 1000).toFixed(1));
        setSpikeStreaming(false);
        setSpikeTurns((prev) =>
          prev.map((t) =>
            t.id === turnId
              ? {
                  ...t,
                  streaming: false,
                  latencySec: elapsed,
                  tokensIn: Math.max(24, prompt.length * 2),
                  tokensOut: 148,
                }
              : t,
          ),
        );
        return;
      }
      const chunk = tokens.slice(idx, idx + 2).join('');
      idx += 2;
      setSpikeTurns((prev) =>
        prev.map((t) =>
          t.id === turnId
            ? { ...t, assistantMarkdown: t.assistantMarkdown + chunk }
            : t,
        ),
      );
    }, 35);
  };

  // Full V1 Chat submit
  const sendV1Prompt = () => {
    const prompt = composerText.trim();
    if (!prompt || isStreaming) return;
    setComposerText('');

    let targetChatId = activeChatId;
    if (!targetChatId) {
      targetChatId = `chat-${Date.now()}`;
      const newChat: ChatThread = {
        id: targetChatId,
        title: prompt.slice(0, 34),
        updatedAt: 'Now',
        sketchSummary: `Active topic: ${prompt.slice(0, 60)}`,
        turns: [],
      };
      setChats((prev) => [newChat, ...prev]);
      setActiveChatId(targetChatId);
    }

    const turnId = `turn-${Date.now()}`;
    const resolvedTier =
      selectedTierOverride === 'AUTO'
        ? prompt.length > 90 || /code|rust|fft|math|sql/i.test(prompt)
          ? 'TIER 3'
          : 'TIER 2'
        : selectedTierOverride;

    const newTurn: ChatTurn = {
      id: turnId,
      userPrompt: prompt,
      assistantMarkdown: '',
      streaming: true,
      tierLabel: resolvedTier,
      modelLabel: providers[0]?.models[0]?.id || 'BYOK ROUTED',
      trace: [
        {
          stage: 'think',
          label: '<think> Route',
          detail: `Selected ${resolvedTier} (${
            providers.length ? 'configured BYOK slot' : 'preview simulator'
          })`,
          durationMs: 120,
        },
        {
          stage: 'plan',
          label: '<plan> Tools',
          detail: `Memory=${memoryEnabled ? 'on' : 'off'} · WebSearch=${
            webSearchEnabled ? 'on' : 'off'
          }`,
          durationMs: 75,
        },
      ],
      sources: webSearchEnabled
        ? [
            {
              id: 1,
              title: 'Anu Desktop Local-First Architecture Reference',
              domain: 'anu-core.local',
              url: 'https://anu-core.local',
              snippet: 'Compressed sketch + 5-partition memory diary.',
            },
          ]
        : undefined,
      marginNotes: webSearchEnabled
        ? [
            {
              citationId: 1,
              label: 'NOTE · SKETCH CONTEXT',
              text: 'Consulted compressed sketch instead of full chat history.',
            },
          ]
        : undefined,
      pendingApproval:
        harness.requireWriteApproval && /write|save|create|delete|ingest/i.test(prompt)
          ? {
              toolName: 'filesystem.write_note',
              serverName: connectors[0]?.name || 'Local MCP',
              argsSummary: `path="~/notes/anu-summary.md" bytes=412`,
            }
          : undefined,
    };

    const chatIdSnap = targetChatId;
    setChats((prev) =>
      prev.map((c) =>
        c.id === chatIdSnap ? { ...c, turns: [...c.turns, newTurn] } : c,
      ),
    );
    setIsStreaming(true);

    const replyBody = `Processed **${prompt}** through the 4-stage harness (\`<think>\` → \`<plan>\` → \`<verify>\` → \`<reframe>\`).[1]\n\n${
      providers.length === 0
        ? '> Note: No BYOK provider key is configured yet in `04 / SETTINGS → MODELS`, so this is a local Slate UI preview response.'
        : `Routed via **${providers[0].name}** (\`${providers[0].models[0]?.id ?? 'custom'}\`).`
    }\n\n\`\`\`rust\n// Sketch + targeted memory lookup keeps token usage bounded\nlet sketch = store.load_sketch(chat_id)?;\nlet hits = memory.search(&sketch, query, 4)?;\n\`\`\``;

    const tokens = replyBody.split(/(?<=\s)/);
    let idx = 0;
    const started = performance.now();

    streamTimerRef.current = window.setInterval(() => {
      if (idx >= tokens.length) {
        if (streamTimerRef.current !== null) {
          window.clearInterval(streamTimerRef.current);
          streamTimerRef.current = null;
        }
        const sec = Number(((performance.now() - started) / 1000).toFixed(1));
        setIsStreaming(false);
        setChats((prev) =>
          prev.map((c) =>
            c.id === chatIdSnap
              ? {
                  ...c,
                  turns: c.turns.map((t) =>
                    t.id === turnId
                      ? {
                          ...t,
                          streaming: false,
                          latencySec: sec,
                          tokensIn: 310,
                          tokensOut: 165,
                          costUsd: 0.0004,
                        }
                      : t,
                  ),
                }
              : c,
          ),
        );
        setUsage((prev) => [
          {
            id: `u-${Date.now()}`,
            timestamp: 'Just now',
            chatTitle: prompt.slice(0, 28),
            providerName: providers[0]?.name || 'Preview Simulator',
            modelId: providers[0]?.models[0]?.id || 'preview-model',
            tier: resolvedTier,
            tokensIn: 310,
            tokensOut: 165,
            costUsd: 0.0004,
            latencyMs: Math.round(sec * 1000),
          },
          ...prev,
        ]);
        return;
      }
      const chunk = tokens.slice(idx, idx + 3).join('');
      idx += 3;
      setChats((prev) =>
        prev.map((c) =>
          c.id === chatIdSnap
            ? {
                ...c,
                turns: c.turns.map((t) =>
                  t.id === turnId
                    ? { ...t, assistantMarkdown: t.assistantMarkdown + chunk }
                    : t,
                ),
              }
            : c,
        ),
      );
    }, 32);
  };

  const handleThreadScroll = () => {
    const el = threadScrollRef.current;
    if (!el) return;
    const max = el.scrollHeight - el.clientHeight;
    if (max <= 0) {
      setScrollPct(0);
      return;
    }
    setScrollPct(Math.round((el.scrollTop / max) * 100));
  };

  return (
    <div className="flex h-screen w-screen overflow-hidden bg-[#131316] text-white">
      {/* Left Navigation Rail */}
      <aside className="flex w-14 shrink-0 flex-col items-center justify-between border-r border-white/[0.09] bg-[#0a0a0b] py-3">
        <div className="flex flex-col items-center gap-3">
          <div
            title="Anu Desktop"
            className="flex h-9 w-9 items-center justify-center font-display text-lg font-extrabold tracking-tight text-white"
          >
            A
          </div>

          <button
            type="button"
            onClick={() => setNav('chats')}
            title="Chats"
            className={`flex h-9 w-9 items-center justify-center font-mono text-xs transition-colors ${
              nav === 'chats'
                ? 'bg-white font-bold text-black'
                : 'text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-white'
            }`}
          >
            C
          </button>

          <button
            type="button"
            onClick={() => {
              setMode('v1');
              setNav('memory');
            }}
            title="AnuMemory"
            className={`flex h-9 w-9 items-center justify-center font-mono text-xs transition-colors ${
              mode === 'v1' && nav === 'memory'
                ? 'bg-white font-bold text-black'
                : 'text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-white'
            }`}
          >
            M
          </button>

          <button
            type="button"
            onClick={() => {
              setMode('v1');
              setNav('skills');
            }}
            title="Skills & Harness"
            className={`flex h-9 w-9 items-center justify-center font-mono text-xs transition-colors ${
              mode === 'v1' && nav === 'skills'
                ? 'bg-white font-bold text-black'
                : 'text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-white'
            }`}
          >
            T
          </button>
        </div>

        <button
          type="button"
          onClick={() => {
            setSettingsTab('MODELS');
            setSettingsOpen(true);
          }}
          title="Settings"
          className="flex h-9 w-9 items-center justify-center border border-white/[0.09] text-[#a1a1aa] hover:border-white/[0.22] hover:bg-[#1f1f23] hover:text-white"
        >
          <SlidersHorizontal className="h-4 w-4" />
        </button>
      </aside>

      {/* Main Content Area */}
      <div className="flex min-w-0 flex-1 flex-col">
        {/* Preview Scope Strip (Spike vs Full V1) */}
        <div className="flex h-9 shrink-0 items-center justify-between border-b border-white/[0.09] bg-[#0a0a0b] px-4">
          <div className="flex items-center gap-3 font-mono text-[10px] uppercase tracking-[0.16em] text-[#a1a1aa]">
            <span>RUST WORKSPACE PREVIEW</span>
            <span className="text-white/25">·</span>
            <span className="text-[#7b9cf5]">ANU-CORE + ANU-UI (ICED) + ANU-GRAPH (WGPU)</span>
          </div>
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              onClick={() => setVideoOpen(true)}
              className="flex items-center gap-1.5 border border-white/[0.09] px-2.5 py-1 font-mono text-[10px] uppercase tracking-[0.14em] text-[#7b9cf5] hover:border-white/[0.22] hover:bg-[#1f1f23]"
            >
              <Play className="h-3 w-3" />
              SANDBOX RECORDING
            </button>
            <a
              href="/anu-desktop-spike.zip"
              download="anu-desktop-spike.zip"
              className="flex items-center gap-1.5 border border-white/[0.09] px-2.5 py-1 font-mono text-[10px] uppercase tracking-[0.14em] text-[#a1a1aa] hover:border-white/[0.22] hover:bg-[#1f1f23] hover:text-white"
            >
              <Download className="h-3 w-3" />
              RUST .ZIP
            </a>
            <span className="mx-1 h-3 w-px bg-white/[0.09]" />
            <button
              type="button"
              onClick={() => {
                setMode('spike');
                setNav('chats');
              }}
              className={`px-3 py-1 font-mono text-[10px] uppercase tracking-[0.14em] ${
                mode === 'spike'
                  ? 'bg-white font-bold text-black'
                  : 'border border-white/[0.09] text-[#a1a1aa] hover:text-white'
              }`}
            >
              MILESTONE 1 SPIKE
            </button>
            <button
              type="button"
              onClick={() => setMode('v1')}
              className={`px-3 py-1 font-mono text-[10px] uppercase tracking-[0.14em] ${
                mode === 'v1'
                  ? 'bg-white font-bold text-black'
                  : 'border border-white/[0.09] text-[#a1a1aa] hover:text-white'
              }`}
            >
              FULL V1 PREVIEW
            </button>
          </div>
        </div>

        {/* Active Screen */}
        <div className="min-h-0 flex-1">
          {mode === 'spike' ? (
            /* Exact visual mirror of compiled crates/anu-ui/src/main.rs Spike */
            <div className="flex h-full flex-col bg-[#131316]">
              {/* Spike Header */}
              <div className="flex h-12 shrink-0 items-center justify-between border-b border-white/[0.09] bg-[#0a0a0b] px-6">
                <div className="flex items-center gap-2 font-mono text-[11px] uppercase tracking-[0.16em]">
                  <span className="text-[#a1a1aa]">01 /</span>
                  <span className="font-bold text-white">ANU SPIKE</span>
                </div>
                <div className="flex items-center gap-3">
                  <span className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#a1a1aa]">
                    {spikeFormat.toUpperCase()} · {spikeModel.toUpperCase()}
                  </span>
                  <button
                    type="button"
                    onClick={() => setSpikeConfigOpen((v) => !v)}
                    className={`px-3 py-1.5 font-mono text-[10px] font-bold uppercase tracking-[0.14em] ${
                      spikeConfigOpen
                        ? 'bg-white text-black'
                        : 'border border-white/[0.14] text-white hover:bg-[#1f1f23]'
                    }`}
                  >
                    {spikeConfigOpen ? 'HIDE CONFIG' : 'BYOK CONFIG'}
                  </button>
                </div>
              </div>

              {/* Spike BYOK Config Bar */}
              {spikeConfigOpen && (
                <div className="border-b border-white/[0.09] bg-[#16161a] px-6 py-3.5">
                  <div className="mx-auto max-w-[920px] space-y-3">
                    <div className="flex flex-wrap items-center justify-between gap-3">
                      <div className="flex items-center gap-2">
                        <span className="font-mono text-[10px] uppercase tracking-[0.14em] text-[#a1a1aa]">
                          PROVIDER FORMAT
                        </span>
                        {(
                          [
                            ['OpenAiCompatible', 'OPENAI-COMPATIBLE'],
                            ['Gemini', 'GEMINI'],
                            ['Anthropic', 'ANTHROPIC'],
                          ] as Array<[ApiFormat, string]>
                        ).map(([fmt, lbl]) => (
                          <button
                            key={fmt}
                            type="button"
                            onClick={() => {
                              setSpikeFormat(fmt);
                              if (fmt === 'OpenAiCompatible') {
                                setSpikeBaseUrl('https://openrouter.ai/api/v1');
                                setSpikeModel('meta-llama/llama-3.3-70b-instruct');
                              } else if (fmt === 'Gemini') {
                                setSpikeBaseUrl(
                                  'https://generativelanguage.googleapis.com/v1beta',
                                );
                                setSpikeModel('gemini-2.5-flash');
                              } else {
                                setSpikeBaseUrl('https://api.anthropic.com');
                                setSpikeModel('claude-sonnet-4-20250514');
                              }
                            }}
                            className={`px-3 py-1 font-mono text-[10px] font-bold uppercase tracking-[0.12em] ${
                              spikeFormat === fmt
                                ? 'bg-white text-black'
                                : 'border border-white/[0.09] text-white hover:bg-[#1f1f23]'
                            }`}
                          >
                            {lbl}
                          </button>
                        ))}
                      </div>
                      <span className="font-mono text-[10px] uppercase tracking-[0.14em] text-[#7b9cf5]">
                        KEYCHAIN · {spikeKey ? 'SET (MASKED)' : 'NOT SET'}
                      </span>
                    </div>

                    <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
                      <input
                        value={spikeBaseUrl}
                        onChange={(e) => setSpikeBaseUrl(e.target.value)}
                        placeholder="Base URL"
                        className="border border-white/[0.09] bg-[#0a0a0b] px-3 py-2 font-mono text-xs text-white outline-none focus:border-white/[0.22]"
                      />
                      <input
                        value={spikeModel}
                        onChange={(e) => setSpikeModel(e.target.value)}
                        placeholder="Model ID"
                        className="border border-white/[0.09] bg-[#0a0a0b] px-3 py-2 font-mono text-xs text-white outline-none focus:border-white/[0.22]"
                      />
                      <input
                        type="password"
                        value={spikeKey}
                        onChange={(e) => setSpikeKey(e.target.value)}
                        placeholder="API Key (OS keychain in Rust binary)"
                        className="border border-white/[0.09] bg-[#0a0a0b] px-3 py-2 font-mono text-xs text-white outline-none focus:border-white/[0.22]"
                      />
                    </div>
                  </div>
                </div>
              )}

              {/* Spike Thread */}
              <div className="min-h-0 flex-1 overflow-y-auto px-6 py-8">
                {spikeTurns.length === 0 ? (
                  <div className="mx-auto flex h-full max-w-[560px] flex-col justify-center">
                    <h1 className="font-display text-[22px] font-bold text-white">
                      Anu Desktop — Milestone 1
                    </h1>
                    <p className="mt-3 text-[15px] leading-[1.7] text-[#a1a1aa]">
                      This mirrors the compiled <span className="font-mono text-white">anu-ui</span>{' '}
                      (<span className="font-mono text-white">iced 0.14</span>) binary. Send a prompt
                      below to watch live Markdown streaming, copyable code blocks, and{' '}
                      <span className="font-mono text-white">SELECT TEXT</span> mode.
                    </p>
                    <button
                      type="button"
                      onClick={() =>
                        sendSpikePrompt('Show how anu-core streams Markdown into iced')
                      }
                      className="mt-5 w-fit border border-white/[0.22] px-4 py-2 font-mono text-[11px] uppercase tracking-[0.14em] text-white hover:bg-[#1f1f23]"
                    >
                      RUN SAMPLE STREAM TEST
                    </button>
                  </div>
                ) : (
                  <div className="mx-auto max-w-[720px] space-y-7">
                    {spikeTurns.map((turn) => (
                      <div key={turn.id} className="space-y-4">
                        <div className="flex justify-end">
                          <div className="max-w-[78%] border border-white/[0.09] bg-[#1d1d20] px-4 py-3 text-[15px] leading-[1.6] text-white">
                            {turn.userPrompt}
                          </div>
                        </div>

                        {turn.assistantMarkdown === '' && turn.streaming ? (
                          <div className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#7b9cf5]">
                            STREAMING...
                          </div>
                        ) : (
                          <MarkdownRenderer
                            markdown={turn.assistantMarkdown}
                            selectMode={Boolean(selectModeTurns[turn.id])}
                          />
                        )}

                        <div className="flex items-center justify-between pt-1">
                          <span className="font-mono text-[10px] uppercase tracking-[0.14em] text-[#71717a] tabular-nums">
                            {turn.streaming
                              ? 'STREAMING'
                              : `${turn.latencySec ?? 0.8} S · ${turn.tokensIn ?? 32} IN · ${
                                  turn.tokensOut ?? 148
                                } OUT`}
                          </span>
                          <div className="flex items-center gap-2">
                            <button
                              type="button"
                              onClick={() =>
                                setSelectModeTurns((p) => ({
                                  ...p,
                                  [turn.id]: !p[turn.id],
                                }))
                              }
                              className="border border-white/[0.09] px-2.5 py-1 font-mono text-[10px] uppercase tracking-[0.14em] text-[#a1a1aa] hover:border-white/[0.22] hover:text-white"
                            >
                              {selectModeTurns[turn.id] ? 'MARKDOWN VIEW' : 'SELECT TEXT'}
                            </button>
                            <button
                              type="button"
                              onClick={() => {
                                navigator.clipboard?.writeText(turn.assistantMarkdown);
                                showToast('Reply copied to clipboard.');
                              }}
                              className="border border-white/[0.09] px-2.5 py-1 font-mono text-[10px] uppercase tracking-[0.14em] text-[#a1a1aa] hover:border-white/[0.22] hover:text-white"
                            >
                              COPY
                            </button>
                          </div>
                        </div>
                      </div>
                    ))}
                  </div>
                )}
              </div>

              {/* Spike Composer */}
              <div className="px-6 pb-5 pt-2">
                <div className="mx-auto max-w-[720px] border border-white/[0.09] bg-[#16161a] p-2.5">
                  <div className="flex items-end gap-3">
                    <textarea
                      rows={1}
                      value={spikeInput}
                      onChange={(e) => setSpikeInput(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === 'Enter' && !e.shiftKey) {
                          e.preventDefault();
                          sendSpikePrompt();
                        }
                      }}
                      placeholder="Ask Anu"
                      className="min-h-[38px] flex-1 resize-none bg-transparent px-2.5 py-2 text-[15px] text-white placeholder-[#71717a] outline-none"
                    />
                    {spikeStreaming ? (
                      <button
                        type="button"
                        onClick={stopStreaming}
                        className="bg-white px-5 py-2.5 font-mono text-[11px] font-bold uppercase tracking-[0.16em] text-black hover:bg-neutral-200"
                      >
                        STOP
                      </button>
                    ) : (
                      <button
                        type="button"
                        onClick={() => sendSpikePrompt()}
                        className="bg-white px-5 py-2.5 font-mono text-[11px] font-bold uppercase tracking-[0.16em] text-black hover:bg-neutral-200"
                      >
                        SEND
                      </button>
                    )}
                  </div>
                </div>
                <div className="mt-2 text-center font-mono text-[10px] uppercase tracking-[0.16em] text-[#71717a]">
                  ENTER TO SEND · SHIFT+ENTER FOR A NEW LINE
                </div>
              </div>
            </div>
          ) : nav === 'memory' ? (
            <AnuMemoryCanvas
              neurons={neurons}
              links={links}
              onAddNeuron={(item) => {
                const newNeuron: MemoryItem = {
                  ...item,
                  id: (neurons[neurons.length - 1]?.id ?? 0) + 1,
                  x: (Math.random() - 0.5) * 180,
                  y: (Math.random() - 0.5) * 140,
                };
                setNeurons((prev) => [...prev, newNeuron]);
                showToast(`Added neuron "${newNeuron.title}".`);
              }}
              onJumpToChat={(chatId) => {
                setActiveChatId(chatId);
                setNav('chats');
              }}
              onLoadDemo={loadSampleData}
            />
          ) : nav === 'skills' ? (
            <SkillsHarnessView
              skills={skills}
              harness={harness}
              availableTools={availableToolNames}
              onToggleSkill={(id) =>
                setSkills((prev) =>
                  prev.map((s) =>
                    s.id === id ? { ...s, enabled: !s.enabled } : s,
                  ),
                )
              }
              onAddSkill={(s) =>
                setSkills((prev) => [
                  ...prev,
                  { ...s, id: `skill-${Date.now()}` },
                ])
              }
              onUpdateHarness={setHarness}
              onLoadDemo={loadSampleData}
            />
          ) : (
            /* Full V1 Chat View matching Chat___slate_1x_4c7c3073.png */
            <div className="flex h-full bg-[#131316]">
              {/* Chat List Sidebar */}
              <div className="flex w-[248px] shrink-0 flex-col border-r border-white/[0.09] bg-[#131316]">
                <div className="flex h-12 items-center justify-between border-b border-white/[0.09] px-5">
                  <div className="flex items-center gap-2 font-mono text-[11px] uppercase tracking-[0.16em]">
                    <span className="text-[#a1a1aa]">01 /</span>
                    <span className="font-bold text-white">CHATS</span>
                  </div>
                  <button
                    type="button"
                    onClick={() => {
                      const id = `chat-${Date.now()}`;
                      setChats((prev) => [
                        {
                          id,
                          title: 'Untitled chat',
                          updatedAt: 'Now',
                          sketchSummary: 'Fresh conversation sketch.',
                          turns: [],
                        },
                        ...prev,
                      ]);
                      setActiveChatId(id);
                    }}
                    title="New chat"
                    className="flex h-6 w-6 items-center justify-center border border-white/[0.09] text-[#a1a1aa] hover:border-white/[0.22] hover:text-white"
                  >
                    <Plus className="h-3.5 w-3.5" />
                  </button>
                </div>

                <div className="flex-1 overflow-y-auto divide-y divide-white/[0.09]">
                  {chats.length === 0 ? (
                    <div className="p-5 font-mono text-[11px] leading-relaxed text-[#71717a]">
                      NO CHATS YET.
                      <br />
                      START BELOW OR LOAD PREVIEW DATA.
                    </div>
                  ) : (
                    chats.map((c) => {
                      const active = c.id === activeChatId;
                      return (
                        <button
                          key={c.id}
                          type="button"
                          onClick={() => setActiveChatId(c.id)}
                          className={`flex w-full items-center px-5 py-3.5 text-left text-[13.5px] transition-colors ${
                            active
                              ? 'bg-[#1d1d20] font-semibold text-white'
                              : 'text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-white'
                          }`}
                        >
                          <span className="truncate">{c.title}</span>
                        </button>
                      );
                    })
                  )}
                </div>
              </div>

              {/* Chat Thread + Scroll Ruler */}
              <div className="flex min-w-0 flex-1 flex-col">
                {/* Thread Header Bar */}
                <div className="flex h-12 shrink-0 items-center justify-between border-b border-white/[0.09] bg-[#131316] px-7">
                  <div className="flex items-center gap-2 font-mono text-[11px] uppercase tracking-[0.16em]">
                    <span className="text-[#a1a1aa]">03 /</span>
                    <span className="font-bold text-white">
                      {(activeChat?.title || 'NEW WORKSPACE').toUpperCase()}
                    </span>
                  </div>
                  <div
                    className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#a1a1aa] tabular-nums"
                    style={{
                      maskImage:
                        'linear-gradient(90deg, black 65%, transparent 100%)',
                    }}
                  >
                    {activeChat?.turns[activeChat.turns.length - 1]?.modelLabel ||
                      'BYOK AUTO'}{' '}
                    ·{' '}
                    {activeChat?.turns[activeChat.turns.length - 1]?.tierLabel ||
                      'BLANK SLATE'}{' '}
                    ·{' '}
                    {activeChat?.turns.reduce(
                      (s, t) => s + (t.tokensIn || 0) + (t.tokensOut || 0),
                      0,
                    ) || 0}{' '}
                    TOKENS
                  </div>
                </div>

                {/* Thread Body + Right Scroll Ruler */}
                <div className="relative flex min-h-0 flex-1">
                  <div
                    ref={threadScrollRef}
                    onScroll={handleThreadScroll}
                    className="min-w-0 flex-1 overflow-y-auto px-8 py-10"
                  >
                    {!activeChat || activeChat.turns.length === 0 ? (
                      <div className="mx-auto flex h-full max-w-[600px] flex-col justify-center">
                        <div className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#7b9cf5]">
                          BLANK FIRST-RUN WORKSPACE
                        </div>
                        <h1 className="mt-3 font-display text-[26px] font-bold tracking-tight text-white">
                          Ready for BYOK &amp; MCP
                        </h1>
                        <p className="mt-3 text-[15px] leading-[1.7] text-[#a1a1aa]">
                          Configure your OpenAI-compatible, Gemini, or Anthropic API keys,
                          attach local <span className="font-mono text-white">stdio</span> or
                          Streamable HTTP MCP servers, and send a prompt below.
                        </p>
                        <div className="mt-6 flex flex-wrap gap-3">
                          <button
                            type="button"
                            onClick={() => {
                              setSettingsTab('MODELS');
                              setSettingsOpen(true);
                            }}
                            className="bg-white px-4 py-2.5 font-mono text-[11px] font-bold uppercase tracking-[0.16em] text-black hover:bg-neutral-200"
                          >
                            ADD BYOK PROVIDER
                          </button>
                          <button
                            type="button"
                            onClick={() => {
                              setSettingsTab('CONNECTORS');
                              setSettingsOpen(true);
                            }}
                            className="border border-white/[0.22] px-4 py-2.5 font-mono text-[11px] uppercase tracking-[0.16em] text-white hover:bg-[#1f1f23]"
                          >
                            ATTACH MCP SERVER
                          </button>
                          <button
                            type="button"
                            onClick={loadSampleData}
                            className="border border-white/[0.09] px-4 py-2.5 font-mono text-[11px] uppercase tracking-[0.16em] text-[#a1a1aa] hover:border-white/[0.22] hover:text-white"
                          >
                            LOAD REFERENCE PREVIEW
                          </button>
                        </div>
                      </div>
                    ) : (
                      <div className="mx-auto max-w-[820px] space-y-10">
                        {activeChat.turns.map((turn) => {
                          const traceOpen = Boolean(expandedTraces[turn.id]);
                          const sourcesOpen = Boolean(expandedSources[turn.id]);
                          return (
                            <div
                              key={turn.id}
                              id={`turn-${turn.id}`}
                              className="space-y-4"
                            >
                              {/* User message bubble */}
                              <div className="flex justify-end">
                                <div className="max-w-[78%] border border-white/[0.09] bg-[#16161a] px-5 py-3.5 text-[15px] leading-[1.6] text-white">
                                  {turn.userPrompt}
                                </div>
                              </div>

                              {/* Collapsible Trace Strip */}
                              {turn.trace && turn.trace.length > 0 && (
                                <div className="border-b border-white/[0.09] pb-2">
                                  <button
                                    type="button"
                                    onClick={() =>
                                      setExpandedTraces((p) => ({
                                        ...p,
                                        [turn.id]: !p[turn.id],
                                      }))
                                    }
                                    className="flex items-center gap-2 font-mono text-[11px] uppercase tracking-[0.16em] text-[#a1a1aa] hover:text-white"
                                  >
                                    {traceOpen ? (
                                      <ChevronDown className="h-3 w-3" />
                                    ) : (
                                      <ChevronRight className="h-3 w-3" />
                                    )}
                                    <span>
                                      CALLED {turn.trace.filter((s) => s.stage === 'tool').length}{' '}
                                      TOOLS, THEN WROTE THE ANSWER · {turn.latencySec ?? 1.2} S
                                    </span>
                                  </button>
                                  {traceOpen && (
                                    <div className="mt-2.5 space-y-1.5 border-t border-white/[0.06] pt-2.5 font-mono text-[11px]">
                                      {turn.trace.map((step, sIdx) => (
                                        <div
                                          key={sIdx}
                                          className="flex items-center justify-between gap-4 text-[#a1a1aa]"
                                        >
                                          <span className="text-white">{step.label}</span>
                                          <span className="flex-1 truncate text-[#71717a]">
                                            {step.detail}
                                          </span>
                                          <span className="tabular-nums text-[#71717a]">
                                            {step.durationMs} ms
                                          </span>
                                        </div>
                                      ))}
                                    </div>
                                  )}
                                </div>
                              )}

                              {/* Collapsible Sources Strip */}
                              {turn.sources && turn.sources.length > 0 && (
                                <div className="border-b border-white/[0.09] pb-2.5">
                                  <button
                                    type="button"
                                    onClick={() =>
                                      setExpandedSources((p) => ({
                                        ...p,
                                        [turn.id]: !p[turn.id],
                                      }))
                                    }
                                    className="flex items-center gap-2 font-mono text-[11px] uppercase tracking-[0.16em] text-[#a1a1aa] hover:text-white"
                                  >
                                    {sourcesOpen ? (
                                      <ChevronDown className="h-3 w-3" />
                                    ) : (
                                      <ChevronRight className="h-3 w-3" />
                                    )}
                                    <span>
                                      SEARCHED THE WEB · {turn.sources.length} SOURCES
                                    </span>
                                  </button>
                                  {sourcesOpen && (
                                    <div className="mt-2.5 divide-y divide-white/[0.09] border border-white/[0.09] bg-[#16161a]">
                                      {turn.sources.map((src) => (
                                        <div
                                          key={src.id}
                                          className="flex items-center justify-between gap-4 px-3.5 py-2.5"
                                        >
                                          <div className="flex min-w-0 items-center gap-3">
                                            <span className="flex h-5 w-5 shrink-0 items-center justify-center border border-white/[0.14] font-mono text-[10px] text-[#7b9cf5]">
                                              {src.id}
                                            </span>
                                            <div className="min-w-0">
                                              <div className="truncate text-[13px] text-white">
                                                {src.title}
                                              </div>
                                              <div className="truncate text-[11px] text-[#71717a]">
                                                {src.snippet}
                                              </div>
                                            </div>
                                          </div>
                                          <span className="shrink-0 font-mono text-[10px] uppercase tracking-[0.12em] text-[#a1a1aa]">
                                            {src.domain}
                                          </span>
                                        </div>
                                      ))}
                                    </div>
                                  )}
                                </div>
                              )}

                              {/* Inline Amber Approval Card */}
                              {turn.pendingApproval && !turn.pendingApproval.resolved && (
                                <div className="border border-amber-500/25 bg-amber-500/[0.07] p-4">
                                  <div className="flex items-center justify-between gap-4">
                                    <div>
                                      <div className="font-mono text-[10px] uppercase tracking-[0.16em] text-amber-400">
                                        APPROVAL REQUIRED · {turn.pendingApproval.serverName}
                                      </div>
                                      <div className="mt-1 font-mono text-xs text-white">
                                        {turn.pendingApproval.toolName}({turn.pendingApproval.argsSummary})
                                      </div>
                                    </div>
                                    <div className="flex gap-2">
                                      <button
                                        type="button"
                                        onClick={() =>
                                          setChats((prev) =>
                                            prev.map((c) =>
                                              c.id === activeChat.id
                                                ? {
                                                    ...c,
                                                    turns: c.turns.map((t) =>
                                                      t.id === turn.id && t.pendingApproval
                                                        ? {
                                                            ...t,
                                                            pendingApproval: {
                                                              ...t.pendingApproval,
                                                              resolved: 'approved',
                                                            },
                                                          }
                                                        : t,
                                                    ),
                                                  }
                                                : c,
                                            ),
                                          )
                                        }
                                        className="bg-white px-3 py-1.5 font-mono text-[10px] font-bold uppercase tracking-[0.14em] text-black"
                                      >
                                        APPROVE
                                      </button>
                                      <button
                                        type="button"
                                        onClick={() =>
                                          setChats((prev) =>
                                            prev.map((c) =>
                                              c.id === activeChat.id
                                                ? {
                                                    ...c,
                                                    turns: c.turns.map((t) =>
                                                      t.id === turn.id && t.pendingApproval
                                                        ? {
                                                            ...t,
                                                            pendingApproval: {
                                                              ...t.pendingApproval,
                                                              resolved: 'denied',
                                                            },
                                                          }
                                                        : t,
                                                    ),
                                                  }
                                                : c,
                                            ),
                                          )
                                        }
                                        className="border border-white/[0.22] px-3 py-1.5 font-mono text-[10px] uppercase tracking-[0.14em] text-white"
                                      >
                                        DENY
                                      </button>
                                    </div>
                                  </div>
                                </div>
                              )}

                              {/* Assistant Reply + Margin Notes */}
                              <div className="grid grid-cols-1 gap-6 lg:grid-cols-[1fr_180px]">
                                <div className="min-w-0">
                                  <MarkdownRenderer
                                    markdown={turn.assistantMarkdown}
                                    selectMode={Boolean(selectModeTurns[turn.id])}
                                    onCitationClick={() =>
                                      setExpandedSources((p) => ({
                                        ...p,
                                        [turn.id]: true,
                                      }))
                                    }
                                  />
                                  <div className="mt-3 flex items-center justify-between border-t border-white/[0.06] pt-2">
                                    <span className="font-mono text-[10px] uppercase tracking-[0.14em] text-[#71717a] tabular-nums">
                                      {turn.tierLabel} · {turn.latencySec ?? 1.0} S
                                    </span>
                                    <div className="flex gap-2">
                                      <button
                                        type="button"
                                        onClick={() =>
                                          setSelectModeTurns((p) => ({
                                            ...p,
                                            [turn.id]: !p[turn.id],
                                          }))
                                        }
                                        className="font-mono text-[10px] uppercase tracking-[0.14em] text-[#71717a] hover:text-white"
                                      >
                                        {selectModeTurns[turn.id]
                                          ? 'MARKDOWN VIEW'
                                          : 'SELECT TEXT'}
                                      </button>
                                      <button
                                        type="button"
                                        onClick={() => {
                                          navigator.clipboard?.writeText(
                                            turn.assistantMarkdown,
                                          );
                                          showToast('Copied reply.');
                                        }}
                                        className="font-mono text-[10px] uppercase tracking-[0.14em] text-[#71717a] hover:text-white"
                                      >
                                        COPY
                                      </button>
                                    </div>
                                  </div>
                                </div>

                                {/* Margin Note column */}
                                {turn.marginNotes && turn.marginNotes.length > 0 && (
                                  <div className="hidden border-l border-white/[0.09] pl-4 lg:block">
                                    {turn.marginNotes.map((mn, mIdx) => (
                                      <div key={mIdx} className="space-y-1">
                                        <div className="font-mono text-[10px] uppercase tracking-[0.16em] text-[#71717a]">
                                          {mn.label}
                                        </div>
                                        <p className="text-[11.5px] leading-relaxed text-[#a1a1aa]">
                                          {mn.text}
                                        </p>
                                      </div>
                                    ))}
                                  </div>
                                )}
                              </div>
                            </div>
                          );
                        })}
                      </div>
                    )}
                  </div>

                  {/* Right-Edge Scroll Ruler & Turn Index */}
                  <div className="hidden w-14 shrink-0 flex-col items-end justify-between border-l border-white/[0.06] py-6 pr-3 font-mono text-[10px] text-[#71717a] tabular-nums sm:flex">
                    <span>0</span>
                    <div className="flex flex-col items-end gap-1">
                      <div className="h-[1px] w-4 bg-[#7b9cf5]" />
                      <span className="text-[#7b9cf5]">
                        {String(scrollPct).padStart(3, '0')}%
                      </span>
                    </div>
                    <span>100</span>
                  </div>
                </div>

                {/* Bottom Composer */}
                <div className="px-6 pb-5 pt-2">
                  <div className="relative mx-auto max-w-[720px] border border-white/[0.09] bg-[#16161a] px-2.5 py-2">
                    {/* Model Tier Popover */}
                    {tierMenuOpen && (
                      <div className="absolute bottom-full right-28 mb-2 w-60 border border-white/[0.14] bg-[#16161a] p-1">
                        {['AUTO', 'FAST (TIER 1)', 'STANDARD (TIER 2)', 'STRONG (TIER 3)'].map(
                          (tier) => (
                            <button
                              key={tier}
                              type="button"
                              onClick={() => {
                                setSelectedTierOverride(tier);
                                setTierMenuOpen(false);
                              }}
                              className={`flex w-full items-center justify-between px-3 py-2 font-mono text-[10px] uppercase tracking-[0.14em] ${
                                selectedTierOverride === tier
                                  ? 'bg-white font-bold text-black'
                                  : 'text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-white'
                              }`}
                            >
                              <span>{tier}</span>
                            </button>
                          ),
                        )}
                      </div>
                    )}

                    {/* Tools Popover */}
                    {toolsMenuOpen && (
                      <div className="absolute bottom-full right-14 mb-2 w-64 border border-white/[0.14] bg-[#16161a] p-3 space-y-2">
                        <div className="font-mono text-[10px] uppercase tracking-[0.16em] text-[#7b9cf5]">
                          ACTIVE TOOLS
                        </div>
                        <label className="flex items-center justify-between font-mono text-[11px] text-white">
                          <span>BYOK Web Search</span>
                          <input
                            type="checkbox"
                            checked={webSearchEnabled}
                            onChange={(e) => setWebSearchEnabled(e.target.checked)}
                          />
                        </label>
                        <label className="flex items-center justify-between font-mono text-[11px] text-white">
                          <span>AnuMemory Lookup</span>
                          <input
                            type="checkbox"
                            checked={memoryEnabled}
                            onChange={(e) => setMemoryEnabled(e.target.checked)}
                          />
                        </label>
                        <div className="border-t border-white/[0.09] pt-2 font-mono text-[10px] text-[#71717a]">
                          MCP SERVERS ATTACHED: {connectors.filter((c) => c.enabled).length}
                        </div>
                      </div>
                    )}

                    <div className="flex items-center gap-2.5">
                      <button
                        type="button"
                        onClick={() => showToast('File/image attachment ready in Milestone 2.')}
                        title="Attach file"
                        className="flex h-9 w-9 shrink-0 items-center justify-center border border-white/[0.09] text-[#a1a1aa] hover:border-white/[0.22] hover:text-white"
                      >
                        <Paperclip className="h-3.5 w-3.5" />
                      </button>
                      <input
                        value={composerText}
                        onChange={(e) => setComposerText(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === 'Enter' && !e.shiftKey) {
                            e.preventDefault();
                            sendV1Prompt();
                          }
                        }}
                        placeholder="Ask Anu"
                        className="h-9 min-w-0 flex-1 bg-transparent px-2 text-[14.5px] text-white placeholder-[#71717a] outline-none"
                      />
                      <button
                        type="button"
                        onClick={() => {
                          setTierMenuOpen((v) => !v);
                          setToolsMenuOpen(false);
                        }}
                        className="flex h-9 items-center gap-1.5 border border-white/[0.09] px-3 font-mono text-[10px] uppercase tracking-[0.14em] text-[#a1a1aa] hover:border-white/[0.22] hover:text-white"
                      >
                        <span>{selectedTierOverride.split(' ')[0]}</span>
                        <ChevronDown className="h-3 w-3" />
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          setToolsMenuOpen((v) => !v);
                          setTierMenuOpen(false);
                        }}
                        className="h-9 border border-white/[0.09] px-3 font-mono text-[10px] uppercase tracking-[0.14em] text-[#a1a1aa] hover:border-white/[0.22] hover:text-white"
                      >
                        TOOLS
                      </button>
                      {isStreaming ? (
                        <button
                          type="button"
                          onClick={stopStreaming}
                          className="h-9 bg-white px-5 font-mono text-[11px] font-bold uppercase tracking-[0.14em] text-black hover:bg-neutral-200"
                        >
                          STOP
                        </button>
                      ) : (
                        <button
                          type="button"
                          onClick={sendV1Prompt}
                          className="h-9 bg-white px-5 font-mono text-[11px] font-bold uppercase tracking-[0.14em] text-black hover:bg-neutral-200"
                        >
                          SEND
                        </button>
                      )}
                    </div>
                  </div>
                  <div className="mt-2 text-center font-mono text-[10px] uppercase tracking-[0.16em] text-[#71717a]">
                    ENTER TO SEND · SHIFT+ENTER FOR A NEW LINE
                  </div>
                </div>
              </div>
            </div>
          )}
        </div>
      </div>

      {/* Settings Modal */}
      <SettingsModal
        open={settingsOpen}
        initialTab={settingsTab}
        providers={providers}
        slots={slots}
        searchConfig={searchConfig}
        connectors={connectors}
        usage={usage}
        harness={harness}
        onClose={() => setSettingsOpen(false)}
        onAddProvider={(p) => {
          setProviders((prev) => [...prev, p]);
          showToast(`Saved BYOK provider "${p.name}".`);
        }}
        onRemoveProvider={(id) =>
          setProviders((prev) => prev.filter((p) => p.id !== id))
        }
        onTestProvider={(id) =>
          setProviders((prev) =>
            prev.map((p) =>
              p.id === id
                ? {
                    ...p,
                    lastTestStatus: 'ok',
                    lastTestMessage: p.hasKey
                      ? 'KEY VERIFIED · READY'
                      : 'NO KEY (LOCAL ENDPOINT)',
                  }
                : p,
            ),
          )
        }
        onUpdateSlots={setSlots}
        onUpdateSearch={setSearchConfig}
        onToggleConnector={(id) =>
          setConnectors((prev) =>
            prev.map((c) =>
              c.id === id
                ? {
                    ...c,
                    enabled: !c.enabled,
                    status: !c.enabled ? 'CONNECTED' : 'OFF',
                  }
                : c,
            ),
          )
        }
        onAddConnector={(c) => {
          setConnectors((prev) => [...prev, c]);
          showToast(`Attached MCP server "${c.name}".`);
        }}
        onUpdateHarness={setHarness}
        onExportWorkspace={handleExportWorkspace}
        onClearWorkspace={clearToBlankSlate}
      />

      {/* Native Rust Sandbox Screen Recording Modal */}
      {videoOpen && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/80 p-6">
          <div className="w-full max-w-[960px] border border-white/[0.22] bg-[#16161a]">
            <div className="flex items-center justify-between border-b border-white/[0.09] bg-[#0a0a0b] px-5 py-3">
              <div className="font-mono text-[11px] uppercase tracking-[0.16em] text-white">
                MILESTONE 1 SPIKE · NATIVE RUST BINARY RECORDING (ICED 0.14 / XVFB)
              </div>
              <div className="flex items-center gap-3">
                <a
                  href="/anu-spike-demo.mp4"
                  download="anu-spike-demo.mp4"
                  className="border border-white/[0.09] px-2.5 py-1 font-mono text-[10px] uppercase tracking-[0.14em] text-[#a1a1aa] hover:border-white/[0.22] hover:text-white"
                >
                  DOWNLOAD MP4
                </a>
                <button
                  type="button"
                  onClick={() => setVideoOpen(false)}
                  className="flex h-7 w-7 items-center justify-center border border-white/[0.09] text-[#a1a1aa] hover:border-white/[0.22] hover:text-white"
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              </div>
            </div>
            <div className="p-4">
              <video
                src="/anu-spike-demo.mp4"
                controls
                autoPlay
                loop
                className="w-full border border-white/[0.09] bg-black"
              />
            </div>
          </div>
        </div>
      )}

      {/* Subtle Toast */}
      {statusToast && (
        <div className="fixed bottom-5 right-5 z-50 border border-white/[0.22] bg-[#0a0a0b] px-4 py-2 font-mono text-[11px] uppercase tracking-[0.14em] text-[#7b9cf5]">
          {statusToast}
        </div>
      )}
    </div>
  );
}
