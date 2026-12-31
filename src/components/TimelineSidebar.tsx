import { useState, useEffect, useMemo, useCallback, useRef, useId } from 'react';
import { createPortal } from 'react-dom';
import { X, Edit2, MessageSquare, Trash2, Sparkles, Copy, FolderOpen, CheckCheck, Shield, Target } from 'lucide-react';
import { invoke } from '@tauri-apps/api/core';
import { openUrl } from '@tauri-apps/plugin-opener';
import { logger } from '../utils/logger';
import { TimelineNode, getGroupedSessionTitle, formatCleanTitle, isBrowserApp, formatAppDisplayName } from './SCurveTimeline';
import AppIcon, { extractDomain } from './AppIcon';
import { ConfirmModal } from './ConfirmModal';
import { formatDurationFull, formatDuration, formatTime } from '../utils/formatDuration';
import { buildSessionTimelineItems, type TimelineSidebarItem } from '../utils/sessionTimeline';
import { mapAppToCategory, CATEGORIES } from '../utils/categoryMapper';
import { resolveSessionExternalUrl } from '../utils/domainRules';
import { sound } from '../utils/sound';
import type { PurgePreview } from '../types';

const isSafeHttpUrl = (raw?: string): boolean => {
  if (!raw) return false;
  try {
    const parsed = new URL(raw);
    return parsed.protocol === 'http:' || parsed.protocol === 'https:';
  } catch {
    return false;
  }
};

const buildSessionFilename = (startTime: string, title: string): string => {
  const startDt = new Date(startTime);
  const pad2 = (n: number) => String(n).padStart(2, '0');
  const datePart = Number.isNaN(startDt.getTime())
    ? 'session'
    : `${startDt.getFullYear()}${pad2(startDt.getMonth() + 1)}${pad2(startDt.getDate())}`;
  const timePart = Number.isNaN(startDt.getTime())
    ? '0000'
    : `${pad2(startDt.getHours())}${pad2(startDt.getMinutes())}`;
  const slug = title.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '').substring(0, 30) || 'session';
  return `${datePart}_${timePart}_${slug}.md`;
};

const formatSessionDate = (isoString: string): string => {
  try {
    const dt = new Date(isoString);
    if (Number.isNaN(dt.getTime())) return '';
    return dt.toLocaleDateString([], { weekday: 'short', month: 'short', day: 'numeric' });
  } catch {
    return '';
  }
};

/**
 * Full-precision duration formatter (e.g. "3m 12s").
 * Named export preserved for backwards-compatibility with SCurveTimeline.tsx.
 */
export const getFormatDuration = formatDurationFull;

interface TimelineSidebarProps {
  node: TimelineNode | null;
  onClose: () => void;
  onDeleteLog?: (id: number) => void;
  onDeleteMemoryNode?: (id: number) => void;
}

