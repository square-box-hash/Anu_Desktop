import React, { useState } from 'react';
import { HarnessConfig, SkillItem } from '../types/anu';

interface SkillsHarnessViewProps {
  skills: SkillItem[];
  harness: HarnessConfig;
  availableTools: string[];
  onToggleSkill: (id: string) => void;
  onAddSkill: (skill: Omit<SkillItem, 'id'>) => void;
  onUpdateHarness: (next: HarnessConfig) => void;
  onLoadDemo?: () => void;
}

export const SkillsHarnessView: React.FC<SkillsHarnessViewProps> = ({
  skills,
  harness,
  availableTools,
  onToggleSkill,
  onAddSkill,
  onUpdateHarness,
  onLoadDemo,
}) => {
  const [showNewForm, setShowNewForm] = useState(false);
  const [name, setName] = useState('');
  const [description, setDescription] = useState('');
  const [instructions, setInstructions] = useState('');
  const [reqTools, setReqTools] = useState('');

  const handleCreate = (e: React.FormEvent) => {
    e.preventDefault();
    if (!name.trim()) return;
    onAddSkill({
      name: name.trim(),
      description: description.trim() || 'Custom local SKILL.md package',
      instructions: instructions.trim() || '# Skill Instructions',
      requiredTools: reqTools
        .split(',')
        .map((s) => s.trim())
        .filter(Boolean),
      enabled: true,
    });
    setName('');
    setDescription('');
    setInstructions('');
    setReqTools('');
    setShowNewForm(false);
  };

  return (
    <div className="flex h-full flex-col bg-[#131316]">
      {/* Section Header */}
      <div className="flex h-12 shrink-0 items-center justify-between border-b border-white/[0.09] bg-[#0a0a0b] px-6">
        <div className="flex items-center gap-2 font-mono text-[11px] uppercase tracking-[0.16em]">
          <span className="text-[#a1a1aa]">05 /</span>
          <span className="font-bold text-white">SKILLS &amp; HARNESS</span>
        </div>
        <div className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#a1a1aa]">
          AGENT LOOP · V1
        </div>
      </div>

      {/* Two-Column Split */}
      <div className="grid min-h-0 flex-1 grid-cols-1 divide-y divide-white/[0.09] lg:grid-cols-2 lg:divide-x lg:divide-y-0">
        {/* Left: Installed Skills */}
        <section className="overflow-y-auto p-10">
          <div className="flex items-start justify-between gap-4">
            <div>
              <div className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#7b9cf5]">
                SKILLS
              </div>
              <h2 className="mt-2 font-display text-[30px] font-bold tracking-tight text-white">
                Installed
              </h2>
            </div>
            <button
              type="button"
              onClick={() => setShowNewForm((s) => !s)}
              className="border border-white/[0.22] px-3.5 py-2 font-mono text-[10px] uppercase tracking-[0.16em] text-white hover:bg-[#1f1f23]"
            >
              {showNewForm ? 'CANCEL' : '+ ADD SKILL'}
            </button>
          </div>

          {showNewForm && (
            <form
              onSubmit={handleCreate}
              className="mt-6 space-y-3 border border-white/[0.09] bg-[#16161a] p-4"
            >
              <input
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="Skill name (e.g. JEE step checker)"
                className="w-full border border-white/[0.09] bg-[#0a0a0b] px-3 py-2 text-sm text-white outline-none focus:border-white/[0.22]"
              />
              <input
                value={description}
                onChange={(e) => setDescription(e.target.value)}
                placeholder="Short description"
                className="w-full border border-white/[0.09] bg-[#0a0a0b] px-3 py-2 text-sm text-white outline-none focus:border-white/[0.22]"
              />
              <input
                value={reqTools}
                onChange={(e) => setReqTools(e.target.value)}
                placeholder="Required tools (comma-separated, e.g. memory.get, search.web)"
                className="w-full border border-white/[0.09] bg-[#0a0a0b] px-3 py-2 font-mono text-xs text-white outline-none focus:border-white/[0.22]"
              />
              <textarea
                rows={3}
                value={instructions}
                onChange={(e) => setInstructions(e.target.value)}
                placeholder="SKILL.md instructions injected when matched..."
                className="w-full border border-white/[0.09] bg-[#0a0a0b] px-3 py-2 font-mono text-xs text-white outline-none focus:border-white/[0.22]"
              />
              <button
                type="submit"
                className="bg-white px-4 py-2 font-mono text-[11px] font-bold uppercase tracking-[0.14em] text-black hover:bg-neutral-200"
              >
                SAVE SKILL.MD
              </button>
            </form>
          )}

          {skills.length === 0 ? (
            <div className="mt-8 border-t border-white/[0.09] pt-8">
              <p className="text-sm leading-relaxed text-[#a1a1aa]">
                No skills installed in <span className="font-mono text-white">%APPDATA%\Anu\skills\</span> yet.
                Skills match against incoming prompts and inject only relevant instructions.
              </p>
              {onLoadDemo && (
                <button
                  type="button"
                  onClick={onLoadDemo}
                  className="mt-4 border border-white/[0.22] px-4 py-2 font-mono text-[10px] uppercase tracking-[0.16em] text-white hover:bg-[#1f1f23]"
                >
                  LOAD STARTER SKILL TEMPLATES
                </button>
              )}
            </div>
          ) : (
            <div className="mt-6 divide-y divide-white/[0.09] border-t border-b border-white/[0.09]">
              {skills.map((skill) => {
                const missing = skill.requiredTools.filter(
                  (t) => !availableTools.includes(t),
                );
                return (
                  <div
                    key={skill.id}
                    className="flex items-center justify-between gap-4 py-5"
                  >
                    <div className="min-w-0">
                      <div className="text-[15px] font-medium text-white">
                        {skill.name}
                      </div>
                      <div className="mt-1 text-[13px] text-[#a1a1aa]">
                        {skill.description}
                      </div>
                      {missing.length > 0 && (
                        <div className="mt-1.5 font-mono text-[10px] uppercase tracking-[0.12em] text-amber-400">
                          MISSING TOOLS: {missing.join(', ')}
                        </div>
                      )}
                    </div>
                    <div className="flex shrink-0 items-center gap-4">
                      <span
                        className={`font-mono text-[11px] uppercase tracking-[0.16em] ${
                          skill.enabled ? 'text-[#7b9cf5]' : 'text-[#71717a]'
                        }`}
                      >
                        {skill.enabled ? 'ON' : 'OFF'}
                      </span>
                      <button
                        type="button"
                        onClick={() => onToggleSkill(skill.id)}
                        className={
                          skill.enabled
                            ? 'border border-white/[0.18] px-4 py-1.5 text-[12px] font-medium text-white hover:bg-[#1f1f23]'
                            : 'bg-white px-4 py-1.5 text-[12px] font-semibold text-black hover:bg-neutral-200'
                        }
                      >
                        {skill.enabled ? 'Disable' : 'Enable'}
                      </button>
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </section>

        {/* Right: Agent Loop Harness */}
        <section className="overflow-y-auto p-10">
          <div className="font-mono text-[11px] uppercase tracking-[0.16em] text-[#7b9cf5]">
            HARNESS
          </div>
          <h2 className="mt-2 font-display text-[30px] font-bold tracking-tight text-white">
            Agent loop
          </h2>

          <div className="mt-6 divide-y divide-white/[0.09] border-t border-b border-white/[0.09]">
            {[
              {
                idx: '01',
                title: '<think> Route',
                sub: 'Pick tier: Fast · Standard · Strong',
              },
              {
                idx: '02',
                title: '<plan> Tools',
                sub: `Max ${harness.maxToolCalls} calls · ${
                  harness.requireWriteApproval ? 'approve writes' : 'auto writes'
                }`,
              },
              {
                idx: '03',
                title: '<verify> Check',
                sub: 'Re-read sources before answering',
              },
              {
                idx: '04',
                title: '<reframe> Recover',
                sub: 'On contradiction, compare with memory',
              },
            ].map((stage) => (
              <div key={stage.idx} className="flex items-start gap-6 py-5">
                <span className="pt-0.5 font-mono text-[11px] text-[#71717a] tabular-nums">
                  {stage.idx}
                </span>
                <div>
                  <div className="text-[15px] font-medium text-white">
                    {stage.title}
                  </div>
                  <div className="mt-1 text-[13px] text-[#a1a1aa]">
                    {stage.sub}
                  </div>
                </div>
              </div>
            ))}
          </div>

          {/* Harness Limit Controls */}
          <div className="mt-8 grid grid-cols-1 gap-4 border border-white/[0.09] bg-[#16161a] p-5 sm:grid-cols-3">
            <div>
              <label className="font-mono text-[10px] uppercase tracking-[0.14em] text-[#a1a1aa]">
                MAX TOOL CALLS
              </label>
              <input
                type="number"
                min={1}
                max={32}
                value={harness.maxToolCalls}
                onChange={(e) =>
                  onUpdateHarness({
                    ...harness,
                    maxToolCalls: Math.max(1, Number(e.target.value) || 8),
                  })
                }
                className="mt-1.5 w-full border border-white/[0.09] bg-[#0a0a0b] px-3 py-1.5 font-mono text-sm text-white tabular-nums outline-none"
              />
            </div>
            <div>
              <label className="font-mono text-[10px] uppercase tracking-[0.14em] text-[#a1a1aa]">
                WALL TIME (SEC)
              </label>
              <input
                type="number"
                min={5}
                max={300}
                value={harness.maxWallSeconds}
                onChange={(e) =>
                  onUpdateHarness({
                    ...harness,
                    maxWallSeconds: Math.max(5, Number(e.target.value) || 60),
                  })
                }
                className="mt-1.5 w-full border border-white/[0.09] bg-[#0a0a0b] px-3 py-1.5 font-mono text-sm text-white tabular-nums outline-none"
              />
            </div>
            <div className="flex flex-col justify-between">
              <label className="font-mono text-[10px] uppercase tracking-[0.14em] text-[#a1a1aa]">
                SIDE-EFFECTS
              </label>
              <button
                type="button"
                onClick={() =>
                  onUpdateHarness({
                    ...harness,
                    requireWriteApproval: !harness.requireWriteApproval,
                  })
                }
                className="mt-1.5 border border-white/[0.18] bg-[#0a0a0b] px-3 py-1.5 font-mono text-[11px] uppercase tracking-[0.12em] text-white hover:bg-[#1f1f23]"
              >
                {harness.requireWriteApproval ? 'APPROVE WRITES' : 'AUTO ALLOW'}
              </button>
            </div>
          </div>
        </section>
      </div>
    </div>
  );
};
