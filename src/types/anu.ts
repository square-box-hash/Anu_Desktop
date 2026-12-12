export type ApiFormat = 'OpenAiCompatible' | 'Gemini' | 'Anthropic';

export type PartitionKind =
  | 'fact_store'
  | 'decision_log'
  | 'thread_tracker'
  | 'entity_registry'
  | 'dead_end_log';

export const PARTITION_META: Record<
  PartitionKind,
  { label: string; color: string; description: string }
> = {
  fact_store: {
    label: 'FACT_STORE',
    color: '#5886ff',
    description: 'Append-only verified facts',
  },
  decision_log: {
    label: 'DECISION_LOG',
    color: '#ec4899',
    description: 'Append-only decisions and reasons',
  },
  thread_tracker: {
    label: 'THREAD_TRACKER',
    color: '#818cf8',
    description: 'Open/closed flags for unfinished threads',
  },
  dead_end_log: {
    label: 'DEAD_END_LOG',
    color: '#f97316',
    description: 'Approaches that failed',
  },
  entity_registry: {
    label: 'ENTITY_REGISTRY',
    color: '#a855f7',
    description: 'Overwrite-on-correction entities',
  },
};

export interface ModelCapability {
  id: string;
  label: string;
  tools: boolean;
  vision: boolean;
  contextLength: number;
  inputPer1M: number;
  outputPer1M: number;
}

export interface ProviderEntry {
  id: string;
  name: string;
  format: ApiFormat;
  baseUrl: string;
  maskedKey: string;
  hasKey: boolean;
  models: ModelCapability[];
  lastTestStatus?: 'ok' | 'error';
  lastTestMessage?: string;
}

export interface RoutingSlots {
  fast: string; // providerId::modelId
  standard: string;
  strong: string;
  memory: string;
  embedding: string;
  fallbackEnabled: boolean;
  maxRetries: number;
}

export interface SearchProviderConfig {
  provider: 'Brave' | 'Tavily' | 'Custom';
  baseUrl: string;
  maskedKey: string;
  hasKey: boolean;
  enabled: boolean;
  geminiNativeGrounding: boolean;
}

export interface McpToolPolicy {
  name: string;
  readOnly: boolean;
  approval: 'auto' | 'ask' | 'deny';
}

export interface McpConnector {
  id: string;
  name: string;
  transport: 'stdio' | 'http';
  target: string; // command or URL
  args: string[];
  status: 'CONNECTED' | 'OFF' | 'ERROR';
  enabled: boolean;
  tools: McpToolPolicy[];
}

export interface SkillItem {
  id: string;
  name: string;
  description: string;
  instructions: string;
  requiredTools: string[];
  enabled: boolean;
}

export interface TraceStep {
  stage: 'think' | 'plan' | 'tool' | 'verify' | 'reframe';
  label: string;
  detail: string;
  durationMs: number;
  error?: string;
}

export interface SourceRecord {
  id: number;
  title: string;
  domain: string;
  url: string;
  snippet: string;
}

export interface MarginNote {
  citationId: number;
  label: string;
  text: string;
}

export interface ChatTurn {
  id: string;
  userPrompt: string;
  assistantMarkdown: string;
  streaming?: boolean;
  tierLabel?: string;
  modelLabel?: string;
  latencySec?: number;
  tokensIn?: number;
  tokensOut?: number;
  costUsd?: number;
  fallbackNotice?: string;
  trace?: TraceStep[];
  sources?: SourceRecord[];
  marginNotes?: MarginNote[];
  pendingApproval?: {
    toolName: string;
    serverName: string;
    argsSummary: string;
    resolved?: 'approved' | 'denied' | 'always';
  };
}

export interface ChatThread {
  id: string;
  title: string;
  updatedAt: string;
  sketchSummary: string;
  turns: ChatTurn[];
}

export interface MemoryItem {
  id: number;
  chatId: string | null;
  chatTitle: string;
  partition: PartitionKind;
  title: string;
  body: string;
  embeddingModel: string;
  x: number;
  y: number;
}

export interface MemoryLink {
  fromId: number;
  toId: number;
  kind: 'related' | 'supports' | 'contradicts';
}

export interface UsageEntry {
  id: string;
  timestamp: string;
  chatTitle: string;
  providerName: string;
  modelId: string;
  tier: string;
  tokensIn: number;
  tokensOut: number;
  costUsd: number;
  latencyMs: number;
}

export interface HarnessConfig {
  maxToolCalls: number;
  maxWallSeconds: number;
  requireWriteApproval: boolean;
  centroidThreshold: number;
}

