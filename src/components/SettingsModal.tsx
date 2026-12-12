import React, { useEffect, useState } from 'react';
import {
  ApiFormat,
  HarnessConfig,
  McpConnector,
  ProviderEntry,
  RoutingSlots,
  SearchProviderConfig,
  UsageEntry,
} from '../types/anu';

type SettingsTab =
  | 'GENERAL'
  | 'MODELS'
  | 'CONNECTORS'
  | 'SKILLS'
  | 'MEMORY'
  | 'ABOUT';

interface SettingsModalProps {
  open: boolean;
  initialTab?: SettingsTab;
  providers: ProviderEntry[];
  slots: RoutingSlots;
  searchConfig: SearchProviderConfig;
  connectors: McpConnector[];
  usage: UsageEntry[];
  harness: HarnessConfig;
  onClose: () => void;
  onAddProvider: (p: ProviderEntry) => void;
  onRemoveProvider: (id: string) => void;
  onTestProvider: (id: string) => void;
  onUpdateSlots: (s: RoutingSlots) => void;
  onUpdateSearch: (s: SearchProviderConfig) => void;
  onToggleConnector: (id: string) => void;
  onAddConnector: (c: McpConnector) => void;
  onUpdateHarness: (h: HarnessConfig) => void;
  onExportWorkspace: () => void;
  onClearWorkspace: () => void;
}

