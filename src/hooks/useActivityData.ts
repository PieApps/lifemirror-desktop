import { useState, useEffect, useRef, useCallback } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { ActivityNode, MemoryNode, SubSessionEvent, DistractionEvent, DailySummary, HourlyMetric, ChatMessage, MirrorInsightsData, FocusRun } from "../types";
import { parseLocalDate } from "../utils/formatDuration";
import { logger } from "../utils/logger";
import { isVaultBusyError, isVaultBusyOrLockedError, isVaultLockedError, notifyVaultLocked } from "../utils/vaultErrors";

// ─── Date Helpers ───────────────────────────────────────────

export const getLocalDateString = (d: Date = new Date()) => {
  const offset = d.getTimezoneOffset();
  const local = new Date(d.getTime() - offset * 60 * 1000);
  return local.toISOString().split("T")[0];
};

export const getWeekRange = (dateStr: string) => {
  // Use parseLocalDate to avoid UTC midnight shift in UTC+ timezones.
  // new Date("YYYY-MM-DD") is UTC midnight — in IST (+05:30) that's the
  // previous calendar day locally, giving the wrong getDay() result.
  const d = parseLocalDate(dateStr);
  const day = d.getDay(); // 0 = Sun, 1 = Mon ...
  const sunday = new Date(d);
  sunday.setDate(d.getDate() - day);
  const saturday = new Date(sunday);
  saturday.setDate(sunday.getDate() + 6);
  // Build YYYY-MM-DD from local getters to stay in local time.
  const fmt = (dt: Date) =>
    `${dt.getFullYear()}-${String(dt.getMonth() + 1).padStart(2, "0")}-${String(dt.getDate()).padStart(2, "0")}`;
  return { start: fmt(sunday), end: fmt(saturday) };
};

export const getMonthRange = (dateStr: string) => {
  const parts = dateStr.split("-");
  const year = parts[0];
  const month = parts[1];
  const y = parseInt(year, 10);
  const m = parseInt(month, 10);
  const lastDay = new Date(y, m, 0).getDate();
  return {
    start: `${year}-${month}-01`,
    end: `${year}-${month}-${String(lastDay).padStart(2, "0")}`,
  };
};

// ─── Referential Equality Helpers (Prevents unnecessary virtual DOM re-renders) ───

function areActivitiesEqual(a: ActivityNode[], b: ActivityNode[]): boolean {
  if (a === b) return true;
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    const itemA = a[i];
    const itemB = b[i];
    if (
      itemA.id !== itemB.id ||
      itemA.start_time !== itemB.start_time ||
      itemA.window_title !== itemB.window_title ||
      itemA.app_name !== itemB.app_name ||
      itemA.notes !== itemB.notes
    ) {
      return false;
    }
    // For completed historical logs (id !== null), verify duration stability.
    // In-progress active tasks (id === null) tick smoothly on the client via LiveTimer,
    // avoiding expensive full-timeline virtual DOM re-renders every polling interval.
    if (itemA.id !== null && itemB.id !== null && itemA.duration !== itemB.duration) {
      return false;
    }
  }
  return true;
}

function areMemoryNodesEqual(a: MemoryNode[], b: MemoryNode[]): boolean {
  if (a === b) return true;
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    const nodeA = a[i];
    const nodeB = b[i];
    if (
      nodeA.id !== nodeB.id ||
      nodeA.status !== nodeB.status ||
      nodeA.summary !== nodeB.summary ||
      nodeA.title !== nodeB.title
    ) {
      return false;
    }
  }
  return true;
}

function areEntitiesEqual<T extends { id?: number | null }>(a: T[], b: T[]): boolean {
  if (a === b) return true;
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    if (a[i].id !== b[i].id) return false;
  }
  return true;
}

// ─── Hook ───────────────────────────────────────────────────

interface UseActivityDataOptions {
  trackingActive: boolean;
  isIncognito: boolean;
  setIsIncognito: (v: boolean) => void;
}