export function createSamplePreviewData(): {
  chats: ChatThread[];
  neurons: MemoryItem[];
  links: MemoryLink[];
  skills: SkillItem[];
  connectors: McpConnector[];
  providers: ProviderEntry[];
  slots: RoutingSlots;
  usage: UsageEntry[];
} {
  const chats: ChatThread[] = [
    {
      id: 'ncsc',
      title: 'NCSC leak detector',
      updatedAt: 'Today',
      sketchSummary:
        'Contact-mic pipe leak detection using FFT band energy, Hann windowing, and sensor placement.',
      turns: [
        {
          id: 't1',
          userPrompt: 'Which FFT window should I use for the contact-mic leak signal?',
          assistantMarkdown:
            'A **Hann window** is the safe default: it cuts spectral leakage so the faint broadband hiss of a leak isn’t smeared by pump hum. Use Blackman-Harris if a strong tone sits near your band.[1]\n\n```rust\n// Apply Hann window before real-to-complex FFT\nfor (i, sample) in frame.iter_mut().enumerate() {\n    let w = 0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 / (n - 1) as f32).cos());\n    *sample *= w;\n}\n```',
          tierLabel: 'TIER 3',
          modelLabel: 'STRONG SLOT',
          latencySec: 3.1,
          tokensIn: 1420,
          tokensOut: 2780,
          costUsd: 0.0084,
          trace: [
            {
              stage: 'think',
              label: '<think> Route',
              detail: 'DSP + acoustics engineering query -> Strong slot',
              durationMs: 180,
            },
            {
              stage: 'plan',
              label: '<plan> Tools',
              detail: 'Consult AnuMemory (NCSC leak detector) + BYOK Web Search',
              durationMs: 95,
            },
            {
              stage: 'tool',
              label: 'memory.search',
              detail: 'partition=fact_store query="contact mic FFT window"',
              durationMs: 24,
            },
            {
              stage: 'tool',
              label: 'search.web',
              detail: 'query="acoustic leak detection FFT Hann vs Blackman-Harris"',
              durationMs: 1120,
            },
            {
              stage: 'verify',
              label: '<verify> Check',
              detail: 'Verified sidelobe attenuation vs main-lobe width across 3 sources',
              durationMs: 310,
            },
          ],
          sources: [
            {
              id: 1,
              title: 'Spectral Leakage and Windowing Functions in Acoustic Diagnostics',
              domain: 'dspguide.org',
              url: 'https://dspguide.org',
              snippet: 'Hann windows provide -31 dB sidelobe roll-off with narrow main-lobe resolution for broadband leak energy.',
            },
            {
              id: 2,
              title: 'Pipe Leak Acoustic Frequency Bands in Pressurized Mains',
              domain: 'acoustics-journal.net',
              url: 'https://acoustics-journal.net',
              snippet: 'Pump harmonics cluster below 400 Hz while metallic leak hiss spans 1.2–4.5 kHz.',
            },
            {
              id: 3,
              title: 'Blackman-Harris Dynamic Range Tradeoffs',
              domain: 'ieee-sp.org',
              url: 'https://ieee-sp.org',
              snippet: 'Four-term Blackman-Harris yields -92 dB sidelobes at the cost of wider main-lobe bandwidth.',
            },
          ],
          marginNotes: [
            {
              citationId: 1,
              label: 'NOTE · WINDOW CHOICE',
              text: 'Hann balances main-lobe width and -18 dB/oct sidelobe decay.',
            },
          ],
        },
      ],
    },
    {
      id: 'srag',
      title: 'SRag v0.4 release',
      updatedAt: 'Yesterday',
      sketchSummary: 'Local-first Rust RAG library MCP server exposure and chunk reranking.',
      turns: [
        {
          id: 't2',
          userPrompt: 'Checklist before tagging SRag v0.4 with stdio MCP support?',
          assistantMarkdown:
            'Before tagging **SRag v0.4**, verify the `stdio` framing contract and index schema migration:\n\n1. Flush JSON-RPC responses line-by-line on `stdout` and reserve `stderr` strictly for `tracing` logs.\n2. Run `srag_ingest` against a read-only fixture folder to confirm citation byte offsets.\n3. Verify idle shutdown after 5 minutes without orphaned child processes.',
          tierLabel: 'TIER 2',
          modelLabel: 'STANDARD SLOT',
          latencySec: 1.8,
          tokensIn: 840,
          tokensOut: 610,
          costUsd: 0.0012,
          trace: [
            {
              stage: 'think',
              label: '<think> Route',
              detail: 'Checklist synthesis -> Standard slot',
              durationMs: 110,
            },
            {
              stage: 'tool',
              label: 'memory.get',
              detail: 'partition=thread_tracker chat="SRag v0.4 release"',
              durationMs: 18,
            },
          ],
        },
      ],
    },
    {
      id: 'rotational',
      title: 'Rotational motion doubts',
      updatedAt: '2d ago',
      sketchSummary: 'Instantaneous axis of rotation and rolling without slipping on an incline.',
      turns: [
        {
          id: 't3',
          userPrompt: 'Check my torque equation about the instantaneous center of rotation.',
          assistantMarkdown:
            'Your angular momentum relation $\\tau_{IC} = I_{IC} \\alpha$ holds cleanly here because the contact point has **zero instantaneous velocity** and its acceleration vector points strictly normal to the surface.',
          tierLabel: 'TIER 2',
          modelLabel: 'STANDARD SLOT',
          latencySec: 1.4,
          tokensIn: 520,
          tokensOut: 340,
          costUsd: 0.0007,
        },
      ],
    },
  ];

  // Generate 230 clustered neurons matching AnuMemory_1x_382e151b.png
  const clusters: Record<PartitionKind, { cx: number; cy: number }> = {
    fact_store: { cx: -210, cy: -115 },
    thread_tracker: { cx: 30, cy: -135 },
    dead_end_log: { cx: -125, cy: 115 },
    decision_log: { cx: -35, cy: 95 },
    entity_registry: { cx: 145, cy: 45 },
  };

  const sampleTitles: Record<PartitionKind, string[]> = {
    fact_store: [
      'Leak detector: contact mic + FFT',
      'Hann window',
      'Sensor placement',
      'Pump hum below 400 Hz',
      'sqlite-vec float32 indexing',
    ],
    decision_log: [
      'Use iced 0.14 + wgpu split',
      'OS keychain via keyring',
      'Lazy stdio MCP lifecycle',
      'Centroid then LLM cascade',
    ],
    thread_tracker: [
      'SRag v0.4 stdio framing',
      'JEE rotational inertia notes',
      'Windows crt-static build',
    ],
    dead_end_log: [
      'Keyword partition rules too brittle',
      'Re-reading full chat history',
      'Electron memory overhead',
    ],
    entity_registry: [
      'Anu Desktop v1',
      'PdfCraft MCP',
      'ArtCraft Slate palette',
    ],
  };

  const partitions: PartitionKind[] = [
    'fact_store',
    'decision_log',
    'thread_tracker',
    'dead_end_log',
    'entity_registry',
  ];

  // Deterministic pseudo-random layout for 230 neurons
  let seed = 42;
  const rand = () => {
    seed = (seed * 1664525 + 1013904223) % 4294967296;
    return seed / 4294967296;
  };

  const neurons: MemoryItem[] = [];
  for (let i = 1; i <= 230; i++) {
    const part = partitions[(i - 1) % partitions.length];
    const center = clusters[part];
    const angle = rand() * Math.PI * 2;
    const radius = Math.pow(rand(), 0.75) * 145;
    const names = sampleTitles[part];
    const title =
      i === 1
        ? 'Leak detector: contact mic + FFT'
        : i === 6
          ? 'Hann window'
          : i === 11
            ? 'Sensor placement'
            : `${names[i % names.length]} #${i}`;
    neurons.push({
      id: i,
      chatId: 'ncsc',
      chatTitle: i % 3 === 0 ? 'SRAG V0.4 RELEASE' : 'NCSC LEAK DETECTOR',
      partition: part,
      title,
      body:
        i === 1
          ? 'NCSC project detects pipe leaks from the contact-mic signal using FFT band energy.'
          : i === 6
            ? 'Hann windowing minimizes spectral leakage between low-frequency pump hum and broadband leak hiss.'
            : i === 11
              ? 'Mount piezo contact mic on clean valve stem downstream of pump vibration isolator.'
              : `Compressed ${part.replace('_', ' ')} memory item extracted from local conversation exchange.`,
      embeddingModel: 'text-embedding-3-small',
      x: center.cx + Math.cos(angle) * radius,
      y: center.cy + Math.sin(angle) * radius,
    });
  }

  const links: MemoryLink[] = [
    { fromId: 1, toId: 6, kind: 'supports' },
    { fromId: 1, toId: 11, kind: 'related' },
    { fromId: 1, toId: 15, kind: 'supports' },
    { fromId: 6, toId: 22, kind: 'related' },
    { fromId: 2, toId: 14, kind: 'supports' },
    { fromId: 4, toId: 9, kind: 'contradicts' },
    { fromId: 11, toId: 30, kind: 'related' },
  ];

  const skills: SkillItem[] = [
    {
      id: 'jee',
      name: 'JEE step checker',
      description: 'Checks each step of a worked solution',
      instructions: 'Inspect algebra, signs, and conservation assumptions line by line.',
      requiredTools: ['memory.get'],
      enabled: true,
    },
    {
      id: 'cbse',
      name: 'Lab record (CBSE)',
      description: 'Observation tables and calculations',
      instructions: 'Format apparatus, least count, tabular readings, and error bounds.',
      requiredTools: ['filesystem.read'],
      enabled: true,
    },
    {
      id: 'review',
      name: 'Code review',
      description: 'Diffs, tests, security pass',
      instructions: 'Audit error paths, memory safety, and missing unit tests.',
      requiredTools: ['git.diff'],
      enabled: false,
    },
  ];

  const connectors: McpConnector[] = [
    {
      id: 'pdfcraft',
      name: 'PdfCraft',
      transport: 'stdio',
      target: 'pdfcraft-mcp --stdio',
      args: ['--stdio'],
      status: 'CONNECTED',
      enabled: true,
      tools: Array.from({ length: 14 }, (_, idx) => ({
        name: `pdfcraft_tool_${idx + 1}`,
        readOnly: idx < 10,
        approval: idx < 10 ? 'auto' : 'ask',
      })),
    },
    {
      id: 'srag',
      name: 'SRag retrieval',
      transport: 'stdio',
      target: 'srag-mcp --vault ~/notes',
      args: ['--vault', '~/notes'],
      status: 'CONNECTED',
      enabled: true,
      tools: [
        { name: 'search', readOnly: true, approval: 'auto' },
        { name: 'ingest', readOnly: false, approval: 'ask' },
        { name: 'cite', readOnly: true, approval: 'auto' },
      ],
    },
    {
      id: 'fs',
      name: 'Filesystem',
      transport: 'stdio',
      target: 'mcp-fs --read-only ~/notes',
      args: ['--read-only', '~/notes'],
      status: 'CONNECTED',
      enabled: true,
      tools: [{ name: 'read_file', readOnly: true, approval: 'auto' }],
    },
  ];

  const providers: ProviderEntry[] = [
    {
      id: 'openrouter',
      name: 'OpenRouter BYOK',
      format: 'OpenAiCompatible',
      baseUrl: 'https://openrouter.ai/api/v1',
      maskedKey: 'sk-o••••8f2a',
      hasKey: true,
      lastTestStatus: 'ok',
      lastTestMessage: '200 OK · 142 ms',
      models: [
        {
          id: 'meta-llama/llama-3.3-70b-instruct',
          label: 'Llama 3.3 70B',
          tools: true,
          vision: false,
          contextLength: 131072,
          inputPer1M: 0.12,
          outputPer1M: 0.3,
        },
        {
          id: 'anthropic/claude-sonnet-4',
          label: 'Claude Sonnet 4',
          tools: true,
          vision: true,
          contextLength: 200000,
          inputPer1M: 3.0,
          outputPer1M: 15.0,
        },
      ],
    },
    {
      id: 'gemini-direct',
      name: 'Google Gemini Direct',
      format: 'Gemini',
      baseUrl: 'https://generativelanguage.googleapis.com/v1beta',
      maskedKey: 'AIza••••Q91x',
      hasKey: true,
      lastTestStatus: 'ok',
      lastTestMessage: '200 OK · 98 ms',
      models: [
        {
          id: 'gemini-2.5-flash',
          label: 'Gemini 2.5 Flash',
          tools: true,
          vision: true,
          contextLength: 1000000,
          inputPer1M: 0.15,
          outputPer1M: 0.6,
        },
        {
          id: 'gemini-2.5-pro',
          label: 'Gemini 2.5 Pro',
          tools: true,
          vision: true,
          contextLength: 1000000,
          inputPer1M: 1.25,
          outputPer1M: 10.0,
        },
      ],
    },
  ];

  const slots: RoutingSlots = {
    fast: 'openrouter::meta-llama/llama-3.3-70b-instruct',
    standard: 'gemini-direct::gemini-2.5-flash',
    strong: 'gemini-direct::gemini-2.5-pro',
    memory: 'openrouter::meta-llama/llama-3.3-70b-instruct',
    embedding: 'gemini-direct::text-embedding-004',
    fallbackEnabled: true,
    maxRetries: 2,
  };

  const usage: UsageEntry[] = [
    {
      id: 'u1',
      timestamp: 'Today 09:12',
      chatTitle: 'NCSC leak detector',
      providerName: 'Google Gemini Direct',
      modelId: 'gemini-2.5-pro',
      tier: 'Strong',
      tokensIn: 1420,
      tokensOut: 2780,
      costUsd: 0.0084,
      latencyMs: 3100,
    },
    {
      id: 'u2',
      timestamp: 'Yesterday 21:04',
      chatTitle: 'SRag v0.4 release',
      providerName: 'Google Gemini Direct',
      modelId: 'gemini-2.5-flash',
      tier: 'Standard',
      tokensIn: 840,
      tokensOut: 610,
      costUsd: 0.0012,
      latencyMs: 1800,
    },
  ];

  return {
    chats,
    neurons,
    links,
    skills,
    connectors,
    providers,
    slots,
    usage,
  };
}
