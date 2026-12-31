import React, { useState, useMemo, useRef, lazy, Suspense } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Shield, ShieldAlert, Clock, Target, BookOpen, Maximize2, Minimize2,
  Sparkles, ChevronLeft, ChevronRight, Headphones, Moon, Calendar, Pencil, Check
} from "lucide-react";
import { SCurveTimeline, formatCleanTitle, detectProjectContext } from "./SCurveTimeline";
import { sound } from "../utils/sound";
import { logger } from "../utils/logger";
import type { ActivityNode, MemoryNode, SubSessionEvent, DistractionEvent, DailySummary, HourlyMetric, MirrorInsightsData, FocusRun } from "../types";
import { getWeekRange, getLocalDateString } from "../hooks/useActivityData";
import { formatDuration, type ProductivityMetrics } from "../services/analytics";
import { buildMirrorCards } from "../services/mirrorInsights";

const WeeklyView = lazy(() => import("./WeeklyView").then((m) => ({ default: m.WeeklyView })));
const MonthlyView = lazy(() => import("./MonthlyView").then((m) => ({ default: m.MonthlyView })));
const ExportJournalModal = lazy(() => import("./ExportJournalModal").then((m) => ({ default: m.ExportJournalModal })));
const WikiVaultView = lazy(() => import("./WikiVaultView").then((m) => ({ default: m.WikiVaultView })));
const EveningEpilogueModal = lazy(() => import("./EveningEpilogueModal").then((m) => ({ default: m.EveningEpilogueModal })));
const FocusSoundtrackModal = lazy(() => import("./FocusSoundtrackModal").then((m) => ({ default: m.FocusSoundtrackModal })));

const ViewChunkLoader = () => (
  <div className="flex items-center justify-center h-48">
    <div className="w-5 h-5 border-2 border-violet-500 border-t-transparent rounded-full animate-spin" />
  </div>
);

interface TimelinePanelProps {
  // View state
  viewMode: "daily" | "weekly" | "monthly";
  setViewMode: (mode: "daily" | "weekly" | "monthly") => void;
  selectedDate: string;
  onSelectDate?: (dateStr: string) => void;

  // Navigation
  getPeriodLabel: () => string;
  handlePrevPeriod: () => void;
  handleNextPeriod: () => void;
  isNextDisabled: () => boolean;

  // Data
  memoryNodes: MemoryNode[];
  activities: ActivityNode[];
  subSessionEvents: SubSessionEvent[];
  distractionEvents: DistractionEvent[];
  focusRuns?: FocusRun[];
  weeklySummaries: DailySummary[];
  monthlySummaries: DailySummary[];
  heatmapData: HourlyMetric[];
  metrics: ProductivityMetrics;

  // Incognito
  isIncognito: boolean;
  onToggleIncognito: () => void;

  // Focus
  activeIntention: string;
  intentionInput: string;
  setIntentionInput: (v: string) => void;
  handleStartFocus: (overrideIntention?: string) => void | Promise<void>;
  handleStopFocus: () => void;

  // Actions
  onAddJournal: (activity: any) => void;
  onDeleteLog: (id: number) => void;
  onDeleteMemoryNode?: (id: number) => void;
  activeNodeStartTime?: string;
  isZenMode?: boolean;
  onToggleZenMode?: () => void;
  onResumeClick?: () => void;
  isResuming?: boolean;
  isEpilogueOpen?: boolean;
  setIsEpilogueOpen?: (open: boolean) => void;
  isSoundtrackModalOpen?: boolean;
  setIsSoundtrackModalOpen?: (open: boolean) => void;
  isExportOpen?: boolean;
  setIsExportOpen?: (open: boolean) => void;
  mainTab?: "timeline" | "vault";
  setMainTab?: (tab: "timeline" | "vault") => void;
  onOpenDistractionSettings?: () => void;
  mirrorInsights?: MirrorInsightsData | null;
}

