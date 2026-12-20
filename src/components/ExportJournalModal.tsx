import React, { useState, useEffect } from "react";
import { createPortal } from "react-dom";
import { X, Copy, Check, FileText, BookOpen, Sparkles } from "lucide-react";
import type { ActivityNode, DailySummary } from "../types";
import type { ProductivityMetrics } from "../services/analytics";
import { generateMarkdownJournal, generateAggregateJournal } from "../services/reports";
import { logger } from "../utils/logger";
import { MarkdownRenderer } from "../utils/markdownRenderer";
import { sound } from "../utils/sound";
import { parseLocalDate } from "../utils/formatDuration";

interface ExportJournalModalProps {
  date: string;
  activities?: ActivityNode[];
  metrics?: ProductivityMetrics;
  weeklySummaries?: DailySummary[];
  monthlySummaries?: DailySummary[];
  viewMode: "daily" | "weekly" | "monthly";
  onClose: () => void;
}

export const ExportJournalModal: React.FC<ExportJournalModalProps> = ({
  date,
  activities,
  metrics,
  weeklySummaries,
  monthlySummaries,
  viewMode,
  onClose,
}) => {
  const [markdown, setMarkdown] = useState("");
  const [copied, setCopied] = useState(false);
  const [activeTab, setActiveTab] = useState<"letterpress" | "source">("letterpress");

  useEffect(() => {
    let md = "";
    if (viewMode === "daily" && activities && metrics) {
      md = generateMarkdownJournal(date, activities, metrics);
    } else if (viewMode === "weekly" && weeklySummaries) {
      md = generateAggregateJournal(date, weeklySummaries, "Weekly");
    } else if (viewMode === "monthly" && monthlySummaries) {
      md = generateAggregateJournal(date, monthlySummaries, "Monthly");
    }
    setMarkdown(md);
  }, [date, activities, metrics, weeklySummaries, monthlySummaries, viewMode]);

  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [onClose]);

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(markdown);
      setCopied(true);
      sound.playCelebration();
      setTimeout(() => setCopied(false), 2000);
    } catch (err) {
      logger.error("ExportJournalModal", "copy_clipboard_failed");
    }
  };

  const localDate = parseLocalDate(date);
  const periodLabel = viewMode === "daily" 
    ? localDate.toLocaleDateString(undefined, { weekday: "long", month: "long", day: "numeric", year: "numeric" })
    : viewMode === "weekly"
      ? `Week of ${localDate.toLocaleDateString(undefined, { month: "short", day: "numeric" })}`
      : `${localDate.toLocaleDateString(undefined, { month: "long", year: "numeric" })}`;

  return createPortal(
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/60 backdrop-blur-md animate-in fade-in duration-200"
      onClick={onClose}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label="Export Summary"
        onClick={(e) => e.stopPropagation()}
        className="bg-[var(--card-bg)] border border-[var(--border-color)] rounded-3xl w-full max-w-3xl shadow-2xl overflow-hidden flex flex-col h-[85vh] animate-in zoom-in-95 duration-200"
      >
        
        {/* Header Bar */}
        <div className="flex flex-col sm:flex-row sm:items-center justify-between p-5 border-b border-[var(--border-color)] bg-[var(--bg-color)]/50 gap-4">
          <div>
            <div className="flex items-center gap-2 mb-0.5">
              <span className="text-[11px] font-semibold text-violet-700 dark:text-violet-400 uppercase tracking-wider">
                {viewMode}
              </span>
              <span className="text-xs text-[var(--text-muted)]">· {periodLabel}</span>
            </div>
            <h2 className="text-lg font-bold text-[var(--text-color)]">Export Summary</h2>
          </div>

          <div className="flex items-center gap-2.5">
            {/* Segmented View Mode Toggle */}
            <div className="flex p-1 rounded-xl bg-[var(--bg-color)]/80 border border-[var(--border-color)] text-xs">
              <button
                onClick={() => {
                  setActiveTab("letterpress");
                  sound.playClick();
                }}
                className={`flex items-center gap-1.5 px-3 py-1 rounded-lg font-semibold transition-all cursor-pointer ${
                  activeTab === "letterpress"
                    ? "bg-violet-600 text-white shadow-xs"
                    : "text-[var(--text-muted)] hover:text-[var(--text-color)]"
                }`}
              >
                <BookOpen className="w-3.5 h-3.5" />
                <span>Preview</span>
              </button>
              <button
                onClick={() => {
                  setActiveTab("source");
                  sound.playClick();
                }}
                className={`flex items-center gap-1.5 px-3 py-1 rounded-lg font-semibold transition-all cursor-pointer ${
                  activeTab === "source"
                    ? "bg-violet-600 text-white shadow-xs"
                    : "text-[var(--text-muted)] hover:text-[var(--text-color)]"
                }`}
              >
                <FileText className="w-3.5 h-3.5" />
                <span>Markdown</span>
              </button>
            </div>

            <button
              onClick={onClose}
              className="p-2 rounded-xl hover:bg-zinc-500/10 text-[var(--text-muted)] hover:text-[var(--text-color)] transition-colors cursor-pointer"
            >
              <X className="w-5 h-5" />
            </button>
          </div>
        </div>

        {/* Content View */}
        <div className="flex-1 p-6 overflow-y-auto bg-[var(--bg-color)]/30 custom-scrollbar">
          {activeTab === "letterpress" ? (
            /* Rendered Document (no redundant masthead above Markdown H1) */
            <div className="max-w-2xl mx-auto p-6 sm:p-8 rounded-2xl bg-[var(--card-bg)] border border-[var(--border-color)] shadow-sm">
              <MarkdownRenderer content={markdown} />
            </div>
          ) : (
            /* Monospace Source Textarea */
            <div className="h-full flex flex-col border border-[var(--border-color)] rounded-2xl overflow-hidden bg-[var(--card-bg)]">
              <textarea
                className="flex-1 w-full p-4 bg-transparent text-xs text-[var(--text-color)] font-mono resize-none focus:outline-none focus:ring-1 focus:ring-violet-500/30 custom-scrollbar"
                value={markdown}
                onChange={(e) => setMarkdown(e.target.value)}
                spellCheck={false}
              />
            </div>
          )}
        </div>

        {/* Footer Actions */}
        <div className="p-4 border-t border-[var(--border-color)] bg-[var(--bg-color)]/60 flex items-center justify-between">
          <div className="text-[11px] text-[var(--text-muted)] font-mono flex items-center gap-1.5">
            <Sparkles className="w-3.5 h-3.5 text-violet-400" />
            <span>Ready for Obsidian, Notion, or Substack export</span>
          </div>

          <div className="flex items-center gap-2">
            <button
              onClick={onClose}
              className="px-4 py-2 rounded-xl text-xs font-semibold text-[var(--text-muted)] hover:text-[var(--text-color)] hover:bg-zinc-500/10 transition-colors cursor-pointer"
            >
              Cancel
            </button>

            <button
              onClick={handleCopy}
              className="px-5 py-2.5 rounded-xl font-bold text-xs bg-gradient-to-r from-violet-600 to-indigo-600 hover:from-violet-500 hover:to-indigo-500 text-white shadow-lg shadow-violet-600/25 flex items-center gap-2 transition-all cursor-pointer"
            >
              {copied ? (
                <>
                  <Check className="w-4 h-4 text-emerald-300" />
                  <span>Copied!</span>
                </>
              ) : (
                <>
                  <Copy className="w-4 h-4" />
                  <span>Copy Markdown</span>
                </>
              )}
            </button>
          </div>
        </div>

      </div>
    </div>,
    document.body
  );
};
