import React, { useState, useMemo, useEffect } from "react";
import { createPortal } from "react-dom";
import { X, Copy, Check, BookOpen, Download, CheckCheck } from "lucide-react";
import { MarkdownRenderer } from "../utils/markdownRenderer";
import { sound } from "../utils/sound";
import { getLocalDateString } from "../hooks/useActivityData";
import { logger } from "../utils/logger";
import type { VaultFileItem } from "./WikiVaultView";
import { isFileInHorizon, type TimeHorizon } from "../utils/memoirFilter";
import { formatPeriodicTitle, formatRawSessionTitle, toReadableWords } from "../utils/vaultFormatting";

interface MemoirModalProps {
  isOpen: boolean;
  onClose: () => void;
  vaultFiles: VaultFileItem[];
  onSaveToVault?: (relativePath: string, content: string) => Promise<void>;
}

export const MemoirModal: React.FC<MemoirModalProps> = ({
  isOpen,
  onClose,
  vaultFiles,
  onSaveToVault,
}) => {
  const [horizon, setHorizon] = useState<TimeHorizon>("month");
  const [viewMode, setViewMode] = useState<"letterpress" | "markdown">("letterpress");
  const [copied, setCopied] = useState(false);
  const [savedSuccess, setSavedSuccess] = useState(false);
  const [isSaving, setIsSaving] = useState(false);
  const [customMarkdown, setCustomMarkdown] = useState<string | null>(null);

  useEffect(() => {
    if (isOpen) {
      sound.playClick();
      setCustomMarkdown(null);
      setSavedSuccess(false);
    }
  }, [isOpen]);

  // Handle escape key
  useEffect(() => {
    if (!isOpen) return;
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [isOpen, onClose]);

  const compiledMarkdown = useMemo(() => {
    if (customMarkdown !== null) return customMarkdown;

    const now = new Date();
    const dateFormatted = now.toLocaleDateString("en-US", { month: "long", day: "numeric", year: "numeric" });

    // Filter dated files by selected horizon
    const periodicFiles = vaultFiles.filter((f) => f.category === "periodic" && isFileInHorizon(f, horizon, now));
    const projectFiles = vaultFiles.filter((f) => f.category === "projects");
    const sessionFiles = vaultFiles.filter((f) => f.category === "sessions" && isFileInHorizon(f, horizon, now));
    const topicFiles = vaultFiles.filter((f) => f.category === "topics" || f.category === "root");

    const horizonLabels: Record<TimeHorizon, string> = {
      "30days": "Past 30 Days",
      "month": `${now.toLocaleDateString("en-US", { month: "long" })} ${now.getFullYear()}`,
      "quarter": `Quarter ${Math.floor(now.getMonth() / 3) + 1} · ${now.getFullYear()}`,
      "all": "Entire Archive",
    };

    const totalInHorizon = periodicFiles.length + projectFiles.length + sessionFiles.length + topicFiles.length;

    return `# Summary Report

> **Period**: ${horizonLabels[horizon]} · **Created**: ${dateFormatted}

## Overview

- **Total Notes**: ${totalInHorizon}
- **Daily & Weekly Reviews**: ${periodicFiles.length}
- **Projects**: ${projectFiles.length}
- **Saved Sessions**: ${sessionFiles.length}
- **General Notes**: ${topicFiles.length}

---

## Daily & Weekly Summaries

${periodicFiles.length > 0 ? periodicFiles.slice(0, 10).map((f) => {
  const name = formatPeriodicTitle(f.name);
  return `- [[${f.name.replace(/\.md$/, "")}|${name}]]${f.updated_at ? ` · ${f.updated_at}` : ""}`;
}).join("\n") : "*No daily or weekly summaries in this period.*"}

---

## Projects

${projectFiles.length > 0 ? projectFiles.map((p) => {
  const title = toReadableWords(p.name.replace(/\.md$/, ""));
  return `- [[${p.name.replace(/\.md$/, "")}|${title}]]`;
}).join("\n") : "*Your active projects will appear here as you work.*"}

---

## Recent Sessions

${sessionFiles.length > 0 ? sessionFiles.slice(0, 10).map((s) => {
  const title = formatRawSessionTitle(s.name) || toReadableWords(s.name.replace(/\.md$/, ""));
  return `- [[${s.name.replace(/\.md$/, "")}|${title}]]`;
}).join("\n") : "*No saved session notes in this period.*"}
`;
  }, [vaultFiles, horizon, customMarkdown]);

  if (!isOpen) return null;

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(compiledMarkdown);
      sound.playCelebration();
      setCopied(true);
      setTimeout(() => setCopied(false), 2000);
    } catch (err) {
      logger.error("MemoirModal", "copy_memoir_failed");
    }
  };

  const handleSaveVault = async () => {
    if (!onSaveToVault) return;
    setIsSaving(true);
    try {
      const timeSlug = getLocalDateString().replace(/-/g, "_");
      const path = `periodic/memoir_${horizon}_${timeSlug}.md`;
      await onSaveToVault(path, compiledMarkdown);
      sound.playCelebration();
      setSavedSuccess(true);
      setTimeout(() => setSavedSuccess(false), 3000);
    } catch (err) {
      logger.error("MemoirModal", "save_memoir_failed");
    } finally {
      setIsSaving(false);
    }
  };

  return createPortal(
    <div
      className="fixed inset-0 z-[100] flex items-center justify-center p-3 sm:p-6 bg-black/60 backdrop-blur-md animate-in fade-in duration-200"
      onClick={onClose}
    >
      <div
        className="relative w-full max-w-4xl bg-[var(--card-bg)] border border-[var(--border-color)] rounded-3xl shadow-2xl overflow-hidden flex flex-col max-h-[92vh] animate-in zoom-in-95 duration-200"
        role="dialog"
        aria-modal="true"
        aria-label="Summary Report"
        onClick={(e) => e.stopPropagation()}
      >
        {/* Top Header Sheen */}
        <div className="absolute top-0 left-0 right-0 h-1 bg-gradient-to-r from-violet-600 via-amber-500 to-emerald-500" />

        {/* Modal Topbar */}
        <div className="p-4 sm:p-5 border-b border-[var(--border-color)] flex flex-wrap items-center justify-between gap-3 bg-[var(--bg-color)]/60">
          <div className="flex items-center gap-3">
            <div className="w-10 h-10 rounded-2xl bg-violet-500/12 border border-violet-500/25 flex items-center justify-center text-violet-700 dark:text-violet-300">
              <BookOpen className="w-5 h-5" />
            </div>
            <div>
              <h2 className="text-base sm:text-lg font-bold text-[var(--text-color)] tracking-tight">
                Summary Report
              </h2>
              <p className="text-xs text-[var(--text-muted)] mt-0.5">
                Combines your reviews, projects, and sessions into one document.
              </p>
            </div>
          </div>

          <div className="flex items-center gap-2">
            {/* Horizon Selector */}
            <div className="flex items-center bg-[var(--surface-color)] border border-[var(--border-color)] p-0.5 rounded-xl text-xs">
              {(["30days", "month", "quarter", "all"] as TimeHorizon[]).map((h) => (
                <button
                  key={h}
                  type="button"
                  onClick={() => {
                    sound.playClick();
                    setHorizon(h);
                    setCustomMarkdown(null);
                  }}
                  className={`px-2.5 py-1 rounded-lg font-medium transition-all cursor-pointer capitalize ${
                    horizon === h
                      ? "bg-violet-600 text-white shadow-sm"
                      : "text-[var(--text-muted)] hover:text-[var(--text-color)]"
                  }`}
                >
                  {h === "30days" ? "30 Days" : h}
                </button>
              ))}
            </div>

            {/* Segmented View Switcher */}
            <div className="flex items-center bg-[var(--surface-color)] border border-[var(--border-color)] p-0.5 rounded-xl text-xs">
              <button
                type="button"
                onClick={() => {
                  sound.playClick();
                  setViewMode("letterpress");
                }}
                className={`px-3 py-1 rounded-lg font-semibold transition-all cursor-pointer ${
                  viewMode === "letterpress"
                    ? "bg-[var(--card-bg)] text-[var(--text-color)] shadow-xs"
                    : "text-[var(--text-muted)] hover:text-[var(--text-color)]"
                }`}
              >
                Preview
              </button>
              <button
                type="button"
                onClick={() => {
                  sound.playClick();
                  setViewMode("markdown");
                }}
                className={`px-3 py-1 rounded-lg font-semibold transition-all cursor-pointer ${
                  viewMode === "markdown"
                    ? "bg-[var(--card-bg)] text-[var(--text-color)] shadow-xs"
                    : "text-[var(--text-muted)] hover:text-[var(--text-color)]"
                }`}
              >
                Markdown
              </button>
            </div>

            <button
              type="button"
              onClick={onClose}
              className="p-2 text-[var(--text-muted)] hover:text-[var(--text-color)] hover:bg-black/5 dark:hover:bg-white/10 rounded-xl transition-colors cursor-pointer"
              title="Close"
              aria-label="Close Summary Report"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>

        {/* Canvas Body */}
        <div className="flex-1 overflow-y-auto p-6 sm:p-8 bg-[var(--bg-color)]/40 custom-scrollbar">
          {viewMode === "letterpress" ? (
            <div className="max-w-3xl mx-auto bg-[var(--card-bg)] border border-[var(--border-color)] rounded-3xl p-6 sm:p-10 shadow-sm">
              <div className="leading-relaxed text-[var(--text-color)]">
                <MarkdownRenderer content={compiledMarkdown} />
              </div>
            </div>
          ) : (
            <div className="max-w-3xl mx-auto">
              <textarea
                value={compiledMarkdown}
                onChange={(e) => setCustomMarkdown(e.target.value)}
                className="w-full h-[55vh] font-mono text-xs sm:text-sm p-5 rounded-2xl bg-[var(--bg-color)] border border-[var(--border-color)] text-[var(--text-color)] focus:outline-none focus:border-violet-500/50 resize-none leading-relaxed"
                placeholder="Summary report Markdown..."
              />
            </div>
          )}
        </div>

        {/* Sticky Action Footer */}
        <div className="p-4 sm:p-5 border-t border-[var(--border-color)] bg-[var(--bg-color)]/60 flex items-center justify-between gap-3">
          <div className="text-xs text-[var(--text-muted)] flex items-center gap-1.5">
            <span className="w-2 h-2 rounded-full bg-emerald-600 dark:bg-emerald-400" />
            <span>Ready to copy or save to Notes.</span>
          </div>

          <div className="flex items-center gap-2.5">
            <button
              type="button"
              onClick={handleCopy}
              className="px-4 py-2 bg-[var(--card-bg)] hover:bg-[var(--surface-color)] text-[var(--text-color)] border border-[var(--border-color)] rounded-xl text-xs font-semibold transition-all flex items-center gap-1.5 cursor-pointer shadow-xs"
            >
              {copied ? <Check className="w-3.5 h-3.5 text-emerald-600 dark:text-emerald-400" /> : <Copy className="w-3.5 h-3.5" />}
              <span>{copied ? "Copied!" : "Copy Markdown"}</span>
            </button>

            {onSaveToVault && (
              <button
                type="button"
                onClick={handleSaveVault}
                disabled={isSaving}
                className="px-5 py-2 bg-violet-600 hover:bg-violet-500 text-white rounded-xl text-xs font-semibold transition-all flex items-center gap-2 cursor-pointer shadow-sm disabled:opacity-50"
              >
                {savedSuccess ? (
                  <CheckCheck className="w-4 h-4 text-emerald-200" />
                ) : (
                  <Download className="w-4 h-4" />
                )}
                <span>{savedSuccess ? "Saved to Notes!" : "Save to Notes"}</span>
              </button>
            )}
          </div>
        </div>
      </div>
    </div>,
    document.body
  );
};
