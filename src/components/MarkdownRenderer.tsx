import React, { useState } from 'react';
import { Check, Copy } from 'lucide-react';

interface MarkdownRendererProps {
  markdown: string;
  selectMode: boolean;
  onCitationClick?: (citationId: number) => void;
}

export const MarkdownRenderer: React.FC<MarkdownRendererProps> = ({
  markdown,
  selectMode,
  onCitationClick,
}) => {
  const [copiedBlock, setCopiedBlock] = useState<number | null>(null);

  if (selectMode) {
    return (
      <textarea
        readOnly
        value={markdown}
        rows={Math.min(20, Math.max(4, markdown.split('\n').length + 1))}
        className="w-full resize-none bg-[#131316] font-sans text-[15px] leading-[1.7] text-white outline-none selection:bg-[#7b9cf5]/30"
      />
    );
  }

  // Parse fenced code blocks and prose blocks cleanly
  const segments: Array<{ type: 'prose' | 'code'; lang?: string; content: string }> = [];
  const fenceRegex = /```([a-zA-Z0-9_-]*)\n([\s\S]*?)```/g;
  let lastIndex = 0;
  let match: RegExpExecArray | null;

  while ((match = fenceRegex.exec(markdown)) !== null) {
    if (match.index > lastIndex) {
      segments.push({
        type: 'prose',
        content: markdown.slice(lastIndex, match.index),
      });
    }
    segments.push({
      type: 'code',
      lang: match[1] || 'CODE',
      content: match[2].replace(/\n$/, ''),
    });
    lastIndex = fenceRegex.lastIndex;
  }
  if (lastIndex < markdown.length) {
    segments.push({
      type: 'prose',
      content: markdown.slice(lastIndex),
    });
  }

  const renderInline = (line: string) => {
    // Split inline code, bold, and [N] citations
    const parts = line.split(/(`[^`]+`|\*\*[^*]+\*\*|\[\d+\])/g);
    return parts.map((part, i) => {
      if (part.startsWith('`') && part.endsWith('`')) {
        return (
          <code
            key={i}
            className="mx-0.5 border border-white/[0.09] bg-[#1d1d20] px-1.5 py-0.5 font-mono text-[12.5px] text-white"
          >
            {part.slice(1, -1)}
          </code>
        );
      }
      if (part.startsWith('**') && part.endsWith('**')) {
        return (
          <strong key={i} className="font-semibold text-white">
            {part.slice(2, -2)}
          </strong>
        );
      }
      const citMatch = part.match(/^\[(\d+)\]$/);
      if (citMatch) {
        const citNum = Number(citMatch[1]);
        return (
          <button
            key={i}
            type="button"
            onClick={() => onCitationClick?.(citNum)}
            className="ml-0.5 align-super font-mono text-[10px] font-bold text-[#7b9cf5] hover:underline"
          >
            {citNum}
          </button>
        );
      }
      return <React.Fragment key={i}>{part}</React.Fragment>;
    });
  };

  return (
    <div className="space-y-3 text-[15px] leading-[1.7] text-[#f4f4f6] select-text">
      {segments.map((seg, idx) => {
        if (seg.type === 'code') {
          return (
            <div
              key={idx}
              className="border border-white/[0.09] bg-[#0a0a0b]"
            >
              <div className="flex items-center justify-between border-b border-white/[0.09] px-3.5 py-2">
                <span className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#a1a1aa]">
                  {seg.lang?.toUpperCase() || 'CODE'}
                </span>
                <button
                  type="button"
                  onClick={() => {
                    navigator.clipboard?.writeText(seg.content);
                    setCopiedBlock(idx);
                    setTimeout(() => setCopiedBlock(null), 1400);
                  }}
                  className="flex items-center gap-1.5 border border-white/[0.09] px-2 py-0.5 font-mono text-[10px] uppercase tracking-[0.14em] text-[#a1a1aa] hover:border-white/[0.22] hover:text-white"
                >
                  {copiedBlock === idx ? (
                    <>
                      <Check className="h-3 w-3 text-[#7b9cf5]" /> COPIED
                    </>
                  ) : (
                    <>
                      <Copy className="h-3 w-3" /> COPY
                    </>
                  )}
                </button>
              </div>
              <pre className="overflow-x-auto p-3.5 font-mono text-[12.5px] leading-[1.6] text-white">
                <code>{seg.content}</code>
              </pre>
            </div>
          );
        }

        const lines = seg.content.split('\n');
        return (
          <div key={idx} className="space-y-2.5">
            {lines.map((line, lIdx) => {
              const trimmed = line.trim();
              if (!trimmed) return null;
              if (trimmed.startsWith('### ')) {
                return (
                  <h3
                    key={lIdx}
                    className="pt-2 font-display text-[17px] font-bold tracking-tight text-white"
                  >
                    {renderInline(trimmed.slice(4))}
                  </h3>
                );
              }
              if (trimmed.startsWith('## ')) {
                return (
                  <h2
                    key={lIdx}
                    className="pt-2 font-display text-[20px] font-bold tracking-tight text-white"
                  >
                    {renderInline(trimmed.slice(3))}
                  </h2>
                );
              }
              if (trimmed.startsWith('# ')) {
                return (
                  <h1
                    key={lIdx}
                    className="pt-2 font-display text-[24px] font-bold tracking-tight text-white"
                  >
                    {renderInline(trimmed.slice(2))}
                  </h1>
                );
              }
              if (/^\d+\.\s/.test(trimmed)) {
                return (
                  <p key={lIdx} className="pl-4">
                    {renderInline(trimmed)}
                  </p>
                );
              }
              if (trimmed.startsWith('- ') || trimmed.startsWith('* ')) {
                return (
                  <p key={lIdx} className="flex gap-2.5 pl-2">
                    <span className="text-[#71717a]">•</span>
                    <span>{renderInline(trimmed.slice(2))}</span>
                  </p>
                );
              }
              return <p key={lIdx}>{renderInline(trimmed)}</p>;
            })}
          </div>
        );
      })}
    </div>
  );
};