export const TimelinePanel: React.FC<TimelinePanelProps> = ({
  viewMode,
  setViewMode,
  selectedDate,
  onSelectDate,
  getPeriodLabel,
  handlePrevPeriod,
  handleNextPeriod,
  isNextDisabled,
  memoryNodes,
  activities,
  subSessionEvents,
  distractionEvents,
  focusRuns = [],
  weeklySummaries,
  monthlySummaries,
  heatmapData,
  metrics,
  isIncognito,
  onToggleIncognito,
  activeIntention,
  intentionInput,
  setIntentionInput,
  handleStartFocus,
  handleStopFocus,
  onAddJournal,
  onDeleteLog,
  onDeleteMemoryNode,
  activeNodeStartTime,
  isZenMode,
  onToggleZenMode,
  onResumeClick,
  isResuming = false,
  isEpilogueOpen: propIsEpilogueOpen,
  setIsEpilogueOpen: propSetIsEpilogueOpen,
  isSoundtrackModalOpen: propIsSoundtrackModalOpen,
  setIsSoundtrackModalOpen: propSetIsSoundtrackModalOpen,
  isExportOpen: propIsExportOpen,
  setIsExportOpen: propSetIsExportOpen,
  mainTab: propMainTab,
  setMainTab: propSetMainTab,
  onOpenDistractionSettings,
  mirrorInsights = null,
}) => {
  const [localIsExportOpen, setLocalIsExportOpen] = useState(false);
  const isExportOpen = propIsExportOpen !== undefined ? propIsExportOpen : localIsExportOpen;
  const setIsExportOpen = propSetIsExportOpen !== undefined ? propSetIsExportOpen : setLocalIsExportOpen;
  const [localMainTab, setLocalMainTab] = useState<"timeline" | "vault">("timeline");
  const mainTab = propMainTab !== undefined ? propMainTab : localMainTab;
  const setMainTab = propSetMainTab !== undefined ? propSetMainTab : setLocalMainTab;
  const [isGeneratingPeriodNote, setIsGeneratingPeriodNote] = useState(false);
  const compileInFlightRef = useRef(false);
  const [initialVaultFile, setInitialVaultFile] = useState<string | undefined>(undefined);
  const [localIsEpilogueOpen, setLocalIsEpilogueOpen] = useState(false);
  const isEpilogueOpen = propIsEpilogueOpen !== undefined ? propIsEpilogueOpen : localIsEpilogueOpen;
  const setIsEpilogueOpen = propSetIsEpilogueOpen !== undefined ? propSetIsEpilogueOpen : setLocalIsEpilogueOpen;
  const [lastSynthesizedMarkdown, setLastSynthesizedMarkdown] = useState<string | undefined>(undefined);
  const [localIsSoundtrackModalOpen, setLocalIsSoundtrackModalOpen] = useState(false);
  const isSoundtrackModalOpen = propIsSoundtrackModalOpen !== undefined ? propIsSoundtrackModalOpen : localIsSoundtrackModalOpen;
  const setIsSoundtrackModalOpen = propSetIsSoundtrackModalOpen !== undefined ? propSetIsSoundtrackModalOpen : setLocalIsSoundtrackModalOpen;
  const [soundtrackTitle, setSoundtrackTitle] = useState<string>(() => {
    if (typeof window !== "undefined") {
      return localStorage.getItem("lifemirror_soundtrack_title") || "Focus Music";
    }
    return "Focus Music";
  });
  const [focusElapsedSecs, setFocusElapsedSecs] = useState(0);
  const [activeRulesCount, setActiveRulesCount] = useState(0);
  const [isEditingGoal, setIsEditingGoal] = useState(false);
  const [editingGoalText, setEditingGoalText] = useState("");
  const milestoneChimedRef = useRef<Set<number>>(new Set());

  React.useEffect(() => {
    if (!activeIntention) {
      setIsEditingGoal(false);
    }
  }, [activeIntention]);

  React.useEffect(() => {
    let mounted = true;
    const loadRuleCount = async () => {
      try {
        const rules = await invoke<Array<{ is_active: boolean }>>("get_distraction_rules_list");
        if (mounted) {
          setActiveRulesCount(rules.filter((r) => r.is_active).length);
        }
      } catch {
        // Vault may be locked during startup; ignore silently
      }
    };
    loadRuleCount();
    const onConfigChanged = () => {
      loadRuleCount();
    };
    window.addEventListener("lifemirror:distraction-config-changed", onConfigChanged);
    return () => {
      mounted = false;
      window.removeEventListener("lifemirror:distraction-config-changed", onConfigChanged);
    };
  }, [activeIntention]);

  React.useEffect(() => {
    if (!isZenMode) {
      setFocusElapsedSecs(0);
      milestoneChimedRef.current.clear();
      return;
    }
    const startedAt = Date.now();
    const timer = setInterval(() => {
      if (document.visibilityState === "hidden") return;
      const secs = Math.floor((Date.now() - startedAt) / 1000);
      setFocusElapsedSecs(secs);
      const mins = Math.floor(secs / 60);
      for (const m of [25, 50, 90]) {
        if (mins >= m && !milestoneChimedRef.current.has(m)) {
          milestoneChimedRef.current.add(m);
          sound.playFocusIgnite();
        }
      }
    }, 1000);
    return () => clearInterval(timer);
  }, [isZenMode]);

  const refreshSynthesisMarkdown = async () => {
    if (!initialVaultFile) return;
    try {
      const vaultContent = await invoke<string>("read_vault_file", { relativePath: initialVaultFile });
      setLastSynthesizedMarkdown(vaultContent);
    } catch {
      logger.warn("TimelinePanel", "refresh_synthesized_note_failed");
    }
  };

  // Synthesize curated project chapters for the Evening Epilogue ceremony
  const epilogueChapters = useMemo(() => {
    if (!activities || activities.length === 0) return [];
    const projectMap = new Map<string, { duration: number; apps: Set<string>; primaryTitle: string }>();

    activities.forEach(act => {
      const proj = detectProjectContext([act], []);
      const cleanTitle = formatCleanTitle(act.window_title, act.app_name, act.domain_tag, act.url);
      const key = proj || act.app_name || "Creative Flow";

      const existing = projectMap.get(key) || {
        duration: 0,
        apps: new Set<string>(),
        primaryTitle: proj ? `${proj} · ${cleanTitle}` : cleanTitle,
      };
      existing.duration += (act.duration || 60);
      if (act.app_name) existing.apps.add(act.app_name);
      projectMap.set(key, existing);
    });

    return Array.from(projectMap.entries())
      .sort((a, b) => b[1].duration - a[1].duration)
      .slice(0, 5)
      .map(([_, val]) => ({
        window_title: val.primaryTitle,
        app_name: Array.from(val.apps).join(", ") || "Active Craft",
        duration: val.duration,
        tools: Array.from(val.apps),
        toolsCount: val.apps.size,
      }));
  }, [activities]);

  const handleGeneratePeriodNote = async () => {
    if (compileInFlightRef.current || isGeneratingPeriodNote) return;
    compileInFlightRef.current = true;
    setIsGeneratingPeriodNote(true);
    try {
      const pType = viewMode === "monthly" ? "month" : viewMode === "weekly" ? "week" : "day";
      const relPath = await invoke<string>("compile_period_note", {
        periodType: pType,
        dateKey: selectedDate,
      });
      setInitialVaultFile(relPath);

      if (pType === "day" || pType === "week") {
        try {
          const vaultContent = await invoke<string>("read_vault_file", { relativePath: relPath });
          setLastSynthesizedMarkdown(vaultContent);
        } catch (readErr) {
          logger.warn("TimelinePanel", "read_synthesized_note_failed");
        }
        setIsEpilogueOpen(true);
      } else {
        setMainTab("vault");
      }
    } catch (err) {
      logger.error("TimelinePanel", "compile_periodic_note_failed");
    } finally {
      compileInFlightRef.current = false;
      setIsGeneratingPeriodNote(false);
    }
  };

  return (
    <div className="timeline-panel-wrapper relative min-h-[350px] sm:min-h-0 sm:h-full bg-[var(--card-bg)] rounded-3xl border border-[var(--border-color)] overflow-hidden flex flex-col">
      {!isZenMode && (
      <div className="p-3 sm:px-5 sm:py-3.5 border-b border-[var(--border-color)] flex flex-wrap items-center justify-between gap-2 sm:gap-3">
        {/* Main Navigation & Temporal Baton */}
        <div className="flex items-center gap-2 flex-wrap min-w-0 max-w-full">
          <div className="flex bg-[var(--bg-color)]/60 dark:bg-zinc-800/40 p-1 rounded-2xl border border-[var(--border-color)] shrink-0">
            <button
              onClick={() => setMainTab("timeline")}
              className={`flex items-center gap-1.5 px-3 py-1.5 text-xs font-semibold rounded-xl transition-all cursor-pointer whitespace-nowrap shrink-0 ${
                mainTab === "timeline"
                  ? "bg-violet-600 text-white shadow-md shadow-violet-500/20"
                  : "text-[var(--text-muted)] hover:text-[var(--text-color)]"
              }`}
            >
              <Clock className="w-3.5 h-3.5 shrink-0" />
              <span>Timeline</span>
            </button>
            <button
              onClick={() => setMainTab("vault")}
              className={`flex items-center gap-1.5 px-3 py-1.5 text-xs font-semibold rounded-xl transition-all cursor-pointer whitespace-nowrap shrink-0 ${
                mainTab === "vault"
                  ? "bg-violet-600 text-white shadow-md shadow-violet-500/20"
                  : "text-[var(--text-muted)] hover:text-[var(--text-color)]"
              }`}
            >
              <BookOpen className="w-3.5 h-3.5 shrink-0" />
              <span className="hidden min-[480px]:inline">Notes</span>
              <span className="min-[480px]:hidden">Notes</span>
            </button>
          </div>

          {mainTab === "timeline" && (
            <div className="flex items-center flex-wrap bg-[var(--bg-color)]/60 dark:bg-zinc-800/40 p-1 rounded-2xl border border-[var(--border-color)] max-w-full gap-1">
              <div className="flex items-center">
                <button
                  onClick={() => setViewMode("daily")}
                  className={`flex items-center gap-1.5 px-2.5 py-1 text-xs font-semibold rounded-xl transition-all cursor-pointer whitespace-nowrap ${
                    viewMode === "daily"
                      ? "bg-violet-600 text-white shadow-xs"
                      : "text-[var(--text-muted)] hover:text-[var(--text-color)]"
                  }`}
                  title="Daily Timeline"
                >
                  <Calendar className="w-3 h-3 shrink-0" />
                  <span>Day</span>
                </button>
                <button
                  onClick={() => setViewMode("weekly")}
                  className={`px-2.5 py-1 text-xs font-semibold rounded-xl transition-all cursor-pointer whitespace-nowrap ${
                    viewMode === "weekly"
                      ? "bg-violet-600 text-white shadow-xs"
                      : "text-[var(--text-muted)] hover:text-[var(--text-color)]"
                  }`}
                  title="Weekly Overview"
                >
                  Week
                </button>
                <button
                  onClick={() => setViewMode("monthly")}
                  className={`px-2.5 py-1 text-xs font-semibold rounded-xl transition-all cursor-pointer whitespace-nowrap ${
                    viewMode === "monthly"
                      ? "bg-violet-600 text-white shadow-xs"
                      : "text-[var(--text-muted)] hover:text-[var(--text-color)]"
                  }`}
                  title="Monthly Overview"
                >
                  Month
                </button>
              </div>

              <div className="h-4 w-px bg-[var(--border-color)] mx-1" />

              <div className="flex items-center gap-1">
                {selectedDate !== getLocalDateString() && onSelectDate && (
                  <button
                    onClick={() => {
                      onSelectDate(getLocalDateString());
                      setViewMode("daily");
                    }}
                    className="px-2 py-0.5 text-[11px] font-semibold rounded-lg bg-violet-600/20 hover:bg-violet-600 text-violet-700 dark:text-violet-300 hover:text-white border border-violet-500/30 transition-all cursor-pointer shadow-xs animate-in fade-in"
                    title="Jump to Today"
                  >
                    Today
                  </button>
                )}

                <button
                  onClick={handlePrevPeriod}
                  className="p-1 rounded-lg hover:bg-zinc-500/10 text-[var(--text-muted)] hover:text-[var(--text-color)] cursor-pointer transition-all"
                  title="Previous period"
                >
                  <ChevronLeft className="w-3.5 h-3.5" />
                </button>
                <span className="text-xs font-bold text-[var(--text-color)] min-w-[95px] sm:min-w-[125px] text-center font-mono whitespace-nowrap select-none px-1">
                  {getPeriodLabel()}
                </span>
                <button
                  onClick={handleNextPeriod}
                  disabled={isNextDisabled()}
                  className="p-1 rounded-lg hover:bg-zinc-500/10 text-[var(--text-muted)] hover:text-[var(--text-color)] cursor-pointer transition-all disabled:opacity-30 disabled:cursor-not-allowed"
                  title="Next period"
                >
                  <ChevronRight className="w-3.5 h-3.5" />
                </button>
              </div>
            </div>
          )}
        </div>

        {/* Primary Actions: Review & Focus */}
        {mainTab === "timeline" && (
          <div className="flex items-center gap-2 shrink-0">
            <button
              onClick={handleGeneratePeriodNote}
              disabled={isGeneratingPeriodNote}
              className={`flex items-center gap-1.5 px-3.5 py-1.5 rounded-xl border font-semibold text-xs transition-all cursor-pointer disabled:opacity-50 whitespace-nowrap shadow-xs ${
                viewMode === "daily"
                  ? "border-amber-500/30 bg-amber-500/10 hover:bg-amber-500/20 text-amber-700 dark:text-amber-300 hover:text-amber-800 dark:hover:text-amber-200 shadow-amber-500/10"
                  : "border-violet-300 dark:border-violet-500/30 bg-violet-100 hover:bg-violet-200 dark:bg-violet-600/20 dark:hover:bg-violet-600 text-violet-800 dark:text-violet-200 hover:text-violet-950 dark:hover:text-white shadow-violet-500/10"
              }`}
              title={
                viewMode === "daily"
                  ? "Review today's highlights and save a summary"
                  : `Generate ${viewMode === "weekly" ? "Weekly" : "Monthly"} Review`
              }
            >
              {isGeneratingPeriodNote ? (
                <div
                  className={`w-3.5 h-3.5 border-2 ${
                    viewMode === "daily" ? "border-amber-500 dark:border-amber-400" : "border-violet-700 dark:border-violet-400"
                  } border-t-transparent rounded-full animate-spin shrink-0`}
                />
              ) : viewMode === "daily" ? (
                <Moon className="w-3.5 h-3.5 text-amber-600 dark:text-amber-400 shrink-0" />
              ) : (
                <Sparkles className="w-3.5 h-3.5 text-violet-700 dark:text-violet-400 shrink-0" />
              )}
              <span className="whitespace-nowrap font-medium">
                {isGeneratingPeriodNote
                  ? "Preparing..."
                  : viewMode === "monthly"
                  ? "Monthly Review"
                  : viewMode === "weekly"
                  ? "Weekly Review"
                  : "Review"}
              </span>
            </button>

            {onToggleZenMode && (
              <button
                onClick={() => {
                  sound.playTactileTick();
                  onToggleZenMode();
                }}
                className="flex items-center gap-1.5 px-3 py-1.5 rounded-xl border transition-all text-xs font-semibold cursor-pointer whitespace-nowrap bg-[var(--bg-color)]/60 dark:bg-zinc-800/40 border-[var(--border-color)] text-[var(--text-muted)] hover:text-[var(--text-color)]"
                title="Focus Mode (⌘D)"
              >
                <Maximize2 className="w-3.5 h-3.5" />
                <span className="hidden md:inline whitespace-nowrap">Focus</span>
              </button>
            )}
          </div>
        )}
      </div>
      )}

      {isZenMode ? (
        <div className="flex-1 flex flex-col items-center justify-between p-6 sm:p-10 text-center relative overflow-y-auto">
          {/* Quiet Top Bar */}
          <div className="w-full max-w-2xl flex items-center justify-between text-xs text-[var(--text-muted)]">
            <span className="font-mono tracking-wider uppercase">Focus Mode · ⌘D</span>
            {onToggleZenMode && (
              <button
                type="button"
                onClick={() => {
                  sound.playTactileTick();
                  onToggleZenMode();
                }}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl border border-[var(--border-color)] hover:border-violet-500/40 text-xs font-semibold text-[var(--text-muted)] hover:text-[var(--text-color)] transition-colors cursor-pointer"
                title="Exit Focus Mode (Esc)"
              >
                <Minimize2 className="w-3.5 h-3.5" />
                <span>Exit (Esc)</span>
              </button>
            )}
          </div>

          {/* Center Breathing Focus Ring & Intention */}
          <div className="my-auto py-8 flex flex-col items-center space-y-6 max-w-lg w-full">
            <div className="space-y-2 w-full">
              <div className="inline-flex items-center gap-2 text-xs font-semibold uppercase tracking-wider text-emerald-500">
                <span className="w-2 h-2 rounded-full bg-emerald-400 animate-pulse" />
                <span>Focus Session</span>
              </div>
              {activeIntention ? (
                isEditingGoal ? (
                  <form
                    onSubmit={async (e) => {
                      e.preventDefault();
                      const trimmed = editingGoalText.trim();
                      if (trimmed) {
                        sound.playIgniteFocus();
                        await handleStartFocus(trimmed);
                      } else {
                        sound.playClearFocus();
                        await handleStopFocus();
                      }
                      setIsEditingGoal(false);
                    }}
                    className="flex items-center gap-2 max-w-md mx-auto bg-[var(--bg-color)]/60 border border-violet-500/50 rounded-2xl px-3.5 py-2"
                  >
                    <Target className="w-4 h-4 text-violet-500 shrink-0" />
                    <input
                      type="text"
                      autoFocus
                      value={editingGoalText}
                      onChange={(e) => setEditingGoalText(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === "Escape") {
                          setIsEditingGoal(false);
                        } else if (e.key === "Enter" && (e.nativeEvent.isComposing || e.keyCode === 229)) {
                          e.preventDefault();
                        }
                      }}
                      placeholder="What are you focusing on?"
                      className="flex-1 bg-transparent border-none text-sm text-[var(--text-color)] focus:outline-none placeholder:text-[var(--text-muted)]/60 min-w-0"
                    />
                    <button
                      type="button"
                      onClick={() => setIsEditingGoal(false)}
                      className="px-2 py-1 rounded-lg text-xs font-medium text-[var(--text-muted)] hover:text-[var(--text-color)] cursor-pointer shrink-0"
                    >
                      Cancel
                    </button>
                    <button
                      type="submit"
                      className="px-2.5 py-1 rounded-lg bg-violet-600 text-white text-xs font-semibold cursor-pointer shrink-0"
                    >
                      Save
                    </button>
                  </form>
                ) : (
                  <div className="space-y-3">
                    <h2 className="text-2xl sm:text-3xl font-bold tracking-tight text-[var(--text-color)]">
                      {activeIntention}
                    </h2>
                    <div className="flex items-center justify-center gap-2">
                      <button
                        type="button"
                        onClick={() => {
                          sound.playClick();
                          setEditingGoalText(activeIntention);
                          setIsEditingGoal(true);
                        }}
                        className="inline-flex items-center gap-1.5 px-3 py-1 rounded-xl border border-[var(--border-color)] hover:border-violet-500/40 text-xs font-medium text-[var(--text-muted)] hover:text-[var(--text-color)] transition-colors cursor-pointer"
                        title="Edit focus note"
                      >
                        <Pencil className="w-3.5 h-3.5" />
                        <span>Edit</span>
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          sound.playClearFocus();
                          handleStopFocus();
                        }}
                        className="inline-flex items-center gap-1.5 px-3 py-1 rounded-xl bg-emerald-500/15 hover:bg-emerald-500/25 border border-emerald-500/30 text-xs font-semibold text-emerald-600 dark:text-emerald-300 transition-colors cursor-pointer"
                        title="Mark focus note as done"
                      >
                        <Check className="w-3.5 h-3.5" />
                        <span>Mark Done</span>
                      </button>
                    </div>
                  </div>
                )
              ) : (
                <div className="flex items-center gap-2 max-w-sm mx-auto bg-[var(--bg-color)]/60 border border-[var(--border-color)] rounded-2xl px-3.5 py-2 focus-within:border-violet-500/50">
                  <Target className="w-4 h-4 text-violet-500 shrink-0" />
                  <input
                    type="text"
                    value={intentionInput}
                    onChange={(e) => setIntentionInput(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" && intentionInput.trim()) {
                        sound.playIgniteFocus();
                        handleStartFocus();
                      }
                    }}
                    placeholder="What are you focusing on?"
                    className="flex-1 bg-transparent border-none text-sm text-[var(--text-color)] focus:outline-none placeholder:text-[var(--text-muted)]/60"
                  />
                  {intentionInput.trim() && (
                    <button
                      type="button"
                      onClick={() => {
                        sound.playIgniteFocus();
                        handleStartFocus();
                      }}
                      className="px-2.5 py-1 rounded-lg bg-violet-600 text-white text-xs font-semibold cursor-pointer"
                    >
                      Set
                    </button>
                  )}
                </div>
              )}
            </div>

            {/* Breathing SVG Progress Ring (90m Horizon) */}
            {(() => {
              const ringRadius = 74;
              const ringCirc = 2 * Math.PI * ringRadius;
              const progress = Math.min(1, focusElapsedSecs / 5400);
              const dashOffset = ringCirc * (1 - progress);
              const mins = Math.floor(focusElapsedSecs / 60);
              const nextMilestone = mins < 25 ? 25 : mins < 50 ? 50 : 90;
              return (
                <div className="relative flex items-center justify-center">
                  <svg width="184" height="184" viewBox="0 0 184 184" className="drop-shadow-sm">
                    <circle
                      cx="92"
                      cy="92"
                      r={ringRadius}
                      fill="none"
                      stroke="var(--border-color)"
                      strokeWidth="5"
                    />
                    <circle
                      cx="92"
                      cy="92"
                      r={ringRadius}
                      fill="none"
                      stroke="#8b5cf6"
                      strokeWidth="6"
                      strokeLinecap="round"
                      strokeDasharray={ringCirc}
                      strokeDashoffset={dashOffset}
                      transform="rotate(-90 92 92)"
                      className="transition-all duration-700"
                    />
                  </svg>
                  <div className="absolute inset-0 flex flex-col items-center justify-center">
                    <span className="text-3xl font-bold font-mono tabular-nums text-[var(--text-color)]">
                      {formatDuration(focusElapsedSecs)}
                    </span>
                    <span className="text-xs text-[var(--text-muted)] mt-1">
                      {mins >= 90 ? "90m goal reached" : `Next chime at ${nextMilestone}m`}
                    </span>
                  </div>
                </div>
              );
            })()}

            {/* Milestone Strip */}
            <div className="flex items-center gap-5 text-xs font-mono">
              {[25, 50, 90].map((m) => {
                const reached = Math.floor(focusElapsedSecs / 60) >= m;
                return (
                  <span
                    key={m}
                    className={reached ? "text-emerald-500 font-bold" : "text-[var(--text-muted)]"}
                  >
                    {reached ? "●" : "○"} {m}m
                  </span>
                );
              })}
            </div>

            {/* Quiet Instrument Controls */}
            <div className="flex flex-wrap items-center justify-center gap-2.5 pt-2">
              <button
                type="button"
                onClick={() => {
                  sound.playClick();
                  setIsSoundtrackModalOpen(true);
                }}
                className="flex items-center gap-2 px-3.5 py-2 rounded-xl bg-[var(--bg-color)]/60 hover:bg-violet-500/10 border border-[var(--border-color)] hover:border-violet-500/30 text-xs font-semibold text-[var(--text-color)] transition-all cursor-pointer"
              >
                <Headphones className="w-3.5 h-3.5 text-violet-500" />
                <span>{soundtrackTitle}</span>
              </button>

              {onResumeClick && (
                <button
                  type="button"
                  onClick={() => {
                    sound.playTactileTick();
                    onResumeClick();
                  }}
                  disabled={isResuming}
                  className="flex items-center gap-2 px-3.5 py-2 rounded-xl bg-[var(--bg-color)]/60 hover:bg-violet-500/10 border border-[var(--border-color)] hover:border-violet-500/30 text-xs font-semibold text-[var(--text-color)] transition-all cursor-pointer disabled:opacity-50"
                >
                  <Sparkles className="w-3.5 h-3.5 text-violet-500" />
                  <span>{isResuming ? "Loading summary..." : "Resume Last Task"}</span>
                </button>
              )}
            </div>
          </div>

          <p className="text-xs text-[var(--text-muted)]">
            {metrics.totalActiveTime > 0 ? `${formatDuration(metrics.buildSecs)} focused today` : "Focus mode is active"}
          </p>
        </div>
      ) : mainTab === "vault" ? (
        <div className="flex-1 overflow-hidden">
          <Suspense fallback={<ViewChunkLoader />}>
            <WikiVaultView
              initialRelativePath={initialVaultFile}
            />
          </Suspense>
        </div>
      ) : (
        <>
          {/* Sticky / Pinned Daily Focus Note Bar */}
          {viewMode === "daily" && selectedDate === getLocalDateString() && !isIncognito && (
            <div className="px-5 sm:px-7 py-3 border-b border-[var(--border-color)]/60 bg-[var(--card-bg)] shrink-0 z-20">
              {activeIntention ? (
                isEditingGoal ? (
                  <form
                    onSubmit={async (e) => {
                      e.preventDefault();
                      const trimmed = editingGoalText.trim();
                      if (trimmed) {
                        sound.playIgniteFocus();
                        await handleStartFocus(trimmed);
                      } else {
                        sound.playClearFocus();
                        await handleStopFocus();
                      }
                      setIsEditingGoal(false);
                    }}
                    className="flex items-center gap-2 border-b border-violet-500/40 pb-1"
                  >
                    <label htmlFor="edit-daily-intention-input" className="sr-only">
                      Edit today&apos;s goal
                    </label>
                    <input
                      id="edit-daily-intention-input"
                      type="text"
                      autoFocus
                      value={editingGoalText}
                      onChange={(e) => setEditingGoalText(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === "Escape") {
                          setIsEditingGoal(false);
                        } else if (e.key === "Enter" && (e.nativeEvent.isComposing || e.keyCode === 229)) {
                          e.preventDefault();
                        }
                      }}
                      placeholder="What matters today?"
                      className="flex-1 bg-transparent border-none text-base sm:text-lg font-semibold tracking-tight text-[var(--text-color)] focus:outline-none placeholder:text-[var(--text-muted)]/55 min-w-0"
                    />
                    <button
                      type="button"
                      onClick={() => setIsEditingGoal(false)}
                      className="px-2 py-1 text-xs font-medium text-[var(--text-muted)] hover:text-[var(--text-color)] rounded-lg transition-colors cursor-pointer shrink-0"
                    >
                      Cancel
                    </button>
                    <button
                      type="submit"
                      className="px-2.5 py-1 text-xs font-semibold text-violet-600 dark:text-violet-400 hover:bg-violet-500/10 rounded-lg transition-colors cursor-pointer shrink-0"
                    >
                      Save ↵
                    </button>
                  </form>
                ) : (
                <div className="group flex items-baseline justify-between gap-3">
                  <div className="flex items-center gap-2.5 min-w-0">
                    <span className="w-2 h-2 rounded-full bg-violet-500 shrink-0 shadow-[0_0_8px_rgba(139,92,246,0.65)]" />
                    <h2
                      className="text-base sm:text-lg font-semibold tracking-tight text-[var(--text-color)] truncate"
                      title={activeIntention}
                    >
                      {activeIntention}
                    </h2>
                  </div>
                  <div className="flex items-center gap-1.5 shrink-0">
                    {activeRulesCount > 0 && onOpenDistractionSettings && (
                      <button
                        type="button"
                        onClick={() => {
                          sound.playClick();
                          onOpenDistractionSettings();
                        }}
                        className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[11px] font-medium text-emerald-600 dark:text-emerald-400 bg-emerald-500/10 hover:bg-emerald-500/20 border border-emerald-500/25 transition-colors cursor-pointer"
                        title={`Distraction Blocker active (${activeRulesCount} ${activeRulesCount === 1 ? "rule" : "rules"}) — click to configure`}
                      >
                        <Shield className="w-3 h-3" />
                        <span>Guarded</span>
                      </button>
                    )}
                    <div className="flex items-center gap-1.5">
                      <button
                        id="edit-daily-goal-btn"
                        type="button"
                        onClick={() => {
                          sound.playClick();
                          setEditingGoalText(activeIntention);
                          setIsEditingGoal(true);
                        }}
                        className="p-1.5 rounded-lg hover:bg-violet-500/10 text-[var(--text-muted)] hover:text-[var(--text-color)] transition-colors cursor-pointer"
                        title="Edit focus note"
                        aria-label="Edit focus note"
                      >
                        <Pencil className="w-3.5 h-3.5" />
                      </button>
                      <button
                        id="mark-focus-done-btn"
                        type="button"
                        onClick={() => {
                          sound.playClearFocus();
                          handleStopFocus();
                        }}
                        className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg text-xs font-semibold bg-emerald-500/12 text-emerald-700 dark:text-emerald-300 border border-emerald-500/25 hover:bg-emerald-500/20 transition-colors cursor-pointer"
                        title="Mark focus note as done"
                      >
                        <Check className="w-3.5 h-3.5" />
                        <span>Mark Done</span>
                      </button>
                    </div>
                  </div>
                </div>
                )
              ) : (
                <form
                  onSubmit={(e) => {
                    e.preventDefault();
                    if (!intentionInput.trim()) return;
                    sound.playIgniteFocus();
                    handleStartFocus();
                  }}
                  className="flex items-center gap-2 border-b border-transparent focus-within:border-violet-500/40 transition-colors pb-0.5"
                >
                  <label htmlFor="daily-intention-input" className="sr-only">
                    What matters today?
                  </label>
                  <input
                    id="daily-intention-input"
                    type="text"
                    value={intentionInput}
                    onChange={(e) => setIntentionInput(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" && (e.nativeEvent.isComposing || e.keyCode === 229)) {
                        e.preventDefault();
                      }
                    }}
                    placeholder="What matters today?"
                    className="flex-1 bg-transparent border-none text-base sm:text-lg font-medium tracking-tight text-[var(--text-color)] focus:outline-none placeholder:text-[var(--text-muted)]/55 min-w-0"
                  />
                  {intentionInput.trim() && (
                    <button
                      type="submit"
                      className="px-2.5 py-1 text-xs font-semibold text-violet-600 dark:text-violet-400 hover:bg-violet-500/10 rounded-lg transition-colors cursor-pointer shrink-0"
                    >
                      Set ↵
                    </button>
                  )}
                </form>
              )}
            </div>
          )}

        <div className="flex-1 overflow-y-auto relative custom-scrollbar">
          {/* Visual Lock overlay for Incognito Mode */}
          {isIncognito && (
            <div className="absolute inset-0 bg-[var(--bg-color)]/90 backdrop-blur-md z-30 flex flex-col items-center justify-center p-8 text-center animate-in fade-in duration-300">
              <ShieldAlert className="w-16 h-16 text-amber-500/90 mb-4 animate-bounce" />
              <h3 className="text-xl font-bold text-[var(--text-color)]">Incognito Mode is On</h3>
              <p className="text-sm text-[var(--text-muted)] mt-2 max-w-sm">
                Nothing is being recorded right now. Turn off Incognito to resume your timeline.
              </p>
              <button
                onClick={onToggleIncognito}
                className="mt-6 px-5 py-2.5 rounded-xl bg-amber-600 hover:bg-amber-500 font-semibold text-sm transition-all shadow-lg shadow-amber-500/20 cursor-pointer text-white"
              >
                Turn Off Incognito
              </button>
            </div>
          )}

          {viewMode === "daily" ? (
            <>
              <SCurveTimeline 
                memoryNodes={memoryNodes}
                activities={[...activities].reverse()} 
                subSessionEvents={subSessionEvents}
                distractionEvents={distractionEvents}
                focusRuns={focusRuns}
                activeIntention={activeIntention}
                onAddJournal={onAddJournal} 
                onDeleteLog={onDeleteLog}
                onDeleteMemoryNode={onDeleteMemoryNode}
                activeNodeStartTime={activeNodeStartTime}
                isGrouped={true}
                timelinePerspective="story"
                onResumeClick={onResumeClick}
                isResuming={isResuming}
              />

              {/* Inline River Mouth: Quiet End-of-Day Trigger */}
              {selectedDate === getLocalDateString() && !isIncognito && !isZenMode && (
                <div className="px-4 sm:px-6 pb-8 pt-2 flex justify-center">
                  <button
                    type="button"
                    onClick={handleGeneratePeriodNote}
                    disabled={isGeneratingPeriodNote}
                    className="group inline-flex items-center gap-2 text-xs font-medium text-[var(--text-muted)] hover:text-[var(--text-color)] transition-colors cursor-pointer disabled:opacity-50"
                  >
                    <Moon className="w-3.5 h-3.5 text-amber-500/80 group-hover:text-amber-500 transition-colors" />
                    <span>{isGeneratingPeriodNote ? "Preparing today's review..." : "Close the day →"}</span>
                  </button>
                </div>
              )}
            </>
          ) : viewMode === "weekly" ? (
            <div className="p-6">
              <Suspense fallback={<ViewChunkLoader />}>
                <WeeklyView
                  startDate={getWeekRange(selectedDate).start}
                  endDate={getWeekRange(selectedDate).end}
                  summaryData={weeklySummaries}
                  heatmapData={heatmapData}
                  onSelectDate={(dateStr) => {
                    if (onSelectDate) onSelectDate(dateStr);
                    setViewMode("daily");
                  }}
                />
              </Suspense>
            </div>
          ) : (
            <div className="p-6">
              <Suspense fallback={<ViewChunkLoader />}>
                <MonthlyView
                  yearMonth={selectedDate.substring(0, 7)}
                  summaryData={monthlySummaries}
                  onSelectDate={(dateStr) => {
                    if (onSelectDate) onSelectDate(dateStr);
                    setViewMode("daily");
                  }}
                />
              </Suspense>
            </div>
          )}
        </div>
        </>
      )}
      
      {/* Export Modal */}
      {isExportOpen && (
        <Suspense fallback={null}>
          <ExportJournalModal
            date={selectedDate}
            activities={activities}
            metrics={metrics}
            weeklySummaries={weeklySummaries}
            monthlySummaries={monthlySummaries}
            viewMode={viewMode}
            onClose={() => setIsExportOpen(false)}
          />
        </Suspense>
      )}

      {/* Evening Epilogue / Weekly Tapestry Postcard Modal */}
      {isEpilogueOpen && (
        <Suspense fallback={null}>
          <EveningEpilogueModal
            isOpen={isEpilogueOpen}
            periodType={viewMode === "weekly" ? "week" : viewMode === "monthly" ? "month" : "day"}
            dateStr={selectedDate}
            activitiesCount={activities.length}
            episodesCount={epilogueChapters.length > 0 ? epilogueChapters.length : (subSessionEvents.length > 0 ? subSessionEvents.length : activities.length)}
            totalFocusSeconds={metrics.totalActiveTime || 0}
            deepFocusSeconds={metrics.deepWorkTime || 0}
            synthesisMarkdown={lastSynthesizedMarkdown}
            episodes={epilogueChapters}
            activeIntention={activeIntention}
            intentAlignmentPct={metrics.intentAlignmentPct}
            tomorrowShift={buildMirrorCards(mirrorInsights, metrics, activeIntention)[0]?.tomorrowShift}
            onReflectionSaved={refreshSynthesisMarkdown}
            onClose={() => setIsEpilogueOpen(false)}
            onOpenVaultFile={() => {
              setIsEpilogueOpen(false);
              setMainTab("vault");
            }}
          />
        </Suspense>
      )}

      {/* Focus Soundtrack Companion Modal */}
      {isSoundtrackModalOpen && (
        <Suspense fallback={null}>
          <FocusSoundtrackModal
            isOpen={isSoundtrackModalOpen}
            onClose={() => setIsSoundtrackModalOpen(false)}
            onSelectSoundtrackTitle={(title) => setSoundtrackTitle(title)}
          />
        </Suspense>
      )}
    </div>
  );
};