export function useActivityData({ trackingActive, isIncognito, setIsIncognito }: UseActivityDataOptions) {
  const [memoryNodes, setMemoryNodes] = useState<MemoryNode[]>([]);
  const [activities, setActivities] = useState<ActivityNode[]>([]);
  const [subSessionEvents, setSubSessionEvents] = useState<SubSessionEvent[]>([]);
  const [distractionEvents, setDistractionEvents] = useState<DistractionEvent[]>([]);
  const [focusRuns, setFocusRuns] = useState<FocusRun[]>([]);
  const [activeActivity, setActiveActivity] = useState<ActivityNode | null>(null);

  // View state
  const [viewMode, setViewMode] = useState<"daily" | "weekly" | "monthly">("daily");
  const [selectedDate, setSelectedDate] = useState(() => getLocalDateString());
  const [weeklySummaries, setWeeklySummaries] = useState<DailySummary[]>([]);
  const [monthlySummaries, setMonthlySummaries] = useState<DailySummary[]>([]);
  const [heatmapData, setHeatmapData] = useState<HourlyMetric[]>([]);
  const [mirrorInsights, setMirrorInsights] = useState<MirrorInsightsData | null>(null);

  // Chat messages (stored here because they are date-scoped data)
  const [chatMessages, setChatMessages] = useState<ChatMessage[]>([]);

  // Journal selection
  const [selectedActivity, setSelectedActivity] = useState<any | null>(null);
  const loadSeqRef = useRef(0);
  const busyRetryTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  // ─── Navigation ────────────────────────────────────────

  const getPeriodLabel = () => {
    // parseLocalDate avoids UTC midnight shift so labels show the correct local date.
    const d = parseLocalDate(selectedDate);
    if (viewMode === "daily") {
      return d.toLocaleDateString([], { weekday: 'short', month: 'short', day: 'numeric', year: 'numeric' });
    } else if (viewMode === "weekly") {
      const range = getWeekRange(selectedDate);
      const startD = parseLocalDate(range.start);
      const endD = parseLocalDate(range.end);
      return `${startD.toLocaleDateString([], { month: 'short', day: 'numeric' })} - ${endD.toLocaleDateString([], { month: 'short', day: 'numeric', year: 'numeric' })}`;
    } else {
      return d.toLocaleDateString([], { month: 'long', year: 'numeric' });
    }
  };

  const handlePrevPeriod = () => {
    const d = parseLocalDate(selectedDate);
    if (viewMode === "daily") {
      d.setDate(d.getDate() - 1);
    } else if (viewMode === "weekly") {
      d.setDate(d.getDate() - 7);
    } else {
      d.setMonth(d.getMonth() - 1);
    }
    setSelectedDate(getLocalDateString(d));
  };

  const handleNextPeriod = () => {
    const d = parseLocalDate(selectedDate);
    const today = new Date();
    if (viewMode === "daily") {
      d.setDate(d.getDate() + 1);
    } else if (viewMode === "weekly") {
      d.setDate(d.getDate() + 7);
    } else {
      d.setMonth(d.getMonth() + 1);
    }
    if (d > today) {
      setSelectedDate(getLocalDateString(today));
    } else {
      setSelectedDate(getLocalDateString(d));
    }
  };

  const isNextDisabled = () => {
    const today = getLocalDateString();
    if (viewMode === "daily") {
      return selectedDate >= today;
    } else if (viewMode === "weekly") {
      const currentWeek = getWeekRange(today);
      const selectedWeek = getWeekRange(selectedDate);
      return selectedWeek.start >= currentWeek.start;
    } else {
      const [tYear, tMonth] = today.split("-");
      const [sYear, sMonth] = selectedDate.split("-");
      return sYear > tYear || (sYear === tYear && sMonth >= tMonth);
    }
  };

  // ─── Data Loading ──────────────────────────────────────

  const loadData = async () => {
    const seq = ++loadSeqRef.current;
    if (busyRetryTimerRef.current) {
      clearTimeout(busyRetryTimerRef.current);
      busyRetryTimerRef.current = null;
    }
    const scheduleBusyRetry = () => {
      if (busyRetryTimerRef.current || document.visibilityState === "hidden") return;
      busyRetryTimerRef.current = setTimeout(() => {
        busyRetryTimerRef.current = null;
        if (document.visibilityState !== "hidden") {
          loadData();
        }
      }, 1000);
    };
    const handleLockSignal = (err: unknown): boolean => {
      if (isVaultLockedError(err)) {
        clearCache();
        notifyVaultLocked();
        return true;
      }
      return false;
    };

    try {
      const todayStr = getLocalDateString();
      const currentActive = await invoke<ActivityNode | null>("get_current_activity");
      if (seq !== loadSeqRef.current) return;

      if (viewMode === "daily") {
        const dbActivities = await invoke<ActivityNode[]>("get_daily_activities", { date: selectedDate });
        const dbMemoryNodes = await invoke<MemoryNode[]>("get_memory_nodes_for_day", { date: selectedDate });
        if (seq !== loadSeqRef.current) return;
        let mergedActivities = [...dbActivities];
        
        const isToday = selectedDate === todayStr;
        if (isToday && currentActive && trackingActive && !isIncognito) {
          const isAlreadyLogged = dbActivities.some(node => node.start_time === currentActive.start_time);
          if (!isAlreadyLogged) {
            mergedActivities = [currentActive, ...dbActivities];
            setActiveActivity(currentActive);
          } else {
            setActiveActivity(null);
          }
        } else {
          setActiveActivity(null);
        }
        
        setActivities(prev => areActivitiesEqual(prev, mergedActivities) ? prev : mergedActivities);
        setMemoryNodes(prev => areMemoryNodesEqual(prev, dbMemoryNodes) ? prev : dbMemoryNodes);
        try {
          const events = await invoke<SubSessionEvent[]>("get_sub_session_events_for_day", { date: selectedDate });
          if (seq !== loadSeqRef.current) return;
          setSubSessionEvents(prev => areEntitiesEqual(prev, events) ? prev : events);
        } catch (err) {
          if (handleLockSignal(err)) return;
          if (isVaultBusyError(err)) {
            scheduleBusyRetry();
            return;
          }
          if (!isVaultBusyOrLockedError(err)) {
            logger.error("useActivityData", "load_sub_session_events_failed");
          }
        }
        
        try {
          const dEvents = await invoke<DistractionEvent[]>("get_distraction_events_for_day", { date: selectedDate });
          if (seq !== loadSeqRef.current) return;
          setDistractionEvents(prev => areEntitiesEqual(prev, dEvents) ? prev : dEvents);
        } catch (err) {
          if (handleLockSignal(err)) return;
          if (isVaultBusyError(err)) {
            scheduleBusyRetry();
            return;
          }
          if (!isVaultBusyOrLockedError(err)) {
            logger.error("useActivityData", "load_distraction_events_failed");
          }
        }

        try {
          const runs = await invoke<FocusRun[]>("get_focus_runs_for_day", { date: selectedDate });
          if (seq !== loadSeqRef.current) return;
          setFocusRuns(prev => {
            if (
              prev.length === runs.length &&
              prev.every((r, idx) =>
                r.id === runs[idx].id &&
                r.status === runs[idx].status &&
                r.ended_at === runs[idx].ended_at &&
                r.intention === runs[idx].intention
              )
            ) {
              return prev;
            }
            return runs;
          });
        } catch (err) {
          if (handleLockSignal(err)) return;
          if (isVaultBusyError(err)) {
            scheduleBusyRetry();
            return;
          }
          if (!isVaultBusyOrLockedError(err)) {
            logger.error("useActivityData", "load_focus_runs_failed");
          }
        }

        // Preload current week + yesterday summaries so Morning Prelude & WeeklyView have immediate data
        try {
          const weekRange = getWeekRange(selectedDate);
          const yest = new Date();
          yest.setDate(yest.getDate() - 1);
          const yestStr = getLocalDateString(yest);
          const summaryStart = yestStr < weekRange.start ? yestStr : weekRange.start;
          const summaries = await invoke<DailySummary[]>("get_weekly_summary", { startDate: summaryStart, endDate: weekRange.end });
          if (seq !== loadSeqRef.current) return;
          setWeeklySummaries(summaries);
        } catch (err) {
          if (handleLockSignal(err)) return;
          if (isVaultBusyError(err)) {
            scheduleBusyRetry();
            return;
          }
          if (!isVaultBusyOrLockedError(err)) {
            logger.error("useActivityData", "preload_weekly_summaries_failed");
          }
        }

        try {
          const insights = await invoke<MirrorInsightsData>("get_mirror_insights", { days: 14 });
          if (seq !== loadSeqRef.current) return;
          setMirrorInsights(insights);
        } catch (err) {
          if (handleLockSignal(err)) return;
          if (isVaultBusyError(err)) {
            scheduleBusyRetry();
            return;
          }
          // Non-fatal if backend insights aren't ready yet
        }
      } else if (viewMode === "weekly") {
        const range = getWeekRange(selectedDate);
        const summaries = await invoke<DailySummary[]>("get_weekly_summary", { startDate: range.start, endDate: range.end });
        const heat = await invoke<HourlyMetric[]>("get_hourly_heatmap", { startDate: range.start, endDate: range.end });
        if (seq !== loadSeqRef.current) return;
        setWeeklySummaries(summaries);
        setHeatmapData(heat);
      } else if (viewMode === "monthly") {
        const range = getMonthRange(selectedDate);
        const summaries = await invoke<DailySummary[]>("get_monthly_summary", { startDate: range.start, endDate: range.end });
        if (seq !== loadSeqRef.current) return;
        setMonthlySummaries(summaries);
      }
      const incognitoState = await invoke<boolean>("is_incognito");
      if (seq !== loadSeqRef.current) return;
      setIsIncognito(incognitoState);

      if (!incognitoState) {
        try {
          const history = await invoke<ChatMessage[]>("get_chat_history", { date: selectedDate });
          if (seq !== loadSeqRef.current) return;
          setChatMessages(prev => areEntitiesEqual(prev, history) ? prev : history);
        } catch (err) {
          if (handleLockSignal(err)) return;
          if (isVaultBusyError(err)) {
            scheduleBusyRetry();
            return;
          }
          if (!isVaultBusyOrLockedError(err)) {
            logger.error("useActivityData", "load_chat_history_failed");
          }
        }
      }
    } catch (e) {
      if (handleLockSignal(e)) return;
      if (isVaultBusyError(e)) {
        scheduleBusyRetry();
        return;
      }
      if (!isVaultBusyOrLockedError(e)) {
        logger.error("useActivityData", "load_tauri_db_data_failed");
      }
    }
  };

  const clearCache = useCallback(() => {
    loadSeqRef.current += 1;
    if (busyRetryTimerRef.current) {
      clearTimeout(busyRetryTimerRef.current);
      busyRetryTimerRef.current = null;
    }
    setMemoryNodes([]);
    setActivities([]);
    setSubSessionEvents([]);
    setDistractionEvents([]);
    setFocusRuns([]);
    setActiveActivity(null);
    setWeeklySummaries([]);
    setMonthlySummaries([]);
    setHeatmapData([]);
    setMirrorInsights(null);
    setChatMessages([]);
    setSelectedActivity(null);
  }, []);


  // Poll database records when visible (8s interval, only re-renders on true database diffs)
  useEffect(() => {
    let interval: ReturnType<typeof setInterval> | null = null;

    const startPolling = () => {
      if (interval) clearInterval(interval);
      loadData();
      interval = setInterval(() => {
        if (trackingActive && !isIncognito && document.visibilityState !== "hidden") {
          loadData();
        }
      }, 8000);
    };

    const stopPolling = () => {
      if (interval) {
        clearInterval(interval);
        interval = null;
      }
    };

    const handleVisibilityChange = () => {
      if (document.visibilityState === "visible") {
        startPolling();
      } else {
        stopPolling();
      }
    };

    if (document.visibilityState !== "hidden") {
      startPolling();
    }

    document.addEventListener("visibilitychange", handleVisibilityChange);
    const handleDataChanged = () => {
      loadData();
    };
    window.addEventListener("activity-data-changed", handleDataChanged);

    return () => {
      stopPolling();
      if (busyRetryTimerRef.current) {
        clearTimeout(busyRetryTimerRef.current);
        busyRetryTimerRef.current = null;
      }
      document.removeEventListener("visibilitychange", handleVisibilityChange);
      window.removeEventListener("activity-data-changed", handleDataChanged);
    };
  }, [trackingActive, isIncognito, viewMode, selectedDate]);

  // ─── Actions ───────────────────────────────────────────

  const handleDeleteLog = async (id: number) => {
    try {
      if (id < 0) {
        await invoke("delete_distraction_event", { id: Math.abs(id) });
      } else {
        await invoke("delete_activity_log", { id });
      }
      await loadData();
    } catch (e) {
      logger.error("useActivityData", "delete_log_failed");
    }
  };

  const handleDeleteMemoryNode = async (id: number) => {
    try {
      await invoke("delete_memory_node", { id });
      await loadData();
    } catch (e) {
      logger.error("useActivityData", "delete_memory_node_failed");
    }
  };

  const handleSaveJournal = async (notes: string, activityIds?: number[]) => {
    try {
      const memoryIds: number[] = Array.isArray(selectedActivity?.memoryNodeIds) && selectedActivity.memoryNodeIds.length > 0
        ? selectedActivity.memoryNodeIds
        : (selectedActivity?.isMemoryNode && selectedActivity?.memoryData?.id ? [selectedActivity.memoryData.id] : []);

      if (memoryIds.length > 0) {
        await invoke("update_memory_node_summary", { id: memoryIds[0], summary: notes });
        for (const extraId of memoryIds.slice(1)) {
          await invoke("update_memory_node_summary", { id: extraId, summary: "" });
        }
        const actIds = activityIds && activityIds.length > 0
          ? activityIds
          : (selectedActivity?.originalActivities || [])
              .map((a: { id?: number }) => a.id)
              .filter((id: unknown): id is number => typeof id === "number" && !Number.isNaN(id));
        await invoke("add_journal", {
          notes,
          activityId: actIds.length === 1 ? actIds[0] : null,
          activityIds: actIds.length > 0 ? actIds : null,
        });
      } else {
        const ids = activityIds && activityIds.length > 0
          ? activityIds
          : (selectedActivity?.id ? [selectedActivity.id] : null);
        await invoke("add_journal", {
          notes,
          activityId: ids && ids.length === 1 ? ids[0] : null,
          activityIds: ids,
        });
      }
      await loadData();
    } catch (e) {
      logger.error("useActivityData", "save_journal_entry_failed");
      throw e;
    }
  };

  return {
    // Data
    memoryNodes,
    activities,
    subSessionEvents,
    distractionEvents,
    focusRuns,
    activeActivity,
    chatMessages,
    setChatMessages,
    weeklySummaries,
    monthlySummaries,
    heatmapData,
    mirrorInsights,

    // View
    viewMode,
    setViewMode,
    selectedDate,
    setSelectedDate,

    // Navigation
    getPeriodLabel,
    handlePrevPeriod,
    handleNextPeriod,
    isNextDisabled,

    // Journal
    selectedActivity,
    setSelectedActivity,
    handleSaveJournal,

    // Actions
    loadData,
    clearCache,
    handleDeleteLog,
    handleDeleteMemoryNode,
  };
}