export const SettingsModal: React.FC<SettingsModalProps> = ({
  open,
  initialTab = 'CONNECTORS',
  providers,
  slots,
  searchConfig,
  connectors,
  usage,
  harness,
  onClose,
  onAddProvider,
  onRemoveProvider,
  onTestProvider,
  onUpdateSlots,
  onUpdateSearch,
  onToggleConnector,
  onAddConnector,
  onUpdateHarness,
  onExportWorkspace,
  onClearWorkspace,
}) => {
  const [tab, setTab] = useState<SettingsTab>(initialTab);

  // Add Provider Form state
  const [showAddProvider, setShowAddProvider] = useState(false);
  const [provName, setProvName] = useState('');
  const [provFormat, setProvFormat] = useState<ApiFormat>('OpenAiCompatible');
  const [provBaseUrl, setProvBaseUrl] = useState('https://openrouter.ai/api/v1');
  const [provKey, setProvKey] = useState('');
  const [provModelsText, setProvModelsText] = useState(
    'meta-llama/llama-3.3-70b-instruct',
  );
  const [provTools, setProvTools] = useState(true);
  const [provVision, setProvVision] = useState(false);
  const [provCtx, setProvCtx] = useState(128000);

  // Add MCP Form state
  const [showAddMcp, setShowAddMcp] = useState(false);
  const [mcpName, setMcpName] = useState('');
  const [mcpTransport, setMcpTransport] = useState<'stdio' | 'http'>('stdio');
  const [mcpTarget, setMcpTarget] = useState('');
  const [mcpApproval, setMcpApproval] = useState<'auto' | 'ask'>('ask');

  // Search key input
  const [searchKeyInput, setSearchKeyInput] = useState('');

  useEffect(() => {
    setTab(initialTab);
  }, [initialTab, open]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, onClose]);

  if (!open) return null;

  const allModelChoices = providers.flatMap((p) =>
    p.models.map((m) => ({
      value: `${p.id}::${m.id}`,
      label: `${p.name} · ${m.label}`,
    })),
  );

  const handleSaveProvider = (e: React.FormEvent) => {
    e.preventDefault();
    if (!provName.trim() || !provBaseUrl.trim()) return;
    const modelIds = provModelsText
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean);
    const keyTrimmed = provKey.trim();
    const masked =
      keyTrimmed.length > 8
        ? `${keyTrimmed.slice(0, 4)}••••${keyTrimmed.slice(-4)}`
        : keyTrimmed
          ? '••••••••'
          : '(none)';

    onAddProvider({
      id: `${provName.toLowerCase().replace(/[^a-z0-9]+/g, '-')}-${Date.now()}`,
      name: provName.trim(),
      format: provFormat,
      baseUrl: provBaseUrl.trim(),
      maskedKey: masked,
      hasKey: keyTrimmed.length > 0,
      models: (modelIds.length ? modelIds : ['default-model']).map((m) => ({
        id: m,
        label: m,
        tools: provTools,
        vision: provVision,
        contextLength: provCtx,
        inputPer1M: 0.2,
        outputPer1M: 0.6,
      })),
    });
    setProvName('');
    setProvKey('');
    setShowAddProvider(false);
  };

  const handleCreateMcp = (e: React.FormEvent) => {
    e.preventDefault();
    if (!mcpName.trim() || !mcpTarget.trim()) return;
    onAddConnector({
      id: `mcp-${Date.now()}`,
      name: mcpName.trim(),
      transport: mcpTransport,
      target: mcpTarget.trim(),
      args: mcpTransport === 'stdio' ? mcpTarget.trim().split(' ').slice(1) : [],
      status: 'OFF',
      enabled: false,
      tools: [
        { name: 'search', readOnly: true, approval: 'auto' },
        { name: 'write', readOnly: false, approval: mcpApproval },
      ],
    });
    setMcpName('');
    setMcpTarget('');
    setShowAddMcp(false);
  };

  const totalCost = usage.reduce((sum, u) => sum + u.costUsd, 0);

  return (
    <div className="fixed inset-0 z-50 flex flex-col bg-[#0a0a0b]/95 backdrop-blur-sm">
      {/* Top Bar */}
      <div className="flex h-12 shrink-0 items-center justify-between border-b border-white/[0.09] px-6">
        <div className="flex items-center gap-2 font-mono text-[11px] uppercase tracking-[0.16em]">
          <span className="text-[#a1a1aa]">04 /</span>
          <span className="font-bold text-white">SETTINGS</span>
        </div>
        <button
          type="button"
          onClick={onClose}
          className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#a1a1aa] hover:text-white"
        >
          ESC TO CLOSE
        </button>
      </div>

      {/* Centered Floating Square Modal */}
      <div className="flex min-h-0 flex-1 items-center justify-center p-6">
        <div className="relative flex h-[640px] max-h-full w-full max-w-[920px] border border-white/[0.14] bg-[#131316]">
          {/* Crosshair + corner accents */}
          <span className="pointer-events-none absolute -left-[5px] -top-[9px] font-mono text-xs text-white/30">
            +
          </span>
          <span className="pointer-events-none absolute -right-[4px] -top-[9px] font-mono text-xs text-white/30">
            +
          </span>
          <span className="pointer-events-none absolute -bottom-[8px] -left-[5px] font-mono text-xs text-white/30">
            +
          </span>
          <span className="pointer-events-none absolute -bottom-[8px] -right-[4px] font-mono text-xs text-white/30">
            +
          </span>

          {/* Left Navigation Column */}
          <nav className="w-[210px] shrink-0 border-r border-white/[0.09] bg-[#131316] py-5">
            {(
              [
                'GENERAL',
                'MODELS',
                'CONNECTORS',
                'SKILLS',
                'MEMORY',
                'ABOUT',
              ] as SettingsTab[]
            ).map((t) => {
              const active = tab === t;
              return (
                <button
                  key={t}
                  type="button"
                  onClick={() => setTab(t)}
                  className={`flex w-full items-center px-6 py-3 text-left font-mono text-[11px] uppercase tracking-[0.16em] transition-colors ${
                    active
                      ? 'bg-white font-bold text-black'
                      : 'text-[#a1a1aa] hover:bg-[#1f1f23] hover:text-white'
                  }`}
                >
                  <span className={active ? '' : 'underline decoration-white/20 underline-offset-4'}>
                    {t}
                  </span>
                </button>
              );
            })}
          </nav>

          {/* Right Content Pane */}
          <div className="min-w-0 flex-1 overflow-y-auto p-10">
            {tab === 'CONNECTORS' && (
              <div>
                <div className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#7b9cf5]">
                  MCP SERVERS
                </div>
                <h2 className="mt-2 font-display text-[28px] font-bold tracking-tight text-white">
                  Connectors
                </h2>

                {connectors.length === 0 ? (
                  <div className="mt-6 border-t border-white/[0.09] pt-6">
                    <p className="text-sm text-[#a1a1aa]">
                      No MCP servers attached. Attach a local `stdio` child-process server
                      (lazy-started on first tool use) or a remote Streamable HTTP server.
                    </p>
                  </div>
                ) : (
                  <div className="mt-6 divide-y divide-white/[0.09] border-t border-b border-white/[0.09]">
                    {connectors.map((c) => (
                      <div
                        key={c.id}
                        className="flex items-center justify-between gap-4 py-5"
                      >
                        <div className="min-w-0">
                          <div className="text-[15px] font-medium text-white">
                            {c.name}
                          </div>
                          <div className="mt-1 truncate font-mono text-[12px] text-[#a1a1aa]">
                            {c.transport === 'stdio' ? 'Local · stdio' : 'Remote · Streamable HTTP'} ·{' '}
                            {c.tools.length} tools · {c.target}
                          </div>
                        </div>
                        <div className="flex shrink-0 items-center gap-4">
                          <span
                            className={`font-mono text-[11px] uppercase tracking-[0.16em] ${
                              c.status === 'CONNECTED'
                                ? 'text-[#7b9cf5]'
                                : c.status === 'ERROR'
                                  ? 'text-amber-400'
                                  : 'text-[#71717a]'
                            }`}
                          >
                            {c.status}
                          </span>
                          <button
                            type="button"
                            onClick={() => onToggleConnector(c.id)}
                            className={
                              c.enabled
                                ? 'border border-white/[0.18] px-4 py-1.5 text-[12px] font-medium text-white hover:bg-[#1f1f23]'
                                : 'bg-white px-4 py-1.5 text-[12px] font-semibold text-black hover:bg-neutral-200'
                            }
                          >
                            {c.enabled ? 'Manage' : 'Connect'}
                          </button>
                        </div>
                      </div>
                    ))}
                  </div>
                )}

                {showAddMcp ? (
                  <form
                    onSubmit={handleCreateMcp}
                    className="mt-6 space-y-3 border border-white/[0.09] bg-[#16161a] p-4"
                  >
                    <div className="grid grid-cols-2 gap-3">
                      <input
                        value={mcpName}
                        onChange={(e) => setMcpName(e.target.value)}
                        placeholder="Server name (e.g. SRag, PdfCraft)"
                        className="border border-white/[0.09] bg-[#0a0a0b] px-3 py-2 text-sm text-white outline-none"
                      />
                      <select
                        value={mcpTransport}
                        onChange={(e) =>
                          setMcpTransport(e.target.value as 'stdio' | 'http')
                        }
                        className="border border-white/[0.09] bg-[#0a0a0b] px-3 py-2 font-mono text-xs text-white outline-none"
                      >
                        <option value="stdio">Local stdio (child process)</option>
                        <option value="http">Remote Streamable HTTP</option>
                      </select>
                    </div>
                    <input
                      value={mcpTarget}
                      onChange={(e) => setMcpTarget(e.target.value)}
                      placeholder={
                        mcpTransport === 'stdio'
                          ? 'Command & args (e.g. srag-mcp --vault ~/notes)'
                          : 'https://mcp.example.com/mcp'
                      }
                      className="w-full border border-white/[0.09] bg-[#0a0a0b] px-3 py-2 font-mono text-xs text-white outline-none"
                    />
                    <div className="flex items-center justify-between">
                      <select
                        value={mcpApproval}
                        onChange={(e) =>
                          setMcpApproval(e.target.value as 'auto' | 'ask')
                        }
                        className="border border-white/[0.09] bg-[#0a0a0b] px-3 py-1.5 font-mono text-[11px] text-white outline-none"
                      >
                        <option value="ask">Approve side-effecting writes</option>
                        <option value="auto">Auto-allow all tools</option>
                      </select>
                      <div className="flex gap-2">
                        <button
                          type="button"
                          onClick={() => setShowAddMcp(false)}
                          className="border border-white/[0.09] px-3 py-1.5 font-mono text-[10px] uppercase tracking-[0.14em] text-[#a1a1aa]"
                        >
                          CANCEL
                        </button>
                        <button
                          type="submit"
                          className="bg-white px-4 py-1.5 font-mono text-[10px] font-bold uppercase tracking-[0.14em] text-black"
                        >
                          ATTACH SERVER
                        </button>
                      </div>
                    </div>
                  </form>
                ) : (
                  <button
                    type="button"
                    onClick={() => setShowAddMcp(true)}
                    className="mt-6 border border-white/[0.14] px-4 py-2.5 font-mono text-[11px] uppercase tracking-[0.16em] text-white hover:bg-[#1f1f23]"
                  >
                    + ADD MCP SERVER
                  </button>
                )}
              </div>
            )}

            {tab === 'MODELS' && (
              <div className="space-y-8">
                <div>
                  <div className="flex items-start justify-between">
                    <div>
                      <div className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#7b9cf5]">
                        BYOK PROVIDERS · OS KEYCHAIN
                      </div>
                      <h2 className="mt-2 font-display text-[28px] font-bold tracking-tight text-white">
                        Models &amp; Routing
                      </h2>
                    </div>
                    <button
                      type="button"
                      onClick={() => setShowAddProvider((v) => !v)}
                      className="border border-white/[0.22] px-3.5 py-2 font-mono text-[10px] uppercase tracking-[0.16em] text-white hover:bg-[#1f1f23]"
                    >
                      {showAddProvider ? 'CANCEL' : '+ ADD PROVIDER'}
                    </button>
                  </div>

                  {showAddProvider && (
                    <form
                      onSubmit={handleSaveProvider}
                      className="mt-5 space-y-3 border border-white/[0.09] bg-[#16161a] p-4"
                    >
                      <div className="grid grid-cols-2 gap-3">
                        <input
                          value={provName}
                          onChange={(e) => setProvName(e.target.value)}
                          placeholder="Name (e.g. OpenRouter, Groq, Ollama)"
                          className="border border-white/[0.09] bg-[#0a0a0b] px-3 py-2 text-sm text-white outline-none"
                        />
                        <select
                          value={provFormat}
                          onChange={(e) => {
                            const fmt = e.target.value as ApiFormat;
                            setProvFormat(fmt);
                            if (fmt === 'OpenAiCompatible') {
                              setProvBaseUrl('https://openrouter.ai/api/v1');
                              setProvModelsText('meta-llama/llama-3.3-70b-instruct');
                            } else if (fmt === 'Gemini') {
                              setProvBaseUrl(
                                'https://generativelanguage.googleapis.com/v1beta',
                              );
                              setProvModelsText('gemini-2.5-flash, gemini-2.5-pro');
                            } else {
                              setProvBaseUrl('https://api.anthropic.com');
                              setProvModelsText('claude-sonnet-4-20250514');
                            }
                          }}
                          className="border border-white/[0.09] bg-[#0a0a0b] px-3 py-2 font-mono text-xs text-white outline-none"
                        >
                          <option value="OpenAiCompatible">
                            OpenAI-compatible (OpenRouter, Groq, Ollama)
                          </option>
                          <option value="Gemini">Gemini REST</option>
                          <option value="Anthropic">Anthropic Messages</option>
                        </select>
                      </div>
                      <input
                        value={provBaseUrl}
                        onChange={(e) => setProvBaseUrl(e.target.value)}
                        placeholder="Custom Base URL"
                        className="w-full border border-white/[0.09] bg-[#0a0a0b] px-3 py-2 font-mono text-xs text-white outline-none"
                      />
                      <div className="grid grid-cols-2 gap-3">
                        <input
                          type="password"
                          value={provKey}
                          onChange={(e) => setProvKey(e.target.value)}
                          placeholder="API Key (stored in OS keychain)"
                          className="border border-white/[0.09] bg-[#0a0a0b] px-3 py-2 font-mono text-xs text-white outline-none"
                        />
                        <input
                          value={provModelsText}
                          onChange={(e) => setProvModelsText(e.target.value)}
                          placeholder="Models (comma-separated)"
                          className="border border-white/[0.09] bg-[#0a0a0b] px-3 py-2 font-mono text-xs text-white outline-none"
                        />
                      </div>
                      <div className="flex flex-wrap items-center justify-between gap-3 pt-1">
                        <div className="flex items-center gap-4 font-mono text-[11px] text-[#a1a1aa]">
                          <label className="flex items-center gap-1.5">
                            <input
                              type="checkbox"
                              checked={provTools}
                              onChange={(e) => setProvTools(e.target.checked)}
                            />
                            TOOLS
                          </label>
                          <label className="flex items-center gap-1.5">
                            <input
                              type="checkbox"
                              checked={provVision}
                              onChange={(e) => setProvVision(e.target.checked)}
                            />
                            VISION
                          </label>
                          <label className="flex items-center gap-1.5">
                            CTX
                            <input
                              type="number"
                              value={provCtx}
                              onChange={(e) => setProvCtx(Number(e.target.value) || 32000)}
                              className="w-20 border border-white/[0.09] bg-[#0a0a0b] px-2 py-0.5 text-white tabular-nums"
                            />
                          </label>
                        </div>
                        <button
                          type="submit"
                          className="bg-white px-4 py-1.5 font-mono text-[10px] font-bold uppercase tracking-[0.14em] text-black"
                        >
                          SAVE PROVIDER
                        </button>
                      </div>
                    </form>
                  )}

                  {providers.length === 0 ? (
                    <div className="mt-5 border-t border-white/[0.09] pt-5 text-sm text-[#a1a1aa]">
                      No BYOK providers configured yet. Add any OpenAI-compatible,
                      Gemini, or Anthropic endpoint—one key can fill all three routing slots.
                    </div>
                  ) : (
                    <div className="mt-5 divide-y divide-white/[0.09] border-t border-b border-white/[0.09]">
                      {providers.map((p) => (
                        <div key={p.id} className="py-4">
                          <div className="flex items-center justify-between gap-3">
                            <div>
                              <div className="text-[15px] font-medium text-white">
                                {p.name}{' '}
                                <span className="font-mono text-[11px] text-[#a1a1aa]">
                                  · {p.format}
                                </span>
                              </div>
                              <div className="mt-1 font-mono text-[11px] text-[#71717a]">
                                {p.baseUrl} · KEY {p.maskedKey}
                              </div>
                            </div>
                            <div className="flex items-center gap-2">
                              {p.lastTestMessage && (
                                <span className="font-mono text-[10px] text-[#7b9cf5]">
                                  {p.lastTestMessage}
                                </span>
                              )}
                              <button
                                type="button"
                                onClick={() => onTestProvider(p.id)}
                                className="border border-white/[0.18] px-3 py-1 font-mono text-[10px] uppercase tracking-[0.14em] text-white hover:bg-[#1f1f23]"
                              >
                                TEST KEY
                              </button>
                              <button
                                type="button"
                                onClick={() => onRemoveProvider(p.id)}
                                className="border border-white/[0.09] px-2.5 py-1 font-mono text-[10px] uppercase text-[#a1a1aa] hover:text-white"
                              >
                                DEL
                              </button>
                            </div>
                          </div>
                          <div className="mt-2.5 flex flex-wrap gap-3 font-mono text-[10px] text-[#a1a1aa]">
                            {p.models.map((m) => (
                              <span key={m.id}>
                                {m.id} ({m.tools ? 'tools' : 'no-tools'} ·{' '}
                                {m.vision ? 'vision' : 'text'} ·{' '}
                                {Math.round(m.contextLength / 1000)}k)
                              </span>
                            ))}
                          </div>
                        </div>
                      ))}
                    </div>
                  )}
                </div>

                {/* Tier Slots */}
                <div>
                  <div className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#a1a1aa]">
                    TIER ROUTING SLOTS &amp; FALLBACK
                  </div>
                  <div className="mt-3 grid grid-cols-1 gap-3 sm:grid-cols-2">
                    {(
                      [
                        ['fast', 'FAST (TIER 1)'],
                        ['standard', 'STANDARD (TIER 2)'],
                        ['strong', 'STRONG (TIER 3)'],
                        ['memory', 'MEMORY TAGGING'],
                        ['embedding', 'EMBEDDING SLOT'],
                      ] as Array<[keyof RoutingSlots, string]>
                    ).map(([slotKey, label]) => (
                      <div key={slotKey} className="border border-white/[0.09] bg-[#16161a] p-3">
                        <div className="font-mono text-[10px] uppercase tracking-[0.14em] text-[#a1a1aa]">
                          {label}
                        </div>
                        <select
                          value={String(slots[slotKey])}
                          onChange={(e) =>
                            onUpdateSlots({
                              ...slots,
                              [slotKey]: e.target.value,
                            })
                          }
                          className="mt-1.5 w-full border border-white/[0.09] bg-[#0a0a0b] px-2.5 py-1.5 font-mono text-[11px] text-white outline-none"
                        >
                          <option value="">Unassigned</option>
                          {allModelChoices.map((opt) => (
                            <option key={opt.value} value={opt.value}>
                              {opt.label}
                            </option>
                          ))}
                        </select>
                      </div>
                    ))}
                  </div>
                </div>

                {/* BYOK Web Search */}
                <div className="border-t border-white/[0.09] pt-6">
                  <div className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#a1a1aa]">
                    BYOK WEB SEARCH TOOL
                  </div>
                  <div className="mt-3 grid grid-cols-1 gap-3 sm:grid-cols-3">
                    <select
                      value={searchConfig.provider}
                      onChange={(e) =>
                        onUpdateSearch({
                          ...searchConfig,
                          provider: e.target.value as 'Brave' | 'Tavily' | 'Custom',
                        })
                      }
                      className="border border-white/[0.09] bg-[#0a0a0b] px-3 py-2 font-mono text-xs text-white outline-none"
                    >
                      <option value="Brave">Brave Search API</option>
                      <option value="Tavily">Tavily Search API</option>
                      <option value="Custom">Custom Search URL</option>
                    </select>
                    <input
                      type="password"
                      value={searchKeyInput}
                      onChange={(e) => setSearchKeyInput(e.target.value)}
                      placeholder={
                        searchConfig.hasKey
                          ? `Saved (${searchConfig.maskedKey})`
                          : 'Search API Key (keychain)'
                      }
                      className="border border-white/[0.09] bg-[#0a0a0b] px-3 py-2 font-mono text-xs text-white outline-none"
                    />
                    <button
                      type="button"
                      onClick={() => {
                        if (!searchKeyInput.trim()) return;
                        const k = searchKeyInput.trim();
                        onUpdateSearch({
                          ...searchConfig,
                          hasKey: true,
                          enabled: true,
                          maskedKey:
                            k.length > 8 ? `${k.slice(0, 4)}••••${k.slice(-4)}` : '••••••••',
                        });
                        setSearchKeyInput('');
                      }}
                      className="bg-white px-4 py-2 font-mono text-[10px] font-bold uppercase tracking-[0.14em] text-black"
                    >
                      SAVE SEARCH KEY
                    </button>
                  </div>
                  <label className="mt-3 flex items-center gap-2 font-mono text-[11px] text-[#a1a1aa]">
                    <input
                      type="checkbox"
                      checked={searchConfig.geminiNativeGrounding}
                      onChange={(e) =>
                        onUpdateSearch({
                          ...searchConfig,
                          geminiNativeGrounding: e.target.checked,
                        })
                      }
                    />
                    USE GEMINI NATIVE GOOGLE SEARCH GROUNDING WHEN A GEMINI MODEL IS ACTIVE
                  </label>
                </div>

                {/* Local Usage Ledger */}
                <div className="border-t border-white/[0.09] pt-6">
                  <div className="flex items-center justify-between">
                    <span className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#a1a1aa]">
                      LOCAL USAGE LEDGER
                    </span>
                    <span className="font-mono text-[11px] text-[#7b9cf5] tabular-nums">
                      TOTAL ${totalCost.toFixed(4)}
                    </span>
                  </div>
                  {usage.length === 0 ? (
                    <p className="mt-2 text-xs text-[#71717a]">No requests recorded yet.</p>
                  ) : (
                    <div className="mt-3 divide-y divide-white/[0.09] border border-white/[0.09] bg-[#16161a]">
                      {usage.slice(0, 5).map((u) => (
                        <div
                          key={u.id}
                          className="flex items-center justify-between px-3 py-2 font-mono text-[11px] tabular-nums"
                        >
                          <span className="truncate text-white">
                            {u.chatTitle} · {u.modelId}
                          </span>
                          <span className="text-[#a1a1aa]">
                            {u.tokensIn + u.tokensOut} TOK · ${u.costUsd.toFixed(4)}
                          </span>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              </div>
            )}

            {tab === 'GENERAL' && (
              <div className="space-y-6">
                <div>
                  <div className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#7b9cf5]">
                    LOCAL WORKSPACE
                  </div>
                  <h2 className="mt-2 font-display text-[28px] font-bold text-white">
                    General
                  </h2>
                </div>
                <div className="space-y-2 border border-white/[0.09] bg-[#16161a] p-4 font-mono text-xs text-[#a1a1aa]">
                  <div>DATA DIR · %APPDATA%\Anu\</div>
                  <div>SQLITE · rusqlite (bundled) + sqlite-vec</div>
                  <div>SECRETS · OS keychain via keyring (never exported)</div>
                </div>
                <div className="flex flex-wrap gap-3">
                  <button
                    type="button"
                    onClick={onExportWorkspace}
                    className="bg-white px-4 py-2 font-mono text-[11px] font-bold uppercase tracking-[0.14em] text-black hover:bg-neutral-200"
                  >
                    EXPORT WORKSPACE (NO KEYS)
                  </button>
                  <button
                    type="button"
                    onClick={onClearWorkspace}
                    className="border border-white/[0.22] px-4 py-2 font-mono text-[11px] uppercase tracking-[0.14em] text-white hover:bg-[#1f1f23]"
                  >
                    RESET TO BLANK SLATE
                  </button>
                </div>
              </div>
            )}

            {tab === 'SKILLS' && (
              <div className="space-y-4">
                <div className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#7b9cf5]">
                  SKILL FOLDER
                </div>
                <h2 className="font-display text-[28px] font-bold text-white">
                  Skills
                </h2>
                <p className="text-sm leading-relaxed text-[#a1a1aa]">
                  Skills load from <span className="font-mono text-white">%APPDATA%\Anu\skills\&lt;name&gt;\SKILL.md</span>.
                  Use the <span className="font-mono text-white">T</span> rail tab (`05 / SKILLS &amp; HARNESS`) to create, enable, and inspect required tools.
                </p>
              </div>
            )}

            {tab === 'MEMORY' && (
              <div className="space-y-6">
                <div>
                  <div className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#7b9cf5]">
                    ANUMEMORY CASCADE
                  </div>
                  <h2 className="mt-2 font-display text-[28px] font-bold text-white">
                    Memory
                  </h2>
                </div>
                <div className="space-y-3 border border-white/[0.09] bg-[#16161a] p-4 text-sm text-[#a1a1aa]">
                  <div>1. Cosine similarity against 5 partition centroids (fact, decision, thread, entity, dead_end).</div>
                  <div>2. Uncertain items route to the cheap Memory LLM slot using the last 2–3 turns. No keyword rules.</div>
                  <div>3. Each vector records its producing <span className="font-mono text-white">embedding_model</span> in <span className="font-mono text-white">sqlite-vec</span>.</div>
                </div>
                <div>
                  <label className="font-mono text-[10px] uppercase tracking-[0.14em] text-[#a1a1aa]">
                    CENTROID CONFIDENCE THRESHOLD ({harness.centroidThreshold.toFixed(2)})
                  </label>
                  <input
                    type="range"
                    min={0.5}
                    max={0.95}
                    step={0.01}
                    value={harness.centroidThreshold}
                    onChange={(e) =>
                      onUpdateHarness({
                        ...harness,
                        centroidThreshold: Number(e.target.value),
                      })
                    }
                    className="mt-2 w-full accent-[#7b9cf5]"
                  />
                </div>
              </div>
            )}

            {tab === 'ABOUT' && (
              <div className="space-y-4">
                <div className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#7b9cf5]">
                  ANU DESKTOP · V1
                </div>
                <h2 className="font-display text-[28px] font-bold text-white">
                  About
                </h2>
                <p className="text-sm leading-relaxed text-[#a1a1aa]">
                  Native Rust desktop workspace across <span className="font-mono text-white">anu-core</span>,{' '}
                  <span className="font-mono text-white">anu-ui</span> (iced), and{' '}
                  <span className="font-mono text-white">anu-graph</span> (wgpu). Built for local-first BYOK inference,
                  verifiable citations, lazy MCP connectors, and compressed AnuMemory.
                </p>
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
};