export default function TimelineSidebar({ node, onClose, onDeleteLog, onDeleteMemoryNode }: TimelineSidebarProps) {
  const [isEditing, setIsEditing] = useState(false);
  const [summaryText, setSummaryText] = useState("");
  const [markdownContent, setMarkdownContent] = useState("");
  const [isCompiling, setIsCompiling] = useState(false);
  const [isEnriching, setIsEnriching] = useState(false);
  const [enrichError, setEnrichError] = useState<string | null>(null);
  const [savedPath, setSavedPath] = useState<string | null>(null);
  const [copySuccess, setCopySuccess] = useState(false);
  const headingId = useId();
  const closeButtonRef = useRef<HTMLButtonElement | null>(null);
  const [drawerWidth, setDrawerWidth] = useState<number>(() => {
    try {
      const saved = localStorage.getItem("lifemirror_session_drawer_width");
      return saved ? Math.max(380, Math.min(850, parseInt(saved, 10))) : 460;
    } catch {
      return 460;
    }
  });
  const [isResizingDrawer, setIsResizingDrawer] = useState<boolean>(false);

  const startResizingDrawer = useCallback((e: React.MouseEvent) => {
    e.preventDefault();
    setIsResizingDrawer(true);
  }, []);

  useEffect(() => {
    if (!isResizingDrawer) return;

    const handleMouseMove = (e: MouseEvent) => {
      const newWidth = Math.max(360, Math.min(Math.min(900, window.innerWidth - 60), window.innerWidth - e.clientX));
      setDrawerWidth(newWidth);
    };

    const handleMouseUp = () => {
      setIsResizingDrawer(false);
      localStorage.setItem("lifemirror_session_drawer_width", String(drawerWidth));
    };

    document.body.style.cursor = "col-resize";
    document.body.style.userSelect = "none";

    window.addEventListener("mousemove", handleMouseMove);
    window.addEventListener("mouseup", handleMouseUp);
    return () => {
      document.body.style.cursor = "";
      document.body.style.userSelect = "";
      window.removeEventListener("mousemove", handleMouseMove);
      window.removeEventListener("mouseup", handleMouseUp);
    };
  }, [isResizingDrawer, drawerWidth]);

  const [confirmModal, setConfirmModal] = useState<{isOpen: boolean, title: string, message: string, confirmLabel?: string, onConfirm: () => void | Promise<void>, onCancel: () => void}>({
    isOpen: false, title: '', message: '', onConfirm: () => {}, onCancel: () => {}
  });

  const lastNodeKeyRef = useRef<string | null>(null);
  const enrichInFlightRef = useRef(false);

  useEffect(() => {
    const currentKey = node ? `${node.id}_${node.start_time}` : null;
    // Only reset state if the user selected a DIFFERENT card/node.
    // If the node object reference updated due to background polling, preserve isEditing and input!
    if (currentKey !== lastNodeKeyRef.current) {
      lastNodeKeyRef.current = currentKey;
      if (node?.isMemoryNode && node.memoryData) {
        setSummaryText(node.memoryData.summary || "");
      } else {
        setSummaryText(node?.notes || "");
      }
      setIsEditing(false);
      setSavedPath(null);
      setEnrichError(null);
    }
  }, [node]);

  // Move keyboard focus into the drawer on open and restore it on close
  useEffect(() => {
    if (!node) return;
    const prevFocused = document.activeElement as HTMLElement | null;
    closeButtonRef.current?.focus();
    return () => {
      prevFocused?.focus?.();
    };
  }, [Boolean(node)]); // eslint-disable-line react-hooks/exhaustive-deps

  // Escape cancels inline edit first, otherwise closes the drawer
  useEffect(() => {
    if (!node) return;
    const handleKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        if (isEditing) {
          setIsEditing(false);
        } else {
          onClose();
        }
      }
    };
    window.addEventListener("keydown", handleKey);
    return () => window.removeEventListener("keydown", handleKey);
  }, [node, isEditing, onClose]);


  const handleSaveSummary = async () => {
    if (!node) return;
    try {
      const memoryIds = node.memoryNodeIds?.length
        ? node.memoryNodeIds
        : (node.isMemoryNode && node.memoryData?.id ? [node.memoryData.id] : []);
      if (memoryIds.length > 0) {
        await invoke("update_memory_node_summary", { id: memoryIds[0], summary: summaryText });
        for (const extraId of memoryIds.slice(1)) {
          await invoke("update_memory_node_summary", { id: extraId, summary: "" });
        }
        if (node.memoryData) node.memoryData.summary = summaryText;
        node.notes = summaryText;
      } else {
        node.notes = summaryText;
        const actIds = (node.originalActivities || []).map(a => a.id).filter((id): id is number => id != null);
        await invoke("add_journal", {
          notes: summaryText,
          activityId: node.id || null,
          activityIds: actIds.length > 0 ? actIds : null,
        });
      }
      window.dispatchEvent(new CustomEvent("activity-data-changed"));
      setIsEditing(false);
      await compileMarkdown(summaryText);
      sound.playFocusIgnite();
    } catch (e) {
      logger.error("TimelineSidebar", "update_summary_failed");
    }
  };

  const dominantDomain = useMemo(() => {
    if (!node) return null;
    if (node.domain_tag) return node.domain_tag;
    if (node.url) return extractDomain(node.url);
    if (node.originalActivities?.[0]?.url) return extractDomain(node.originalActivities[0].url);
    return null;
  }, [node]);

  const handleExcludeDomain = async (domainToExclude: string, activityId?: number) => {
    if (!domainToExclude) return;
    let preview: PurgePreview | null = null;
    try {
      preview = await invoke<PurgePreview>("preview_domain_purge", {
        domain: domainToExclude,
        includeSubdomains: true,
      });
    } catch {
      preview = null;
    }

    const totalMatches = preview
      ? preview.activity_logs_count + preview.sub_sessions_count
      : 0;
    const message = preview
      ? `Stop tracking "${domainToExclude}" (and subdomains) and delete ${totalMatches} past entries (${preview.activity_logs_count} app logs, ${preview.sub_sessions_count} browser visits) from LifeMirror?`
      : `Stop tracking "${domainToExclude}" (and subdomains) and delete matching local history?`;

    setConfirmModal({
      isOpen: true,
      title: "Exclude Website",
      message,
      confirmLabel: "Exclude & Delete",
      onConfirm: async () => {
        try {
          await invoke("add_excluded_domain", {
            domain: domainToExclude,
            includeSubdomains: true,
            purgeHistory: true,
          });
          window.dispatchEvent(new CustomEvent("excluded-domains-changed"));
          sound.playCelebration();
          if (activityId != null && onDeleteLog) {
            onDeleteLog(activityId);
          }
        } catch (err) {
          logger.error("TimelineSidebar", "add_domain_exclusion_failed");
        } finally {
          setConfirmModal(prev => ({ ...prev, isOpen: false }));
        }
      },
      onCancel: () => setConfirmModal(prev => ({ ...prev, isOpen: false })),
    });
  };

  const timelineItems = useMemo<TimelineSidebarItem[]>(() => {
    if (!node) return [];
    return buildSessionTimelineItems({
      activities: node.originalActivities || [],
      subEvents: node.subEvents || [],
      fallbackAppName: node.app_name,
      fallbackTotalDuration: node.duration,
      endTime: node.end_time,
      isBrowserApp,
      formatCleanTitle,
      extractDomain,
    });
  }, [node]);

  const sessionSpanSeconds = (node?.end_time && node.end_time !== node.start_time)
    ? Math.max(0, Math.round((new Date(node.end_time).getTime() - new Date(node.start_time).getTime()) / 1000))
    : 0;

  const totalDuration = node?.total_duration || sessionSpanSeconds || node?.duration || 0;

  const rawActiveSum = (node?.isGroupedSession && timelineItems.length > 0)
    ? timelineItems.reduce((acc, it) => acc + it.duration, 0)
    : (node?.duration || 0);

  const activeDuration = totalDuration > 0 ? Math.min(rawActiveSum, totalDuration) : rawActiveSum;

  const instantDigest = useMemo(() => {
    if (!node) return "";
    const durStr = getFormatDuration(activeDuration);
    const toolNames = (node.tools || []).map(t => t.app_name).filter(Boolean);
    const toolListStr = toolNames.length > 1
      ? `${toolNames.slice(0, -1).join(", ")} and ${toolNames[toolNames.length - 1]}`
      : (node.app_name || "your workspace");
    const projectPart = node.dominantProject ? ` on ${node.dominantProject}` : "";

    return `Focused for ${durStr}${projectPart} across ${toolListStr} (${formatTime(node.start_time)} – ${formatTime(node.end_time || node.start_time)}).`;
  }, [node, activeDuration]);

  const compileMarkdown = useCallback(async (summaryOverride?: string) => {
    if (!node) return;
    setIsCompiling(true);
    try {
      const title = getGroupedSessionTitle(node);
      const effectiveSummary = summaryOverride ?? (summaryText || (node.isMemoryNode ? node.memoryData?.summary : instantDigest));
      const trimmedSummary = (effectiveSummary || "").trim();
      const distinctNotes = (!node.isMemoryNode && node.notes && node.notes.trim() !== trimmedSummary)
        ? node.notes
        : undefined;

      const payload = {
        session_id: node.isMemoryNode ? node.memoryData?.id : null,
        title,
        start_time: node.start_time,
        duration_seconds: activeDuration || node.duration || 0,
        app_name: node.app_name || "Application",
        category: CATEGORIES[mapAppToCategory(node.app_name, node.domain_tag)]?.name || "General",
        activities: (node.originalActivities || []).map(a => ({
          title: formatCleanTitle(a.window_title, a.app_name, a.domain_tag, a.url),
          app_name: a.app_name,
          duration: a.duration,
          url: a.url || undefined,
          notes: a.notes || undefined,
        })),
        sub_events: (node.subEvents || []).map(s => ({
          title: formatCleanTitle(s.title, s.parent_app_name, s.context_tag, s.primary_uri),
          primary_uri: s.primary_uri || undefined,
          metadata: s.metadata || undefined,
          timestamp: s.timestamp,
        })),
        ai_summary: effectiveSummary,
        notes: distinctNotes,
      };
      const md = await invoke<string>("compile_session_markdown", { payload });
      setMarkdownContent(md);

      // Auto-persist session note to the Knowledge Vault using local date/time
      try {
        const filename = buildSessionFilename(node.start_time, title);

        const relPath = await invoke<string>("save_session_to_vault", {
          relativeFilename: filename,
          content: md,
          title,
        });
        setSavedPath(relPath);
      } catch (saveErr) {
        logger.warn("TimelineSidebar", "autosave_session_note_failed");
      }
      return md;
    } catch (err) {
      logger.error("TimelineSidebar", "compile_session_markdown_failed");
      return undefined;
    } finally {
      setIsCompiling(false);
    }
  }, [node, activeDuration, summaryText, instantDigest]);

  useEffect(() => {
    if (!node) return;
    const timer = setTimeout(() => {
      compileMarkdown();
    }, 700);
    return () => clearTimeout(timer);
  }, [node, compileMarkdown]);

  const handleEnrichWithAI = async () => {
    if (!node || isEnriching || enrichInFlightRef.current) return;
    enrichInFlightRef.current = true;
    setIsEnriching(true);
    setEnrichError(null);
    sound.playClick();
    try {
      const sessionTitle = getGroupedSessionTitle(node);
      const activitiesSummary = timelineItems.map(it => {
        const noteStr = it.notes ? ` [User Note: "${it.notes}"]` : "";
        return `- ${it.app}: ${it.title} (${getFormatDuration(it.duration)})${noteStr}`;
      }).join("\n");
      const focusPrefix = node.focusIntention && !node.isShield
        ? `Focus Goal: ${node.focusIntention}\n\n`
        : "";
      const enriched = await invoke<string>("enrich_session_note", {
        sessionTitle,
        activitiesSummary: `${focusPrefix}${activitiesSummary || sessionTitle}`,
      });
      setSummaryText(enriched);
      const memoryIds = node.memoryNodeIds?.length
        ? node.memoryNodeIds
        : (node.isMemoryNode && node.memoryData?.id ? [node.memoryData.id] : []);
      if (memoryIds.length > 0) {
        await invoke("update_memory_node_summary", { id: memoryIds[0], summary: enriched });
        for (const extraId of memoryIds.slice(1)) {
          await invoke("update_memory_node_summary", { id: extraId, summary: "" });
        }
        if (node.memoryData) node.memoryData.summary = enriched;
        node.notes = enriched;
        window.dispatchEvent(new CustomEvent("activity-data-changed"));
      }
      await compileMarkdown(enriched);
      sound.playFocusIgnite();
    } catch (err) {
      logger.error("TimelineSidebar", "ai_enrichment_failed");
      setEnrichError("AI is offline — connect Ollama or Cloud AI in Settings.");
    } finally {
      enrichInFlightRef.current = false;
      setIsEnriching(false);
    }
  };

  const handleImmortalizeToVault = async () => {
    if (!node) return;
    sound.playFocusIgnite();
    try {
      let content = markdownContent;
      if (!content) {
        const compiled = await compileMarkdown();
        content = compiled || "";
      }
      const title = getGroupedSessionTitle(node);
      const filename = buildSessionFilename(node.start_time, title);

      const relPath = await invoke<string>("save_session_to_vault", {
        relativeFilename: filename,
        content,
        title,
      });
      setSavedPath(relPath);
      sound.playCelebration();
    } catch (err) {
      logger.error("TimelineSidebar", "immortalize_session_failed");
    }
  };

  const handleOpenInEditor = async () => {
    if (!savedPath) return;
    try {
      const vaultDir = await invoke<string>("get_vault_directory");
      const fullFilePath = `${vaultDir.replace(/[\\\/]$/, "")}/${savedPath}`;
      await invoke("open_system_path", { path: fullFilePath });
      sound.playClick();
    } catch (err) {
      logger.error("TimelineSidebar", "open_file_in_editor_failed");
    }
  };

  const handleCopyMarkdown = async () => {
    if (!markdownContent) return;
    await navigator.clipboard.writeText(markdownContent);
    setCopySuccess(true);
    sound.playClick();
    setTimeout(() => setCopySuccess(false), 2000);
  };

  if (!node) return null;

  const sessionTitle = getGroupedSessionTitle(node);
  const sessionDateLabel = formatSessionDate(node.start_time);
  const sessionTimeSpan = `${formatTime(node.start_time)} – ${formatTime(node.end_time || node.start_time)}`;
  const distinctUserNote = !node.isMemoryNode && node.notes && node.notes.trim() !== summaryText.trim()
    ? node.notes.trim()
    : null;

  return createPortal(
    <>
      {/* Backdrop overlay for clicking outside to close */}
      <div
        className="fixed inset-0 bg-black/20 dark:bg-black/60 z-[50] transition-opacity backdrop-blur-sm"
        onClick={onClose}
        aria-hidden="true"
      />

      {/* Accessible Session Drawer */}
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby={headingId}
        style={{ width: `${drawerWidth}px`, maxWidth: '92vw' }}
        className="fixed inset-y-0 right-0 glass bg-[var(--bg-color)]/95 backdrop-blur-3xl border-l border-[var(--border-color)] shadow-2xl z-[60] flex flex-col transform transition-transform duration-300 translate-x-0"
      >
        {/* Left Edge Draggable Resizer Bar */}
        <div
          onMouseDown={startResizingDrawer}
          className={`absolute left-0 inset-y-0 w-2 -translate-x-1/2 cursor-col-resize select-none z-20 group flex items-center justify-center transition-colors ${
            isResizingDrawer ? "bg-violet-600/40" : "hover:bg-violet-500/30"
          }`}
          title="Drag to resize session panel width"
        >
          <div className={`w-0.5 h-12 rounded-full transition-colors ${
            isResizingDrawer ? "bg-violet-600" : "bg-[var(--border-color)] group-hover:bg-violet-500"
          }`} />
          <div className="absolute inset-y-0 -left-1 -right-1 cursor-col-resize" />
        </div>

        {/* Compact Utility Bar (title lives once in the Hero below) */}
        <div className="flex items-center justify-between px-5 py-3.5 border-b border-[var(--border-color)]">
          <div className="flex items-center gap-2 min-w-0 text-xs text-[var(--text-muted)]">
            <span className="text-[11px] font-semibold text-violet-700 dark:text-violet-400 uppercase tracking-wider shrink-0">
              Session
            </span>
            {sessionDateLabel && (
              <>
                <span aria-hidden="true">·</span>
                <span className="truncate font-medium">{sessionDateLabel}</span>
              </>
            )}
          </div>

          <div className="flex items-center gap-1 shrink-0">
            {dominantDomain && (
              <button
                type="button"
                onClick={() => handleExcludeDomain(dominantDomain)}
                className="flex items-center gap-1 px-2 py-1 hover:bg-amber-500/10 text-[var(--text-muted)] hover:text-amber-600 dark:hover:text-amber-400 rounded-lg text-xs font-medium transition-colors cursor-pointer"
                title={`Exclude ${dominantDomain} from future tracking`}
                aria-label={`Exclude ${dominantDomain} from future tracking`}
              >
                <Shield className="w-3.5 h-3.5" />
                <span>Exclude</span>
              </button>
            )}
            {onDeleteLog && (
              <button
                type="button"
                onClick={() => {
                  setConfirmModal({
                    isOpen: true,
                    title: "Delete Session",
                    message: "Delete this session and its recorded timeline activity?",
                    onConfirm: () => {
                      if (node.isShield) {
                        node.distractionEvents?.forEach(ev => onDeleteLog(-ev.id));
                      } else if (node.isGroupedSession) {
                        node.originalActivities.forEach(act => {
                          if (act.id) onDeleteLog(act.id);
                        });
                        if (node.isMemoryNode && onDeleteMemoryNode && node.id) {
                          onDeleteMemoryNode(node.id);
                        }
                      } else if (node.id) {
                        onDeleteLog(node.id);
                      }
                      onClose();
                    },
                    onCancel: () => setConfirmModal(prev => ({ ...prev, isOpen: false }))
                  });
                }}
                className="p-1.5 hover:bg-rose-500/10 text-[var(--text-muted)] hover:text-rose-600 dark:hover:text-rose-400 rounded-lg transition-colors cursor-pointer"
                title="Delete Session"
                aria-label="Delete session"
              >
                <Trash2 className="w-4 h-4" />
              </button>
            )}
            <button
              ref={closeButtonRef}
              type="button"
              onClick={onClose}
              className="p-1.5 hover:bg-black/10 dark:hover:bg-white/10 rounded-full transition-colors shrink-0 cursor-pointer"
              aria-label="Close session panel"
            >
              <X className="w-5 h-5 text-[var(--text-muted)]" />
            </button>
          </div>
        </div>

        {/* Single Unified Reading Flow */}
        <div className="flex-1 overflow-y-auto overscroll-contain p-5 custom-scrollbar space-y-7">

          {/* 1. The Story (Hero) */}
          <header className="space-y-3">
            <div className="flex items-start gap-3.5">
              <AppIcon
                appName={node.app_name}
                url={node.url}
                iconUrl={node.icon_url}
                domainTag={node.domain_tag}
                source={node.source}
                className="w-11 h-11 shrink-0 rounded-xl mt-0.5"
                showBadge={false}
              />
              <div className="flex-1 min-w-0">
                <div className="flex items-baseline gap-2 flex-wrap">
                  <span className="text-2xl font-bold tracking-tight tabular-nums text-[var(--text-color)]">
                    {getFormatDuration(activeDuration)}
                  </span>
                  <span className="text-xs font-medium text-violet-700 dark:text-violet-400">
                    active
                  </span>
                  <span className="text-xs text-[var(--text-muted)] tabular-nums">
                    · {sessionTimeSpan}
                  </span>
                  {totalDuration > activeDuration && (() => {
                    const visitCount = node.memoryNodeIds?.length || timelineItems.length;
                    return (
                      <span
                        className="text-xs text-[var(--text-muted)] tabular-nums"
                        title={`Total elapsed window: ${formatDuration(totalDuration)}`}
                      >
                        {visitCount > 1 ? `(${visitCount} visits)` : `(${formatDuration(totalDuration)} span)`}
                      </span>
                    );
                  })()}
                </div>

                <h2
                  id={headingId}
                  className="text-lg font-semibold text-[var(--text-color)] leading-snug text-balance mt-1"
                >
                  {sessionTitle}
                </h2>
              </div>
            </div>

            {(node.dominantProject || (node.focusIntention && !node.isShield) || (node.tools && node.tools.length > 0)) && (
              <div className="flex items-center gap-x-3 gap-y-1.5 flex-wrap pt-1 text-xs text-[var(--text-muted)]">
                {node.dominantProject && (
                  <span className="text-[11px] font-semibold text-violet-800 dark:text-violet-300 px-2.5 py-0.5 rounded-full bg-violet-500/12 border border-violet-500/25">
                    {node.dominantProject}
                  </span>
                )}
                {node.focusIntention && !node.isShield && (
                  <span
                    className="inline-flex items-center gap-1 text-[11px] font-semibold text-emerald-800 dark:text-emerald-300 px-2.5 py-0.5 rounded-full bg-emerald-500/12 border border-emerald-500/25 max-w-full"
                    title={`Focus Note: ${node.focusIntention}`}
                  >
                    <Target className="w-3 h-3 shrink-0" />
                    <span className="truncate">{node.focusIntention}</span>
                  </span>
                )}
                {node.tools && node.tools.map((t, idx) => (
                  <span key={idx} className="inline-flex items-center gap-1.5">
                    <AppIcon appName={t.app_name} iconUrl={t.icon_url} url={t.url} source={t.source} className="w-3.5 h-3.5" showBadge={false} />
                    <span className="font-medium text-[var(--text-color)]">{formatAppDisplayName(t.app_name)}</span>
                    {t.duration > 0 && (
                      <span className="tabular-nums text-[var(--text-muted)]">{formatDuration(t.duration)}</span>
                    )}
                  </span>
                ))}
              </div>
            )}
          </header>

          {/* 2. Reflection (Single unified editorial block) */}
          <section className="space-y-2.5">
            <div className="flex items-center justify-between">
              <h3 className="text-xs font-semibold text-[var(--text-muted)] uppercase tracking-wider">
                Summary
              </h3>
              {summaryText && !isEditing && (
                <button
                  type="button"
                  onClick={() => setIsEditing(true)}
                  className="text-xs text-[var(--text-muted)] hover:text-violet-700 dark:hover:text-violet-400 flex items-center gap-1 transition-colors cursor-pointer"
                >
                  <Edit2 className="w-3 h-3" />
                  <span>Edit</span>
                </button>
              )}
            </div>

            <div className="p-4 rounded-2xl bg-[var(--surface-color)] border border-[var(--border-color)] space-y-3">
              {(summaryText || isEditing) ? (
                !isEditing ? (
                  <p className="text-[13.5px] text-[var(--text-color)] leading-relaxed text-pretty whitespace-pre-wrap max-w-[60ch]">
                    {summaryText}
                  </p>
                ) : (
                  <div className="space-y-2.5">
                    <textarea
                      value={summaryText}
                      onChange={(e) => setSummaryText(e.target.value)}
                      placeholder="Write a note about this session..."
                      className="w-full text-[13.5px] text-[var(--text-color)] leading-relaxed bg-[var(--bg-color)] border border-violet-500/40 rounded-xl p-3 focus:outline-none focus:border-violet-500 custom-scrollbar resize-none"
                      rows={4}
                      autoFocus
                    />
                    <div className="flex justify-end gap-2">
                      <button
                        type="button"
                        onClick={() => setIsEditing(false)}
                        className="px-2.5 py-1 text-xs text-[var(--text-muted)] hover:text-[var(--text-color)] cursor-pointer"
                      >
                        Cancel
                      </button>
                      <button
                        type="button"
                        onClick={handleSaveSummary}
                        className="px-3 py-1 bg-violet-600 hover:bg-violet-500 text-white rounded-lg text-xs font-semibold cursor-pointer"
                      >
                        Save
                      </button>
                    </div>
                  </div>
                )
              ) : (
                <>
                  <div className="flex items-center justify-between gap-3 flex-wrap">
                    <span className="text-[13px] text-[var(--text-muted)]">
                      No note yet.
                    </span>
                    <div className="flex items-center gap-2 shrink-0">
                      <button
                        type="button"
                        onClick={() => {
                          setSummaryText("");
                          setIsEditing(true);
                        }}
                        className="px-2.5 py-1 text-xs text-[var(--text-muted)] hover:text-violet-700 dark:hover:text-violet-400 flex items-center gap-1 transition-colors cursor-pointer"
                      >
                        <Edit2 className="w-3 h-3" />
                        <span>Write</span>
                      </button>
                      <button
                        type="button"
                        onClick={handleEnrichWithAI}
                        disabled={isEnriching}
                        className="px-3 py-1.5 rounded-xl text-xs font-semibold bg-violet-600 hover:bg-violet-500 text-white flex items-center gap-1.5 shrink-0 transition-colors cursor-pointer disabled:opacity-50"
                      >
                        {isEnriching ? (
                          <div className="w-3.5 h-3.5 border-2 border-white border-t-transparent rounded-full animate-spin" />
                        ) : (
                          <Sparkles className="w-3.5 h-3.5" />
                        )}
                        <span>{isEnriching ? "Summarizing..." : "Summarize with AI"}</span>
                      </button>
                    </div>
                  </div>
                  {enrichError && (
                    <p className="text-xs text-amber-700 dark:text-amber-400 font-medium">{enrichError}</p>
                  )}
                </>
              )}

              {distinctUserNote && (
                <div className="pt-2.5 border-t border-[var(--border-color)]">
                  <div className="pl-2.5 py-1 border-l-2 border-violet-500 text-xs text-violet-950 dark:text-violet-200 flex items-start gap-1.5">
                    <MessageSquare className="w-3.5 h-3.5 text-violet-700 dark:text-violet-400 shrink-0 mt-0.5" />
                    <span className="leading-relaxed">{distinctUserNote}</span>
                  </div>
                </div>
              )}
            </div>
          </section>

          {/* 3. Moments (Truthful chronological arc) */}
          {node.isGroupedSession && !node.isShield && timelineItems.length > 0 && (
            <section className="space-y-3">
              <div className="flex items-center justify-between">
                <h3 className="text-xs font-semibold text-[var(--text-muted)] uppercase tracking-wider">
                  Activity Breakdown <span className="tabular-nums">({timelineItems.length})</span>
                </h3>
              </div>

              <div className="space-y-2">
                {timelineItems.map((event, idx) => {
                  const formattedDur = event.duration > 0 ? getFormatDuration(event.duration) : "Open";
                  const domainOrApp = extractDomain(event.url) || event.app;

                  return (
                    <div
                      key={event.id ?? idx}
                      className="flex items-start gap-3 p-3 rounded-xl bg-[var(--surface-color)] border border-[var(--border-color)] hover:border-violet-500/35 transition-colors group"
                    >
                      <div className="w-8 h-8 shrink-0 bg-[var(--card-bg)] p-0.5 rounded-lg border border-[var(--border-color)] mt-0.5">
                        <AppIcon
                          appName={event.app || node.app_name}
                          url={event.url}
                          iconUrl={event.icon}
                          domainTag={event.context}
                          source={event.source}
                          className="w-full h-full rounded-md"
                          showBadge={false}
                        />
                      </div>

                      <div className="flex flex-col flex-1 min-w-0">
                        <div className="flex items-start justify-between gap-2">
                          <span className="text-[13px] font-medium text-[var(--text-color)] leading-snug line-clamp-2" title={event.title}>
                            {event.title}
                          </span>
                          <div className="flex items-center gap-1 shrink-0">
                            {(event.isActivity || event.activityId) && onDeleteLog && (
                              <button
                                type="button"
                                onClick={() => {
                                  const actId = event.activityId || event.id;
                                  if (actId) {
                                    setConfirmModal({
                                      isOpen: true,
                                      title: "Delete Activity",
                                      message: "Delete this individual activity?",
                                      onConfirm: () => onDeleteLog(actId),
                                      onCancel: () => setConfirmModal(prev => ({ ...prev, isOpen: false }))
                                    });
                                  }
                                }}
                                className="p-1 rounded text-rose-600 dark:text-rose-400 hover:bg-rose-500/10 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus-visible:opacity-100 transition-opacity cursor-pointer"
                                title="Delete activity"
                                aria-label={`Delete ${event.title}`}
                              >
                                <Trash2 className="w-3.5 h-3.5" />
                              </button>
                            )}
                            {event.url && extractDomain(event.url) && (
                              <button
                                type="button"
                                onClick={(e) => {
                                  e.stopPropagation();
                                  const domain = extractDomain(event.url!);
                                  if (domain) handleExcludeDomain(domain, event.activityId);
                                }}
                                className="p-1 rounded text-amber-600 dark:text-amber-400 hover:bg-amber-500/10 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 focus-visible:opacity-100 transition-opacity cursor-pointer"
                                title={`Exclude ${extractDomain(event.url)} from future tracking`}
                                aria-label={`Exclude ${extractDomain(event.url)} from future tracking`}
                              >
                                <Shield className="w-3.5 h-3.5" />
                              </button>
                            )}
                            <span
                              className="text-xs font-medium tabular-nums text-[var(--text-muted)] pl-1"
                              title={event.duration === 0 ? "Open in background while working" : undefined}
                            >
                              {formattedDur}
                            </span>
                          </div>
                        </div>

                        <div className="flex items-center gap-1.5 text-xs text-[var(--text-muted)] mt-0.5">
                          <span className="tabular-nums shrink-0">{formatTime(event.timestamp)}</span>
                          <span aria-hidden="true">·</span>
                          <span className="truncate">{domainOrApp}</span>
                          {isSafeHttpUrl(event.url) && (() => {
                            const resolved = resolveSessionExternalUrl(event.url!, event.title);
                            const tooltip = resolved.isFallbackSearch && resolved.cleanTitle
                              ? `Search YouTube for "${resolved.cleanTitle}"`
                              : `Open ${resolved.url}`;
                            return (
                              <button
                                type="button"
                                onClick={(e) => {
                                  e.preventDefault();
                                  e.stopPropagation();
                                  openUrl(resolved.url).catch(() => logger.warn("TimelineSidebar", "open_external_url_failed"));
                                }}
                                className="text-violet-700 dark:text-violet-400 hover:underline px-1 rounded hover:bg-violet-500/10 transition-colors cursor-pointer text-xs"
                                title={tooltip}
                                aria-label={`Open ${event.title} in browser`}
                              >
                                ↗
                              </button>
                            );
                          })()}
                        </div>

                        {event.notes && (
                          <div className="mt-2 pl-2.5 py-1 border-l-2 border-violet-500 bg-violet-500/8 rounded-r-lg text-xs text-violet-950 dark:text-violet-200 flex items-start gap-1.5">
                            <MessageSquare className="w-3.5 h-3.5 text-violet-700 dark:text-violet-400 shrink-0 mt-0.5" />
                            <span className="leading-relaxed">&ldquo;{event.notes}&rdquo;</span>
                          </div>
                        )}
                      </div>
                    </div>
                  );
                })}
              </div>
            </section>
          )}

          {node.isShield && (
            <section className="space-y-3">
              <h3 className="text-xs font-semibold text-red-700 dark:text-red-400 uppercase tracking-wider flex items-center gap-2">
                <span className="w-1.5 h-1.5 rounded-full bg-red-600 dark:bg-red-400" />
                Blocked Distractions
              </h3>
              <div className="space-y-2">
                {node.distractionEvents?.map((event, idx) => (
                  <div key={event.id || idx} className="flex flex-col gap-1 p-3 rounded-xl bg-red-500/5 border border-red-500/20">
                    <div className="flex justify-between items-start gap-2">
                      <span className="text-xs font-semibold text-red-700 dark:text-red-400 truncate">{event.app_name}: {event.window_title}</span>
                      <span className="text-xs tabular-nums text-red-700 dark:text-red-400 shrink-0">{getFormatDuration(event.duration_blocked)}</span>
                    </div>
                    <span className="text-xs text-red-800/80 dark:text-red-300/80 italic">&ldquo;{event.interception_reason}&rdquo;</span>
                  </div>
                ))}
              </div>
            </section>
          )}
        </div>

        {/* Sticky Notes Action Footer (Markdown lives cleanly behind the glass) */}
        <div className="px-5 py-3.5 border-t border-[var(--border-color)] bg-[var(--bg-color)]/90 backdrop-blur-md flex items-center justify-between gap-3">
          {savedPath ? (
            <div className="flex items-center justify-between w-full gap-3">
              <div className="flex items-center gap-2 min-w-0">
                <div className="w-2 h-2 rounded-full bg-emerald-600 dark:bg-emerald-400 shrink-0" />
                <span className="text-xs font-semibold text-emerald-700 dark:text-emerald-400 truncate">Saved to Notes</span>
              </div>
              <div className="flex items-center gap-2 shrink-0">
                <button
                  type="button"
                  onClick={handleCopyMarkdown}
                  className="px-2.5 py-1.5 rounded-xl bg-[var(--card-bg)] hover:bg-[var(--surface-color)] border border-[var(--border-color)] text-xs font-medium text-[var(--text-muted)] hover:text-[var(--text-color)] flex items-center gap-1.5 cursor-pointer transition-colors"
                  title="Copy Markdown"
                >
                  {copySuccess ? <CheckCheck className="w-3.5 h-3.5 text-emerald-600 dark:text-emerald-400" /> : <Copy className="w-3.5 h-3.5" />}
                  <span>{copySuccess ? "Copied" : "Copy"}</span>
                </button>
                <button
                  type="button"
                  onClick={handleOpenInEditor}
                  className="px-3 py-1.5 rounded-xl bg-[var(--card-bg)] hover:bg-[var(--surface-color)] border border-[var(--border-color)] text-xs font-medium text-[var(--text-color)] flex items-center gap-1.5 cursor-pointer transition-colors"
                >
                  <FolderOpen className="w-3.5 h-3.5 text-violet-700 dark:text-violet-400" />
                  <span>Open in Notes</span>
                </button>
              </div>
            </div>
          ) : (
            <button
              type="button"
              onClick={handleImmortalizeToVault}
              disabled={isCompiling}
              className="w-full py-2.5 px-4 rounded-xl font-semibold text-xs bg-violet-600 hover:bg-violet-500 text-white shadow-sm flex items-center justify-center gap-2 transition-colors cursor-pointer disabled:opacity-50"
            >
              <Sparkles className="w-4 h-4" />
              <span>Save to Notes</span>
            </button>
          )}
        </div>
      </div>
      <ConfirmModal {...confirmModal} />
    </>,
    document.body
  );
}
