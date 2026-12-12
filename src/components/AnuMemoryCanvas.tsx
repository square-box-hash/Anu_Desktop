import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  MemoryItem,
  MemoryLink,
  PARTITION_META,
  PartitionKind,
} from '../types/anu';

interface AnuMemoryCanvasProps {
  neurons: MemoryItem[];
  links: MemoryLink[];
  onAddNeuron: (item: Omit<MemoryItem, 'id' | 'x' | 'y'>) => void;
  onJumpToChat: (chatId: string) => void;
  onLoadDemo?: () => void;
}

export const AnuMemoryCanvas: React.FC<AnuMemoryCanvasProps> = ({
  neurons,
  links,
  onAddNeuron,
  onJumpToChat,
  onLoadDemo,
}) => {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const [selectedId, setSelectedId] = useState<number | null>(
    neurons[0]?.id ?? null,
  );
  const [zoom, setZoom] = useState(1.0);
  const [pan, setPan] = useState({ x: 0, y: 0 });
  const [hiddenPartitions, setHiddenPartitions] = useState<Set<PartitionKind>>(
    () => new Set(),
  );
  const [searchQuery, setSearchQuery] = useState('');
  const [showAddForm, setShowAddForm] = useState(false);
  const [newTitle, setNewTitle] = useState('');
  const [newBody, setNewBody] = useState('');
  const [newPartition, setNewPartition] = useState<PartitionKind>('fact_store');

  const draggingRef = useRef<{
    active: boolean;
    startX: number;
    startY: number;
    origPanX: number;
    origPanY: number;
    moved: boolean;
  }>({
    active: false,
    startX: 0,
    startY: 0,
    origPanX: 0,
    origPanY: 0,
    moved: false,
  });

  useEffect(() => {
    if (selectedId === null && neurons.length > 0) {
      setSelectedId(neurons[0].id);
    }
  }, [neurons, selectedId]);

  const visibleNeurons = useMemo(
    () => neurons.filter((n) => !hiddenPartitions.has(n.partition)),
    [neurons, hiddenPartitions],
  );

  const selectedNeuron = useMemo(
    () => neurons.find((n) => n.id === selectedId) ?? null,
    [neurons, selectedId],
  );

  const linkedNeurons = useMemo(() => {
    if (!selectedNeuron) return [];
    const ids = new Set<number>();
    for (const link of links) {
      if (link.fromId === selectedNeuron.id) ids.add(link.toId);
      if (link.toId === selectedNeuron.id) ids.add(link.fromId);
    }
    return neurons.filter((n) => ids.has(n.id));
  }, [selectedNeuron, links, neurons]);

  const flyToNeuron = (neuron: MemoryItem) => {
    setSelectedId(neuron.id);
    setPan({ x: -neuron.x, y: -neuron.y });
    setZoom((z) => Math.max(z, 1.8));
  };

  // Search fly-to matches
  const searchMatches = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!q) return [];
    return visibleNeurons
      .filter(
        (n) =>
          n.title.toLowerCase().includes(q) || n.body.toLowerCase().includes(q),
      )
      .slice(0, 5);
  }, [searchQuery, visibleNeurons]);

  // Draw canvas
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    const dpr = window.devicePixelRatio || 1;
    const rect = canvas.getBoundingClientRect();
    if (canvas.width !== Math.floor(rect.width * dpr) || canvas.height !== Math.floor(rect.height * dpr)) {
      canvas.width = Math.floor(rect.width * dpr);
      canvas.height = Math.floor(rect.height * dpr);
    }

    ctx.save();
    ctx.scale(dpr, dpr);
    ctx.fillStyle = '#0a0a0b';
    ctx.fillRect(0, 0, rect.width, rect.height);

    const cx = rect.width / 2;
    const cy = rect.height / 2;
    const toScreen = (x: number, y: number) => ({
      sx: cx + (x + pan.x) * zoom,
      sy: cy + (y + pan.y) * zoom,
    });

    const visibleMap = new Map<number, MemoryItem>();
    for (const n of visibleNeurons) visibleMap.set(n.id, n);

    // Faint link edges
    ctx.lineWidth = 1;
    ctx.strokeStyle = 'rgba(255, 255, 255, 0.1)';
    for (const link of links) {
      const a = visibleMap.get(link.fromId);
      const b = visibleMap.get(link.toId);
      if (!a || !b) continue;
      const pa = toScreen(a.x, a.y);
      const pb = toScreen(b.x, b.y);
      ctx.beginPath();
      ctx.moveTo(pa.sx, pa.sy);
      ctx.lineTo(pb.sx, pb.sy);
      ctx.stroke();
    }

    // Neurons
    const showLabels = zoom >= 1.55;
    for (const n of visibleNeurons) {
      const { sx, sy } = toScreen(n.x, n.y);
      if (sx < -40 || sy < -40 || sx > rect.width + 40 || sy > rect.height + 40) {
        continue;
      }
      const meta = PARTITION_META[n.partition];
      const isSelected = n.id === selectedId;
      const baseRadius = isSelected ? 5.2 : 2.3 + ((n.id % 3) * 0.65);

      if (isSelected) {
        ctx.beginPath();
        ctx.arc(sx, sy, 12, 0, Math.PI * 2);
        ctx.strokeStyle = 'rgba(255, 255, 255, 0.45)';
        ctx.lineWidth = 1;
        ctx.stroke();

        ctx.beginPath();
        ctx.arc(sx, sy, baseRadius, 0, Math.PI * 2);
        ctx.fillStyle = '#ffffff';
        ctx.fill();
      } else {
        ctx.beginPath();
        ctx.arc(sx, sy, baseRadius, 0, Math.PI * 2);
        ctx.fillStyle = meta.color;
        ctx.globalAlpha = 0.88;
        ctx.fill();
        ctx.globalAlpha = 1;
      }

      if (showLabels || isSelected) {
        ctx.font = '10px "JetBrains Mono", monospace';
        ctx.fillStyle = isSelected ? '#ffffff' : 'rgba(255,255,255,0.72)';
        ctx.fillText(n.title.slice(0, 32), sx + baseRadius + 6, sy + 3);
      }
    }

    ctx.restore();
  }, [visibleNeurons, links, zoom, pan, selectedId]);

  const handleMouseDown = (e: React.MouseEvent<HTMLCanvasElement>) => {
    draggingRef.current = {
      active: true,
      startX: e.clientX,
      startY: e.clientY,
      origPanX: pan.x,
      origPanY: pan.y,
      moved: false,
    };
  };

  const handleMouseMove = (e: React.MouseEvent<HTMLCanvasElement>) => {
    if (!draggingRef.current.active) return;
    const dx = e.clientX - draggingRef.current.startX;
    const dy = e.clientY - draggingRef.current.startY;
    if (Math.abs(dx) > 3 || Math.abs(dy) > 3) {
      draggingRef.current.moved = true;
    }
    setPan({
      x: draggingRef.current.origPanX + dx / zoom,
      y: draggingRef.current.origPanY + dy / zoom,
    });
  };

  const handleMouseUp = (e: React.MouseEvent<HTMLCanvasElement>) => {
    const wasMoved = draggingRef.current.moved;
    draggingRef.current.active = false;
    if (wasMoved || !canvasRef.current) return;

    const rect = canvasRef.current.getBoundingClientRect();
    const clickX = e.clientX - rect.left;
    const clickY = e.clientY - rect.top;
    const cx = rect.width / 2;
    const cy = rect.height / 2;

    let closest: MemoryItem | null = null;
    let minDist = 18;
    for (const n of visibleNeurons) {
      const sx = cx + (n.x + pan.x) * zoom;
      const sy = cy + (n.y + pan.y) * zoom;
      const d = Math.hypot(sx - clickX, sy - clickY);
      if (d < minDist) {
        minDist = d;
        closest = n;
      }
    }
    if (closest) {
      setSelectedId(closest.id);
    }
  };

  const handleWheel = (e: React.WheelEvent<HTMLCanvasElement>) => {
    e.preventDefault();
    const factor = e.deltaY < 0 ? 1.14 : 0.88;
    setZoom((z) => Math.min(6, Math.max(0.35, Number((z * factor).toFixed(2)))));
  };

  const togglePartition = (p: PartitionKind) => {
    setHiddenPartitions((prev) => {
      const next = new Set(prev);
      if (next.has(p)) next.delete(p);
      else next.add(p);
      return next;
    });
  };

  const submitNewNeuron = (e: React.FormEvent) => {
    e.preventDefault();
    if (!newTitle.trim()) return;
    onAddNeuron({
      chatId: null,
      chatTitle: 'MAIN MEMORY',
      partition: newPartition,
      title: newTitle.trim(),
      body: newBody.trim() || 'User-created memory entry.',
      embeddingModel: 'configured-embedding-slot',
    });
    setNewTitle('');
    setNewBody('');
    setShowAddForm(false);
  };

  return (
    <div className="flex h-full flex-col bg-[#0a0a0b]">
      {/* Section Header */}
      <div className="flex h-12 shrink-0 items-center justify-between border-b border-white/[0.09] bg-[#0a0a0b] px-6">
        <div className="flex items-center gap-2 font-mono text-[11px] uppercase tracking-[0.16em]">
          <span className="text-[#a1a1aa]">06 /</span>
          <span className="font-bold text-white">ANUMEMORY</span>
        </div>
        <div className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#a1a1aa] tabular-nums">
          {neurons.length} NEURONS · 5 PARTITIONS · ZOOM IN TO READ NAMES
        </div>
      </div>

      {/* Main Map + Right Inspector */}
      <div className="flex min-h-0 flex-1">
        {/* Canvas Field */}
        <div className="relative flex-1 overflow-hidden bg-[#0a0a0b]">
          <canvas
            ref={canvasRef}
            onMouseDown={handleMouseDown}
            onMouseMove={handleMouseMove}
            onMouseUp={handleMouseUp}
            onMouseLeave={() => {
              draggingRef.current.active = false;
            }}
            onWheel={handleWheel}
            className="h-full w-full cursor-grab active:cursor-grabbing"
          />

          {/* Search Fly-To */}
          <div className="absolute left-5 top-5 w-64">
            <input
              type="text"
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
              placeholder="SEARCH NEURONS..."
              className="w-full border border-white/[0.09] bg-[#131316]/95 px-3 py-2 font-mono text-[11px] uppercase tracking-[0.12em] text-white placeholder-[#71717a] outline-none focus:border-white/[0.22]"
            />
            {searchMatches.length > 0 && (
              <div className="border-x border-b border-white/[0.09] bg-[#16161a]">
                {searchMatches.map((m) => (
                  <button
                    key={m.id}
                    type="button"
                    onClick={() => {
                      flyToNeuron(m);
                      setSearchQuery('');
                    }}
                    className="flex w-full items-center justify-between border-b border-white/[0.06] px-3 py-2 text-left text-[12px] text-white hover:bg-[#1f1f23]"
                  >
                    <span className="truncate">{m.title}</span>
                    <span
                      className="ml-2 font-mono text-[9px]"
                      style={{ color: PARTITION_META[m.partition].color }}
                    >
                      FLY
                    </span>
                  </button>
                ))}
              </div>
            )}
          </div>

          {/* Zoom Controls (+, -, RESET) */}
          <div className="absolute right-5 top-5 flex items-center gap-1.5">
            <button
              type="button"
              onClick={() => setZoom((z) => Math.min(6, Number((z * 1.25).toFixed(2))))}
              className="flex h-8 w-8 items-center justify-center border border-white/[0.09] bg-[#131316] font-mono text-sm text-white hover:border-white/[0.22] hover:bg-[#1f1f23]"
            >
              +
            </button>
            <button
              type="button"
              onClick={() => setZoom((z) => Math.max(0.35, Number((z * 0.8).toFixed(2))))}
              className="flex h-8 w-8 items-center justify-center border border-white/[0.09] bg-[#131316] font-mono text-sm text-white hover:border-white/[0.22] hover:bg-[#1f1f23]"
            >
              −
            </button>
            <button
              type="button"
              onClick={() => {
                setZoom(1.0);
                setPan({ x: 0, y: 0 });
              }}
              className="flex h-8 items-center border border-white/[0.09] bg-[#131316] px-3 font-mono text-[10px] uppercase tracking-[0.16em] text-white hover:border-white/[0.22] hover:bg-[#1f1f23]"
            >
              RESET
            </button>
          </div>

          {/* Empty state overlay when 0 neurons */}
          {neurons.length === 0 && (
            <div className="pointer-events-none absolute inset-0 flex items-center justify-center p-8">
              <div className="pointer-events-auto max-w-md border border-white/[0.09] bg-[#131316] p-6">
                <p className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#7b9cf5]">
                  BLANK WORKSPACE · 0 NEURONS
                </p>
                <h3 className="mt-2 font-display text-lg font-bold text-white">
                  AnuMemory is empty
                </h3>
                <p className="mt-2 text-sm leading-relaxed text-[#a1a1aa]">
                  After chat exchanges, the centroid-then-LLM cascade extracts facts,
                  decisions, threads, entities, and dead ends into `sqlite-vec`.
                </p>
                <div className="mt-4 flex flex-wrap gap-2">
                  <button
                    type="button"
                    onClick={() => setShowAddForm(true)}
                    className="bg-white px-4 py-2 font-mono text-[11px] font-bold uppercase tracking-[0.14em] text-black hover:bg-neutral-200"
                  >
                    + ADD NEURON
                  </button>
                  {onLoadDemo && (
                    <button
                      type="button"
                      onClick={onLoadDemo}
                      className="border border-white/[0.22] px-4 py-2 font-mono text-[11px] uppercase tracking-[0.14em] text-white hover:bg-[#1f1f23]"
                    >
                      LOAD 230 DEMO NEURONS
                    </button>
                  )}
                </div>
              </div>
            </div>
          )}

          {/* Bottom-left Partition Legend / Filter */}
          <div className="absolute bottom-5 left-5 flex flex-wrap items-center gap-4 bg-[#0a0a0b]/85 px-2 py-1">
            {(Object.keys(PARTITION_META) as PartitionKind[]).map((part) => {
              const meta = PARTITION_META[part];
              const hidden = hiddenPartitions.has(part);
              return (
                <button
                  key={part}
                  type="button"
                  onClick={() => togglePartition(part)}
                  className={`flex items-center gap-2 font-mono text-[10px] uppercase tracking-[0.16em] transition-opacity ${
                    hidden ? 'opacity-35' : 'opacity-100'
                  }`}
                >
                  <span
                    className="inline-block h-2 w-2"
                    style={{ backgroundColor: meta.color, borderRadius: '9999px' }}
                  />
                  <span className="text-[#a1a1aa] hover:text-white">
                    {meta.label}
                  </span>
                </button>
              );
            })}
          </div>
        </div>

        {/* Right Detail Panel */}
        <aside className="flex w-[340px] shrink-0 flex-col border-l border-white/[0.09] bg-[#131316] p-6">
          {showAddForm ? (
            <form onSubmit={submitNewNeuron} className="space-y-4">
              <div className="flex items-center justify-between">
                <span className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#7b9cf5]">
                  NEW MEMORY ITEM
                </span>
                <button
                  type="button"
                  onClick={() => setShowAddForm(false)}
                  className="font-mono text-[10px] uppercase tracking-[0.14em] text-[#a1a1aa] hover:text-white"
                >
                  CANCEL
                </button>
              </div>
              <div className="space-y-1">
                <label className="font-mono text-[10px] uppercase tracking-[0.14em] text-[#a1a1aa]">
                  PARTITION
                </label>
                <select
                  value={newPartition}
                  onChange={(e) => setNewPartition(e.target.value as PartitionKind)}
                  className="w-full border border-white/[0.09] bg-[#0a0a0b] px-3 py-2 font-mono text-[11px] text-white outline-none"
                >
                  {(Object.keys(PARTITION_META) as PartitionKind[]).map((p) => (
                    <option key={p} value={p}>
                      {PARTITION_META[p].label}
                    </option>
                  ))}
                </select>
              </div>
              <div className="space-y-1">
                <label className="font-mono text-[10px] uppercase tracking-[0.14em] text-[#a1a1aa]">
                  TITLE
                </label>
                <input
                  value={newTitle}
                  onChange={(e) => setNewTitle(e.target.value)}
                  placeholder="Neuron title"
                  className="w-full border border-white/[0.09] bg-[#0a0a0b] px-3 py-2 text-sm text-white outline-none focus:border-white/[0.22]"
                />
              </div>
              <div className="space-y-1">
                <label className="font-mono text-[10px] uppercase tracking-[0.14em] text-[#a1a1aa]">
                  BODY
                </label>
                <textarea
                  rows={4}
                  value={newBody}
                  onChange={(e) => setNewBody(e.target.value)}
                  placeholder="Concise compressed memory..."
                  className="w-full border border-white/[0.09] bg-[#0a0a0b] px-3 py-2 text-sm text-white outline-none focus:border-white/[0.22]"
                />
              </div>
              <button
                type="submit"
                className="w-full bg-white py-2.5 font-mono text-[11px] font-bold uppercase tracking-[0.16em] text-black hover:bg-neutral-200"
              >
                SAVE NEURON
              </button>
            </form>
          ) : selectedNeuron ? (
            <div className="flex h-full flex-col">
              <div className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#7b9cf5]">
                {PARTITION_META[selectedNeuron.partition].label} · SELECTED
              </div>
              <h2 className="mt-3 font-display text-[22px] font-bold leading-snug text-white">
                {selectedNeuron.title}
              </h2>
              <p className="mt-4 text-[14px] leading-relaxed text-[#a1a1aa]">
                {selectedNeuron.body}
              </p>

              <div className="mt-6">
                <div className="font-mono text-[10px] uppercase tracking-[0.16em] text-[#71717a]">
                  LINKED
                </div>
                <div className="mt-2 divide-y divide-white/[0.09] border-t border-b border-white/[0.09]">
                  {linkedNeurons.length === 0 ? (
                    <div className="py-3 font-mono text-[11px] text-[#71717a]">
                      No [[links]] yet
                    </div>
                  ) : (
                    linkedNeurons.map((ln) => (
                      <button
                        key={ln.id}
                        type="button"
                        onClick={() => flyToNeuron(ln)}
                        className="flex w-full items-center justify-between py-2.5 text-left text-[14px] font-semibold text-white hover:text-[#7b9cf5]"
                      >
                        <span>[[{ln.title}]]</span>
                      </button>
                    ))
                  )}
                </div>
              </div>

              <div className="mt-6 space-y-2">
                {selectedNeuron.chatId ? (
                  <button
                    type="button"
                    onClick={() => onJumpToChat(selectedNeuron.chatId!)}
                    className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#71717a] hover:text-white"
                  >
                    CHAT · {selectedNeuron.chatTitle}
                  </button>
                ) : (
                  <div className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#71717a]">
                    SOURCE · {selectedNeuron.chatTitle}
                  </div>
                )}
                <div className="font-mono text-[10px] uppercase tracking-[0.14em] text-[#5c5c66]">
                  EMBEDDING · {selectedNeuron.embeddingModel}
                </div>
              </div>

              <div className="mt-auto pt-4">
                <button
                  type="button"
                  onClick={() => setShowAddForm(true)}
                  className="w-full border border-white/[0.09] py-2 font-mono text-[11px] uppercase tracking-[0.16em] text-[#a1a1aa] hover:border-white/[0.22] hover:text-white"
                >
                  + ADD NEURON
                </button>
              </div>
            </div>
          ) : (
            <div className="flex h-full flex-col justify-between">
              <div>
                <div className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#71717a]">
                  INSPECTOR
                </div>
                <p className="mt-3 text-sm text-[#a1a1aa]">
                  Select any neuron on the map to inspect its partition, linked
                  items, embedding provenance, and source chat.
                </p>
              </div>
              <button
                type="button"
                onClick={() => setShowAddForm(true)}
                className="w-full border border-white/[0.09] py-2 font-mono text-[11px] uppercase tracking-[0.16em] text-white hover:border-white/[0.22]"
              >
                + ADD NEURON
              </button>
            </div>
          )}
        </aside>
      </div>
    </div>
  );
};
