import React, { useState, useEffect, useRef } from 'react';
import { createPortal } from 'react-dom';
import { invoke } from '@tauri-apps/api/core';
import { X, Sparkles, Copy, CheckCheck, BookOpen, Moon, Compass, Award, Check, Play, Camera } from 'lucide-react';
import { formatDuration } from '../utils/formatDuration';
import { sound } from '../utils/sound';
import { logger } from '../utils/logger';
import { generateFlowPostcard } from '../utils/postcardGenerator';

interface EveningEpilogueModalProps {
  isOpen: boolean;
  onClose: () => void;
  dateStr: string;
  activitiesCount: number;
  episodesCount: number;
  totalFocusSeconds: number;
  deepFocusSeconds?: number;
  synthesisMarkdown?: string;
  episodes?: Array<{
    window_title: string;
    app_name: string;
    duration: number;
    isShield?: boolean;
    tools?: string[];
    toolsCount?: number;
  }>;
  onOpenVaultFile?: () => void;
  periodType?: "day" | "week" | "month";
  activeIntention?: string;
  intentAlignmentPct?: number | null;
  tomorrowShift?: string;
  onReflectionSaved?: () => Promise<void> | void;
}

export const EveningEpilogueModal: React.FC<EveningEpilogueModalProps> = ({
  isOpen,
  onClose,
  dateStr,
  activitiesCount,
  episodesCount,
  totalFocusSeconds,
  deepFocusSeconds = 0,
  synthesisMarkdown,
  episodes = [],
  onOpenVaultFile,
  periodType = "day",
  activeIntention,
  intentAlignmentPct = null,
  tomorrowShift,
  onReflectionSaved,
}) => {
  const [copied, setCopied] = useState(false);
  const [isSealing, setIsSealing] = useState(false);
  const sealInFlightRef = useRef(false);
  const [isSealed, setIsSealed] = useState(false);
  const [isPlayingReel, setIsPlayingReel] = useState(false);
  const [activeReelIndex, setActiveReelIndex] = useState<number | null>(null);
  const [reelProgress, setReelProgress] = useState(0);
  const [isExportingPostcard, setIsExportingPostcard] = useState(false);
  const [postcardCopied, setPostcardCopied] = useState(false);
  const [reflectionInput, setReflectionInput] = useState("");
  const [isSavingReflection, setIsSavingReflection] = useState(false);
  const [reflectionSaved, setReflectionSaved] = useState(false);
  const [localPersonalReflections, setLocalPersonalReflections] = useState<string[]>([]);
  const reelRafRef = useRef<number | null>(null);
  const reelTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    setIsSealed(false);
    setIsPlayingReel(false);
    setActiveReelIndex(null);
    setReelProgress(0);
    setReflectionInput("");
    setReflectionSaved(false);
    setLocalPersonalReflections([]);
    if (reelRafRef.current !== null) {
      cancelAnimationFrame(reelRafRef.current);
      reelRafRef.current = null;
    }
    if (reelTimeoutRef.current !== null) {
      clearTimeout(reelTimeoutRef.current);
      reelTimeoutRef.current = null;
    }
  }, [isOpen, dateStr, periodType]);

  useEffect(() => {
    return () => {
      if (reelRafRef.current !== null) cancelAnimationFrame(reelRafRef.current);
      if (reelTimeoutRef.current !== null) clearTimeout(reelTimeoutRef.current);
    };
  }, []);

  useEffect(() => {
    if (isOpen) {
      sound.playEveningEpilogue();
    }
  }, [isOpen]);

  useEffect(() => {
    if (!isOpen) return;
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [isOpen, onClose]);

  if (!isOpen) return null;

  // Extract a clean reflection text from synthesis markdown if available
  const cleanReflection = (() => {
    if (!synthesisMarkdown) return null;
    const lines = synthesisMarkdown.split('\n');
    const reflectionIdx = lines.findIndex(l => l.includes('Reflection') || l.includes('Synthesis'));
    if (reflectionIdx !== -1) {
      const extracted = lines.slice(reflectionIdx + 1, reflectionIdx + 6)
        .filter(l => !l.startsWith('#') && !l.startsWith('---') && l.trim().length > 0)
        .join(' ');
      if (extracted.trim()) return extracted.trim();
    }
    return null;
  })();

  // Extract personal reflections from ## 💭 Personal Reflections in synthesisMarkdown
  const personalReflections = (() => {
    const items: string[] = [];
    if (synthesisMarkdown) {
      const lines = synthesisMarkdown.split('\n');
      const startIdx = lines.findIndex(l => l.trim().startsWith('##') && l.includes('Personal Reflections'));
      if (startIdx !== -1) {
        for (let i = startIdx + 1; i < lines.length; i++) {
          const line = lines[i].trim();
          if (line.startsWith('##')) break;
          if (!line) continue;
          const cleaned = line.replace(/^[-*]\s+/, '').trim();
          if (cleaned && !items.includes(cleaned)) {
            items.push(cleaned);
          }
        }
      }
    }
    for (const localNote of localPersonalReflections) {
      if (!items.includes(localNote)) {
        items.push(localNote);
      }
    }
    return items;
  })();

  const handleSavePersonalReflection = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = reflectionInput.trim();
    if (!trimmed || isSavingReflection) return;
    setIsSavingReflection(true);
    try {
      await invoke('add_journal', {
        notes: trimmed,
        activityId: null,
        activityIds: null,
      });
      try {
        await invoke('compile_period_note', {
          periodType,
          dateKey: dateStr,
          skipAi: true,
        });
      } catch {}
      await onReflectionSaved?.();
      sound.playIgniteFocus();
      setLocalPersonalReflections(prev => (prev.includes(trimmed) ? prev : [...prev, trimmed]));
      setReflectionInput("");
      setReflectionSaved(true);
      setTimeout(() => setReflectionSaved(false), 3000);
    } catch {
      logger.error("EveningEpilogueModal", "save_personal_reflection_failed");
    } finally {
      setIsSavingReflection(false);
    }
  };

  // Extract up to 4 distinct highlights from chapters/episodes
  const highlights = episodes
    .filter(ep => !ep.isShield && ep.window_title && ep.window_title !== 'Creative Flow')
    .slice(0, 4)
    .map(ep => ({
      title: ep.window_title,
      app: ep.app_name,
      duration: ep.duration,
      toolsCount: ep.toolsCount || (ep.tools ? ep.tools.length : 1),
    }));

  const handleSealCeremony = async () => {
    if (sealInFlightRef.current || isSealing || isSealed) return;
    sealInFlightRef.current = true;
    setIsSealing(true);
    try {
      await invoke('compile_period_note', {
        periodType,
        dateKey: dateStr,
      });
      sound.playIgniteFocus();
      setIsSealed(true);
    } catch (err) {
      logger.error("EveningEpilogueModal", "seal_chapter_failed");
    } finally {
      sealInFlightRef.current = false;
      setIsSealing(false);
    }
  };

  const handlePlayReel = () => {
    if (isPlayingReel) return;
    setIsPlayingReel(true);
    setActiveReelIndex(0);
    setReelProgress(0);
    sound.playReelSweep(0);

    const startTime = performance.now();
    const duration = 4500;
    const numChapters = highlights.length || 1;

    const animFrame = (now: number) => {
      const elapsed = now - startTime;
      const progress = Math.min(1, elapsed / duration);
      setReelProgress(progress);

      const currentChapter = Math.min(numChapters - 1, Math.floor(progress * numChapters));
      setActiveReelIndex(prev => {
        if (prev !== currentChapter) {
          sound.playReelSweep(currentChapter);
        }
        return currentChapter;
      });

      if (progress < 1) {
        reelRafRef.current = requestAnimationFrame(animFrame);
      } else {
        reelRafRef.current = null;
        reelTimeoutRef.current = setTimeout(() => {
          reelTimeoutRef.current = null;
          setIsPlayingReel(false);
          setActiveReelIndex(null);
          sound.playEveningEpilogue();
        }, 500);
      }
    };

    reelRafRef.current = requestAnimationFrame(animFrame);
  };

  const handleCopy = async () => {
    const titlePrefix = periodType === "week" ? "🌟 Weekly Review" : periodType === "month" ? "🌌 Monthly Review" : "🌅 Daily Review";
    const personalBlock = personalReflections.length > 0
      ? `Personal Reflections:\n${personalReflections.map(r => `- ${r}`).join('\n')}\n\n`
      : '';
    const textToCopy = `${titlePrefix} — ${dateStr}\n` +
      `⏱️ Total Time: ${formatDuration(totalFocusSeconds)} across ${episodesCount} Sessions\n\n` +
      (cleanReflection ? `"${cleanReflection}"\n\n` : '') +
      personalBlock +
      `Top Projects:\n` +
      highlights.map((h, i) => `#${i + 1} ${h.title} (${h.app} · ${formatDuration(h.duration)})`).join('\n') +
      `\n\nSaved privately with LifeMirror Desktop.`;

    try {
      await navigator.clipboard.writeText(textToCopy);
      setCopied(true);
      setTimeout(() => setCopied(false), 2000);
    } catch (err) {
      logger.error("EveningEpilogueModal", "copy_epilogue_failed");
    }
  };

  const handleExportPostcard = async () => {
    if (isExportingPostcard) return;
    setIsExportingPostcard(true);
    try {
      const blob = await generateFlowPostcard({
        dateStr,
        totalFocusSeconds,
        episodesCount,
        activitiesCount,
        purityScore: 94,
        highlights,
        biographerQuote: cleanReflection || undefined,
        periodType,
      });

      // Attempt clipboard copy first
      try {
        if (typeof ClipboardItem !== "undefined" && navigator.clipboard && navigator.clipboard.write) {
          await navigator.clipboard.write([
            new ClipboardItem({ "image/png": blob })
          ]);
        }
      } catch {}

      // Also trigger file download for permanence
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = `lifemirror-${periodType}-flow-${dateStr}.png`;
      a.click();
      setTimeout(() => URL.revokeObjectURL(url), 1000);

      sound.playCelebration();
      setPostcardCopied(true);
      setTimeout(() => setPostcardCopied(false), 3000);
    } catch (err) {
      logger.error("EveningEpilogueModal", "export_postcard_failed");
    } finally {
      setIsExportingPostcard(false);
    }
  };

  return createPortal(
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 backdrop-blur-md p-4 animate-in fade-in duration-300"
      onClick={onClose}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={periodType === "week" ? "Weekly Review" : periodType === "month" ? "Monthly Review" : "Daily Review"}
        onClick={(e) => e.stopPropagation()}
        className="relative w-full max-w-2xl max-h-[90vh] overflow-y-auto no-scrollbar glass rounded-3xl shadow-2xl border border-amber-500/25 bg-gradient-to-b from-[var(--card-bg)] via-[var(--bg-color)] to-[var(--bg-color)] animate-in zoom-in-95 duration-300"
      >
        
        {/* Golden Hour Ambient Specular Glow */}
        <div className="absolute top-0 inset-x-0 h-1.5 bg-gradient-to-r from-transparent via-amber-400/80 to-transparent" />

        {/* Modal Header */}
        <div className="flex items-center justify-between px-7 py-5 border-b border-[var(--border-color)]/60">
          <div className="flex items-center gap-3">
            <div className="w-9 h-9 rounded-2xl bg-amber-500/15 border border-amber-500/30 flex items-center justify-center text-amber-700 dark:text-amber-400 shadow-xs">
              {periodType === "week" ? <Sparkles className="w-4 h-4" /> : <Moon className="w-4 h-4" />}
            </div>
            <div>
              <span className="text-[10px] font-bold text-amber-700 dark:text-amber-400 uppercase tracking-widest block">
                {periodType === "week" ? "Week in Review" : periodType === "month" ? "Month in Review" : "Day in Review"}
              </span>
              <h3 className="text-base font-semibold text-[var(--text-color)]">
                {periodType === "week" ? "Weekly Review" : periodType === "month" ? "Monthly Review" : "Daily Review"}
              </h3>
            </div>
          </div>
          <button
            onClick={onClose}
            className="text-[var(--text-muted)] hover:text-[var(--text-color)] hover:bg-zinc-500/10 p-2 rounded-xl transition-colors cursor-pointer"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Card Content */}
        <div className="p-7 space-y-5">
          
          {/* Hero River Miniature Visualization */}
          <div className="p-5 rounded-2xl bg-gradient-to-br from-amber-500/10 via-violet-500/5 to-transparent border border-amber-500/20 relative overflow-hidden">
            <div className="flex items-center justify-between mb-2">
              <span className="text-xs font-semibold text-amber-800 dark:text-amber-300 flex items-center gap-1.5">
                <Compass className="w-3.5 h-3.5" />
                <span>{periodType === "week" ? "Your Week" : periodType === "month" ? "Your Month" : "Your Day"}</span>
              </span>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={handlePlayReel}
                  disabled={isPlayingReel}
                  className={`flex items-center gap-1.5 px-2.5 py-1 rounded-xl text-xs font-bold transition-all cursor-pointer ${
                    isPlayingReel
                      ? "bg-amber-500/20 text-amber-700 dark:text-amber-300 border border-amber-500/40 animate-pulse"
                      : "bg-amber-500/10 hover:bg-amber-500/25 text-amber-700 dark:text-amber-300 border border-amber-500/30 shadow-xs hover:scale-105"
                  }`}
                  title={periodType === "week" ? "Replay this week's highlights" : "Replay today's highlights"}
                >
                  <Play className={`w-3 h-3 ${isPlayingReel ? "animate-spin" : "fill-current"}`} />
                  <span>{isPlayingReel ? "Playing..." : periodType === "week" ? "Replay Week" : "Replay Day"}</span>
                </button>
                <span className="text-xs font-mono text-[var(--text-muted)] font-semibold">
                  {dateStr}
                </span>
              </div>
            </div>

            {/* Abstract Serpentine River Line with Warm Sunset Lighting */}
            <div className="h-12 w-full relative flex items-center justify-center">
              <svg className="w-full h-full overflow-visible" viewBox="0 0 400 45">
                <defs>
                  <linearGradient id="epilogueRiverGradient" x1="0%" y1="0%" x2="100%" y2="0%">
                    <stop offset="0%" stopColor="#f59e0b" stopOpacity="0.4" />
                    <stop offset="50%" stopColor="#8b5cf6" stopOpacity="0.9" />
                    <stop offset="100%" stopColor="#ec4899" stopOpacity="0.8" />
                  </linearGradient>
                </defs>
                <path
                  d="M 10 22 C 90 4, 120 40, 200 22 C 280 4, 310 40, 390 22"
                  fill="none"
                  stroke="url(#epilogueRiverGradient)"
                  strokeWidth="3.5"
                  strokeLinecap="round"
                />
                <circle cx="60" cy="16" r="4.5" className="fill-amber-400 animate-pulse" />
                <circle cx="200" cy="22" r="4.5" className="fill-violet-400" />
                <circle cx="340" cy="28" r="5" className="fill-pink-400 shadow-md" />

                {/* Animated Luminous Comet along the River during Daily Reel */}
                {isPlayingReel && (
                  <g>
                    <circle
                      cx={10 + reelProgress * 380}
                      cy={22 + Math.sin(reelProgress * Math.PI * 2) * 16}
                      r="10"
                      className="fill-amber-400/30 animate-ping"
                    />
                    <circle
                      cx={10 + reelProgress * 380}
                      cy={22 + Math.sin(reelProgress * Math.PI * 2) * 16}
                      r="5.5"
                      className="fill-amber-300 shadow-[0_0_18px_rgba(251,191,36,1)]"
                    />
                  </g>
                )}
              </svg>
            </div>

            <div className="grid grid-cols-2 sm:grid-cols-4 gap-2 mt-2 pt-3 border-t border-[var(--border-color)]/40 text-center">
              <div title="Total tracked time across all apps and browsing sessions">
                <span className="text-[10px] uppercase tracking-wider text-[var(--text-muted)] block">Total Time</span>
                <span className="text-sm font-bold text-[var(--text-color)] font-mono">{formatDuration(totalFocusSeconds)}</span>
                <span className="text-[9px] text-[var(--text-muted)] block">All tracked apps</span>
              </div>
              <div title="Focused work & creation time">
                <span className="text-[10px] uppercase tracking-wider text-violet-700 dark:text-violet-400 block">Focus Time</span>
                <span className="text-sm font-bold text-[var(--text-color)] tabular-nums">{formatDuration(deepFocusSeconds)}</span>
                <span className="text-[9px] text-[var(--text-muted)] block">Deep work</span>
              </div>
              <div>
                <span className="text-[10px] uppercase tracking-wider text-[var(--text-muted)] block">Sessions</span>
                <span className="text-sm font-bold text-[var(--text-color)] font-mono">{episodesCount}</span>
              </div>
              <div>
                <span className="text-[10px] uppercase tracking-wider text-[var(--text-muted)] block">Activities</span>
                <span className="text-sm font-bold text-[var(--text-color)] font-mono">{activitiesCount}</span>
              </div>
            </div>
          </div>

          {/* Biographer's Literary Reflection & Personal Closing Line */}
          <div className="p-4 rounded-2xl bg-[var(--surface-color)] border border-[var(--border-color)] space-y-3">
            <div className="flex items-center justify-between gap-2">
              <span className="text-[11px] font-semibold text-amber-800 dark:text-amber-400 uppercase tracking-wider flex items-center gap-1.5">
                <Sparkles className="w-3.5 h-3.5" />
                <span>Reflection</span>
              </span>
              {reflectionSaved && (
                <span className="inline-flex items-center gap-1 text-[11px] font-semibold text-emerald-500">
                  <Check className="w-3 h-3" />
                  Saved to Today&apos;s Review
                </span>
              )}
            </div>
            <p className="text-sm text-[var(--text-color)] leading-relaxed text-pretty max-w-[60ch]">
              {cleanReflection || 'A dedicated day of craftsmanship and quiet persistence. Your digital mind moved through chapters of focus, leaving meaningful artifacts along the river of time.'}
            </p>

            {personalReflections.length > 0 && (
              <ul className="space-y-1.5 pt-2 border-t border-[var(--border-color)]/60">
                {personalReflections.map((note, idx) => (
                  <li key={idx} className="text-xs text-[var(--text-color)]/90 italic pl-2.5 border-l-2 border-amber-500/40">
                    “{note}”
                  </li>
                ))}
              </ul>
            )}

            {periodType === "day" && (
              <form onSubmit={handleSavePersonalReflection} className="flex items-center gap-2 pt-1">
                <label htmlFor="epilogue-reflection-input" className="sr-only">
                  One honest sentence to close the day
                </label>
                <input
                  id="epilogue-reflection-input"
                  type="text"
                  value={reflectionInput}
                  onChange={(e) => setReflectionInput(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && (e.nativeEvent.isComposing || e.keyCode === 229)) {
                      e.preventDefault();
                    }
                  }}
                  placeholder="One honest sentence to close the day..."
                  className="flex-1 px-3 py-1.5 rounded-xl bg-[var(--card-bg)] border border-[var(--border-color)] text-xs text-[var(--text-color)] focus:outline-none focus:border-amber-500/50 placeholder:text-[var(--text-muted)]/60 min-w-0"
                />
                <button
                  type="submit"
                  disabled={!reflectionInput.trim() || isSavingReflection}
                  className="px-3 py-1.5 rounded-xl bg-violet-600 hover:bg-violet-500 disabled:opacity-40 text-white text-xs font-semibold transition-all cursor-pointer shrink-0"
                >
                  {isSavingReflection ? "Saving..." : "Save"}
                </button>
              </form>
            )}
          </div>

          {/* Intention vs. Reality & Tomorrow's 1% Shift */}
          {((activeIntention && activeIntention !== "false" && intentAlignmentPct !== null) || tomorrowShift) && (
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5 text-xs">
              {activeIntention && activeIntention !== "false" && intentAlignmentPct !== null && (
                <div className="p-3 rounded-xl bg-violet-500/10 border border-violet-500/20">
                  <span className="text-[10px] font-bold text-violet-700 dark:text-violet-400 uppercase tracking-wider block">
                    Intention vs. Reality
                  </span>
                  <span className="font-semibold text-[var(--text-color)] mt-1 block">
                    {intentAlignmentPct}% aligned with “{activeIntention}”
                  </span>
                </div>
              )}
              {tomorrowShift && (
                <div className="p-3 rounded-xl bg-amber-500/10 border border-amber-500/20">
                  <span className="text-[10px] font-bold text-amber-800 dark:text-amber-400 uppercase tracking-wider block">
                    Tomorrow's 1% Shift
                  </span>
                  <span className="text-[var(--text-color)] mt-1 block leading-snug">
                    {tomorrowShift}
                  </span>
                </div>
              )}
            </div>
          )}

          {/* Key Flow Highlights */}
          {highlights.length > 0 && (
            <div className="space-y-2">
              <span className="text-[11px] font-semibold text-[var(--text-muted)] uppercase tracking-wider block">
                Top Projects
              </span>
              <div className="space-y-1.5">
                {highlights.map((h, i) => {
                  const isReelActive = activeReelIndex === i;
                  return (
                    <div
                      key={i}
                      className={`flex items-center justify-between p-2.5 rounded-xl border text-xs transition-all duration-300 ${
                        isReelActive
                          ? "border-amber-500/80 bg-amber-500/15 scale-[1.01] shadow-sm ring-1 ring-amber-400/50"
                          : "border-[var(--border-color)] bg-[var(--surface-color)]"
                      }`}
                    >
                      <div className="flex items-center gap-2.5 truncate pr-2">
                        <span
                          className={`w-1.5 h-1.5 rounded-full shrink-0 transition-colors ${
                            isReelActive ? "bg-amber-500" : "bg-amber-600/50 dark:bg-amber-400/50"
                          }`}
                        />
                        <span className={`font-semibold truncate transition-colors ${isReelActive ? "text-amber-900 dark:text-amber-200" : "text-[var(--text-color)]"}`}>
                          {h.title}
                        </span>
                      </div>
                      <div className="flex items-center gap-2 shrink-0">
                        <span className="text-[11px] text-[var(--text-muted)] hidden sm:inline">
                          {h.app}
                        </span>
                        <span className={`text-xs tabular-nums font-semibold px-2 py-0.5 rounded-md transition-colors ${
                          isReelActive ? "bg-amber-500 text-black" : "text-[var(--text-color)] bg-black/5 dark:bg-white/10"
                        }`}>
                          {formatDuration(h.duration)}
                        </span>
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          )}

          {/* Ceremony Action Bar */}
          <div className="flex flex-wrap items-center justify-between gap-2.5 pt-3 border-t border-[var(--border-color)]">
            <div className="flex flex-wrap items-center gap-2 min-w-0">
              {/* Seal & Inscribe Chapter Button */}
              <button
                onClick={handleSealCeremony}
                disabled={isSealing}
                className={`flex items-center justify-center gap-1.5 px-3.5 py-2 rounded-xl text-xs font-bold transition-all cursor-pointer shadow-md whitespace-nowrap ${
                  isSealed
                    ? "bg-emerald-600 text-white shadow-emerald-500/20"
                    : "bg-gradient-to-r from-amber-500 to-amber-600 hover:from-amber-400 hover:to-amber-500 text-black font-extrabold shadow-amber-500/20"
                }`}
                title={periodType === "week" ? "Save this week's summary to Notes" : "Save today's summary to Notes"}
              >
                {isSealing ? (
                  <div className="w-3.5 h-3.5 border-2 border-black border-t-transparent rounded-full animate-spin" />
                ) : isSealed ? (
                  <Check className="w-3.5 h-3.5 text-white" />
                ) : (
                  <Award className="w-3.5 h-3.5 text-black" />
                )}
                <span>
                  {isSealing 
                    ? "Saving..." 
                    : isSealed 
                      ? "✓ Saved to Notes" 
                      : "Save to Notes"
                  }
                </span>
              </button>

              {/* 1-Click Export Flow Postcard */}
              <button
                onClick={handleExportPostcard}
                disabled={isExportingPostcard}
                className="flex items-center justify-center gap-1.5 px-3 py-2 rounded-xl border border-amber-500/40 bg-amber-500/10 hover:bg-amber-500/20 text-xs font-semibold text-amber-700 dark:text-amber-300 transition-all cursor-pointer shadow-sm whitespace-nowrap"
                title="Generate shareable summary image (copies to clipboard and downloads PNG)"
              >
                {isExportingPostcard ? (
                  <div className="w-3.5 h-3.5 border-2 border-amber-500 border-t-transparent rounded-full animate-spin" />
                ) : postcardCopied ? (
                  <CheckCheck className="w-3.5 h-3.5 text-emerald-500 dark:text-emerald-400" />
                ) : (
                  <Camera className="w-3.5 h-3.5 text-amber-600 dark:text-amber-400" />
                )}
                <span>{isExportingPostcard ? "Generating..." : postcardCopied ? "✓ Image Saved!" : "Share Image"}</span>
              </button>

              <button
                onClick={handleCopy}
                className="flex items-center justify-center gap-1.5 px-3 py-2 rounded-xl border border-[var(--border-color)] bg-[var(--card-bg)] hover:bg-[var(--border-color)] text-xs font-semibold text-[var(--text-color)] transition-all cursor-pointer whitespace-nowrap"
                title="Copy Reflection Postcard to Clipboard"
              >
                {copied ? <CheckCheck className="w-3.5 h-3.5 text-emerald-500" /> : <Copy className="w-3.5 h-3.5 text-violet-500 dark:text-violet-400" />}
                <span>{copied ? 'Copied' : 'Copy'}</span>
              </button>

              {onOpenVaultFile && (
                <button
                  onClick={() => {
                    onClose();
                    onOpenVaultFile();
                  }}
                  className="flex items-center justify-center gap-1.5 px-3 py-2 rounded-xl border border-[var(--border-color)] bg-[var(--card-bg)] hover:bg-[var(--border-color)] text-xs font-semibold text-[var(--text-color)] transition-all cursor-pointer whitespace-nowrap"
                  title="Open in Notes"
                >
                  <BookOpen className="w-3.5 h-3.5 text-violet-500 dark:text-violet-400" />
                  <span className="hidden sm:inline">Notes</span>
                </button>
              )}
            </div>

            <button
              onClick={onClose}
              className="px-4 py-2 rounded-xl bg-violet-600/15 hover:bg-violet-600 text-violet-700 dark:text-violet-200 hover:text-white text-xs font-semibold border border-violet-500/30 transition-all cursor-pointer shrink-0 whitespace-nowrap"
            >
              Done
            </button>
          </div>

        </div>
      </div>
    </div>,
    document.body
  );
};
