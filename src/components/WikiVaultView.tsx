import React, { useState, useEffect, useMemo, useCallback, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { logger } from "../utils/logger";
import {
  Folder, FileText, Search, Plus, ExternalLink,
  Edit2, Check, RefreshCw, Copy, CheckCheck, BookOpen,
  ChevronRight, Trash2, Calendar, FolderOpen,
  ArrowLeft, ArrowRight
} from "lucide-react";
import { MarkdownRenderer } from "../utils/markdownRenderer";
import { formatPeriodicTitle, formatRawSessionTitle, toReadableWords } from "../utils/vaultFormatting";
import { ConfirmModal } from "./ConfirmModal";
import { MemoirModal } from "./MemoirModal";
import { getLocalDateString } from "../hooks/useActivityData";

export interface VaultFileItem {
  name: string;
  relative_path: string;
  category: string; // "projects" | "topics" | "sessions" | "periodic" | "root"
  updated_at: string;
  size: number;
}

export interface VaultStructure {
  vault_path: string;
  files: VaultFileItem[];
}

interface NoteDisplayInfo {
  title: string;
  badge: string;
  badgeColor: string;
}

export function getNoteDisplayInfo(file: VaultFileItem): NoteDisplayInfo {
  const stem = file.name.replace(/\.md$/, "");

  if (file.category === "periodic") {
    if (stem.startsWith("daily_")) {
      return {
        title: formatPeriodicTitle(stem),
        badge: "Daily",
        badgeColor: "bg-amber-500/15 text-amber-700 dark:text-amber-400 border-amber-500/30",
      };
    }

    if (stem.startsWith("weekly_")) {
      return {
        title: formatPeriodicTitle(stem),
        badge: "Weekly",
        badgeColor: "bg-sky-500/15 text-sky-600 dark:text-sky-400 border-sky-500/30",
      };
    }

    if (stem.startsWith("monthly_")) {
      return {
        title: formatPeriodicTitle(stem),
        badge: "Monthly",
        badgeColor: "bg-violet-500/15 text-violet-600 dark:text-violet-400 border-violet-500/30",
      };
    }

    if (stem.startsWith("memoir_")) {
      return {
        title: formatPeriodicTitle(stem),
        badge: "Report",
        badgeColor: "bg-fuchsia-500/15 text-fuchsia-700 dark:text-fuchsia-400 border-fuchsia-500/30",
      };
    }
  }

  if (file.category === "sessions") {
    const formatted = formatRawSessionTitle(stem);
    return {
      title: formatted || toReadableWords(stem) || "Session Note",
      badge: "Session",
      badgeColor: "bg-emerald-500/15 text-emerald-600 dark:text-emerald-400 border-emerald-500/30",
    };
  }

  if (file.category === "projects") {
    return {
      title: toReadableWords(stem),
      badge: "Project",
      badgeColor: "bg-indigo-500/15 text-indigo-600 dark:text-indigo-400 border-indigo-500/30",
    };
  }

  if (file.category === "topics") {
    return {
      title: toReadableWords(stem),
      badge: "General",
      badgeColor: "bg-amber-500/15 text-amber-600 dark:text-amber-400 border-amber-500/30",
    };
  }

  if (file.name === "index.md") {
    return {
      title: "Notes Index",
      badge: "Index",
      badgeColor: "bg-zinc-500/15 text-zinc-600 dark:text-zinc-400 border-zinc-500/30",
    };
  }

  if (file.name === "log.md") {
    return {
      title: "Activity Log",
      badge: "Log",
      badgeColor: "bg-zinc-500/15 text-zinc-600 dark:text-zinc-400 border-zinc-500/30",
    };
  }

  return {
    title: stem,
    badge: file.category,
    badgeColor: "bg-zinc-500/15 text-zinc-600 dark:text-zinc-400 border-zinc-500/30",
  };
}

interface WikiVaultViewProps {
  initialRelativePath?: string;
}

export const WikiVaultView: React.FC<WikiVaultViewProps> = ({ initialRelativePath }) => {
  const [vaultPath, setVaultPath] = useState<string>("");
  const [files, setFiles] = useState<VaultFileItem[]>([]);
  const [selectedFile, setSelectedFile] = useState<VaultFileItem | null>(null);
  const [content, setContent] = useState<string>("");
  const [searchQuery, setSearchQuery] = useState<string>("");
  const [shelf, setShelf] = useState<"all" | "chronicles" | "craft" | "ideas">("all");
  
  const [isLoading, setIsLoading] = useState<boolean>(true);
  const [isLoadingContent, setIsLoadingContent] = useState<boolean>(false);
  const [isEditing, setIsEditing] = useState<boolean>(false);
  const [editedText, setEditedText] = useState<string>("");
  const [isSaving, setIsSaving] = useState<boolean>(false);
  const [copySuccess, setCopySuccess] = useState<boolean>(false);
  const [isCreatingNew, setIsCreatingNew] = useState<boolean>(false);
  const [newNoteTitle, setNewNoteTitle] = useState<string>("");
  const [newNoteCategory, setNewNoteCategory] = useState<"projects" | "topics">("projects");
  const [isMemoirModalOpen, setIsMemoirModalOpen] = useState<boolean>(false);
  const [visibleLimit, setVisibleLimit] = useState<number>(80);
  const [navHistory, setNavHistory] = useState<{ stack: string[]; index: number }>({
    stack: [],
    index: -1,
  });

  // Deletion modal state
  const [noteToDelete, setNoteToDelete] = useState<VaultFileItem | null>(null);
  const [isDeleteModalOpen, setIsDeleteModalOpen] = useState<boolean>(false);

  // Resizable sidebar state (min 220px, max 600px, persisted)
  const [sidebarWidth, setSidebarWidth] = useState<number>(() => {
    try {
      const saved = localStorage.getItem("lifemirror_vault_sidebar_width");
      return saved ? Math.max(220, Math.min(600, parseInt(saved, 10))) : 280;
    } catch {
      return 280;
    }
  });
  const [isResizingSidebar, setIsResizingSidebar] = useState<boolean>(false);

  const startResizingSidebar = useCallback((e: React.MouseEvent) => {
    e.preventDefault();
    setIsResizingSidebar(true);
  }, []);

  useEffect(() => {
    if (!isResizingSidebar) return;

    const handleMouseMove = (e: MouseEvent) => {
      const container = document.getElementById("vault-split-container");
      if (!container) return;
      const rect = container.getBoundingClientRect();
      const newWidth = Math.max(220, Math.min(600, e.clientX - rect.left));
      setSidebarWidth(newWidth);
    };

    const handleMouseUp = () => {
      setIsResizingSidebar(false);
      localStorage.setItem("lifemirror_vault_sidebar_width", String(sidebarWidth));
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
  }, [isResizingSidebar, sidebarWidth]);

  // Active load guard to prevent race conditions during rapid file selection
  const activeLoadPathRef = useRef<string>("");

  const pushHistory = useCallback((relativePath: string) => {
    setNavHistory((prev) => {
      if (prev.index >= 0 && prev.stack[prev.index] === relativePath) {
        return prev;
      }
      const nextStack = [...prev.stack.slice(0, prev.index + 1), relativePath].slice(-100);
      return { stack: nextStack, index: nextStack.length - 1 };
    });
  }, []);

  // Load vault file index
  const loadVaultStructure = useCallback(async (preferredFileRelPath?: string) => {
    setIsLoading(true);
    try {
      const res = await invoke<VaultStructure>("list_vault_files");
      setVaultPath(res.vault_path);
      setFiles(res.files);

      // Select initial file: either preferred/initial, or index.md, or first file
      const targetPath = preferredFileRelPath || initialRelativePath;
      let targetFile: VaultFileItem | undefined;
      if (targetPath) {
        targetFile = res.files.find(
          (f) => f.relative_path.toLowerCase() === targetPath.toLowerCase() ||
                 f.relative_path.toLowerCase() === `${targetPath.toLowerCase()}.md` ||
                 f.name.toLowerCase() === targetPath.toLowerCase()
        );
      }

      if (!targetFile && res.files.length > 0) {
        const curated = res.files.filter((f) => f.category !== "sessions");
        const latestPeriodic = curated
          .filter((f) => f.category === "periodic")
          .sort((a, b) => b.name.localeCompare(a.name))[0];
        const firstProjectOrTopic = curated.find((f) => f.category === "projects" || f.category === "topics");
        targetFile = latestPeriodic || firstProjectOrTopic || curated[0] || res.files[0];
      }

      if (targetFile) {
        pushHistory(targetFile.relative_path);
        setSelectedFile(targetFile);
        await loadFileContent(targetFile.relative_path);
      }
    } catch (err) {
      logger.error("WikiVaultView", "list_vault_structure_failed");
    } finally {
      setIsLoading(false);
    }
  }, [initialRelativePath, pushHistory]);

  const loadFileContent = async (relativePath: string) => {
    activeLoadPathRef.current = relativePath;
    setIsLoadingContent(true);
    try {
      const text = await invoke<string>("read_vault_file", { relativePath });
      if (activeLoadPathRef.current === relativePath) {
        setContent(text);
        setEditedText(text);
        setIsEditing(false);
      }
    } catch (err) {
      if (activeLoadPathRef.current === relativePath) {
        logger.error("WikiVaultView", "read_vault_file_failed");
        setContent(`# Error\nCould not load \`${relativePath}\`.`);
      }
    } finally {
      if (activeLoadPathRef.current === relativePath) {
        setIsLoadingContent(false);
      }
    }
  };

  useEffect(() => {
    loadVaultStructure();
  }, [loadVaultStructure]);

  const fileByPath = useMemo(() => {
    const map = new Map<string, VaultFileItem>();
    for (const f of files) {
      map.set(f.relative_path, f);
    }
    return map;
  }, [files]);

  const prevHistoryIndex = useMemo(() => {
    for (let i = navHistory.index - 1; i >= 0; i--) {
      if (fileByPath.has(navHistory.stack[i])) return i;
    }
    return -1;
  }, [navHistory, fileByPath]);

  const nextHistoryIndex = useMemo(() => {
    for (let i = navHistory.index + 1; i < navHistory.stack.length; i++) {
      if (fileByPath.has(navHistory.stack[i])) return i;
    }
    return -1;
  }, [navHistory, fileByPath]);

  const prevHistoryFile = prevHistoryIndex !== -1 ? fileByPath.get(navHistory.stack[prevHistoryIndex]) ?? null : null;
  const nextHistoryFile = nextHistoryIndex !== -1 ? fileByPath.get(navHistory.stack[nextHistoryIndex]) ?? null : null;

  const handleSelectFile = (file: VaultFileItem) => {
    pushHistory(file.relative_path);
    setSelectedFile(file);
    loadFileContent(file.relative_path);
  };

  const handleGoBack = useCallback(() => {
    if (prevHistoryIndex === -1 || !prevHistoryFile) return;
    setNavHistory((prev) => ({ ...prev, index: prevHistoryIndex }));
    setSelectedFile(prevHistoryFile);
    loadFileContent(prevHistoryFile.relative_path);
  }, [prevHistoryIndex, prevHistoryFile]);

  const handleGoForward = useCallback(() => {
    if (nextHistoryIndex === -1 || !nextHistoryFile) return;
    setNavHistory((prev) => ({ ...prev, index: nextHistoryIndex }));
    setSelectedFile(nextHistoryFile);
    loadFileContent(nextHistoryFile.relative_path);
  }, [nextHistoryIndex, nextHistoryFile]);

  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if (!e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
      const target = e.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.isContentEditable)
      ) {
        return;
      }
      if (e.key === "ArrowLeft" && prevHistoryIndex !== -1) {
        e.preventDefault();
        handleGoBack();
      } else if (e.key === "ArrowRight" && nextHistoryIndex !== -1) {
        e.preventDefault();
        handleGoForward();
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [handleGoBack, handleGoForward, prevHistoryIndex, nextHistoryIndex]);

  const handleSaveFile = async () => {
    if (!selectedFile) return;
    setIsSaving(true);
    try {
      await invoke("write_vault_file", {
        relativePath: selectedFile.relative_path,
        content: editedText,
      });
      setContent(editedText);
      setIsEditing(false);
      // Reload structure to update timestamps/size
      loadVaultStructure(selectedFile.relative_path);
    } catch (err) {
      logger.error("WikiVaultView", "write_vault_file_failed");
    } finally {
      setIsSaving(false);
    }
  };

  const handleWikilinkNavigation = (target: string) => {
    let clean = target.trim();
    if (clean.endsWith(".md")) {
      clean = clean.substring(0, clean.length - 3);
    }

    // Try finding exact match or by name
    const match = files.find(
      (f) =>
        f.relative_path.replace(/\.md$/, "").toLowerCase() === clean.toLowerCase() ||
        f.name.replace(/\.md$/, "").toLowerCase() === clean.toLowerCase()
    );

    if (match) {
      handleSelectFile(match);
    } else {
      // If not found, open modal to create it
      setNewNoteTitle(clean.split("/").pop() || clean);
      setNewNoteCategory(clean.startsWith("topics") ? "topics" : "projects");
      setIsCreatingNew(true);
    }
  };

  const handleCreateNewNote = async () => {
    const slug = newNoteTitle.trim().toLowerCase().replace(/[^a-z0-9_-]+/g, "-").replace(/^-|-$/g, "");
    if (!slug) return;

    const relPath = `${newNoteCategory}/${slug}.md`;
    const initialTemplate = `---
title: "${newNoteTitle.trim()}"
category: ${newNoteCategory}
created: "${getLocalDateString()}"
---

# ${newNoteTitle.trim()}

`;

    try {
      await invoke("write_vault_file", {
        relativePath: relPath,
        content: initialTemplate,
      });
      setIsCreatingNew(false);
      setNewNoteTitle("");
      await loadVaultStructure(relPath);
      setIsEditing(true);
    } catch (err) {
      logger.error("WikiVaultView", "create_note_failed");
    }
  };

  const handleOpenInObsidian = async () => {
    if (!vaultPath) return;
    try {
      if (selectedFile) {
        const fullFilePath = `${vaultPath.replace(/[\\\/]$/, "")}/${selectedFile.relative_path}`;
        await invoke("open_system_path", { path: fullFilePath });
      } else {
        await invoke("open_system_path", { path: vaultPath });
      }
    } catch (err) {
      logger.error("WikiVaultView", "open_external_editor_failed");
    }
  };

  const handleCopy = async () => {
    const textToCopy = isEditing ? editedText : content;
    if (!textToCopy) return;
    await navigator.clipboard.writeText(textToCopy);
    setCopySuccess(true);
    setTimeout(() => setCopySuccess(false), 2000);
  };

  const filteredFiles = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return files.filter((f) => {
      // Hide raw auto-generated session logs and log.md unless explicitly searching
      if (!q && (f.category === "sessions" || f.name === "log.md")) return false;

      const matchesSearch =
        q === "" ||
        f.name.toLowerCase().includes(q) ||
        f.relative_path.toLowerCase().includes(q);

      const matchesShelf =
        shelf === "all" ||
        (shelf === "chronicles" && f.category === "periodic") ||
        (shelf === "craft" && f.category === "projects") ||
        (shelf === "ideas" && (f.category === "topics" || f.category === "root"));

      return matchesSearch && matchesShelf;
    });
  }, [files, searchQuery, shelf]);

  useEffect(() => {
    setVisibleLimit(80);
  }, [searchQuery, shelf]);

  const visibleFiles = useMemo(() => filteredFiles.slice(0, visibleLimit), [filteredFiles, visibleLimit]);

  return (
    <div className="wiki-vault-container h-full flex flex-col overflow-hidden">
      {/* Main 2-Pane Split Layout: Left Explorer | Flexible Divider Bar | Right Paper Reader/Editor */}
      <div id="vault-split-container" className="flex-1 flex overflow-hidden relative">
        {/* Left Explorer Sidebar */}
        <div 
          style={{ width: `${sidebarWidth}px` }}
          className="border-r border-[var(--border-color)] flex flex-col bg-[var(--bg-color)]/20 shrink-0 select-none"
        >
          {/* Search + New Note */}
          <div className="p-3 border-b border-[var(--border-color)] space-y-2.5">
            <div className="flex items-center gap-1.5">
              <div className="relative flex-1 min-w-0">
                <Search className="w-3.5 h-3.5 absolute left-3 top-1/2 -translate-y-1/2 text-[var(--text-muted)]" />
                <input
                  type="text"
                  placeholder="Search notes..."
                  value={searchQuery}
                  onChange={(e) => setSearchQuery(e.target.value)}
                  className="w-full pl-8 pr-3 py-1.5 text-xs rounded-xl bg-[var(--card-bg)] border border-[var(--border-color)] text-[var(--text-color)] placeholder-[var(--text-muted)] focus:outline-none focus:ring-1 focus:ring-violet-500"
                />
              </div>
              <button
                type="button"
                onClick={() => setIsCreatingNew(true)}
                className="p-1.5 rounded-xl bg-violet-600 hover:bg-violet-500 text-white transition-colors cursor-pointer shrink-0 shadow-xs"
                title="New Note"
                aria-label="New Note"
              >
                <Plus className="w-4 h-4" />
              </button>
            </div>

            {/* Clean 1-Row Shelf Filter */}
            <div className="flex items-center gap-1 p-0.5 bg-[var(--surface-color)] rounded-xl border border-[var(--border-color)] text-[11px] font-semibold">
              {([
                { id: "all", label: "All" },
                { id: "chronicles", label: "Reviews" },
                { id: "craft", label: "Projects" },
                { id: "ideas", label: "General" },
              ] as const).map((item) => (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => setShelf(item.id)}
                  className={`flex-1 py-1 px-1.5 rounded-lg transition-all cursor-pointer truncate ${
                    shelf === item.id
                      ? "bg-violet-600 text-white shadow-xs"
                      : "text-[var(--text-muted)] hover:text-[var(--text-color)]"
                  }`}
                >
                  {item.label}
                </button>
              ))}
            </div>
          </div>

          {/* Files List */}
          <div className="flex-1 overflow-y-auto p-2 space-y-1 custom-scrollbar">
            {isLoading && files.length === 0 ? (
              <div className="p-6 flex flex-col items-center justify-center gap-2 text-xs text-[var(--text-muted)]">
                <div className="w-5 h-5 border-2 border-violet-500 border-t-transparent rounded-full animate-spin" />
                <span>Loading notes...</span>
              </div>
            ) : filteredFiles.length === 0 ? (
              <div className="p-6 text-center text-xs text-[var(--text-muted)]">
                <p>{searchQuery ? "No matching notes." : "No notes in this view."}</p>
              </div>
            ) : (
              <>
              {visibleFiles.map((file) => {
                const isSelected = selectedFile?.relative_path === file.relative_path;
                const displayInfo = getNoteDisplayInfo(file);
                return (
                  <div
                    key={file.relative_path}
                    onClick={() => handleSelectFile(file)}
                    className={`w-full text-left p-2.5 rounded-xl transition-all flex items-start gap-2.5 group cursor-pointer ${
                      isSelected
                        ? "bg-violet-600 text-white shadow-md shadow-violet-500/20 font-semibold"
                        : "hover:bg-[var(--border-color)]/50 text-[var(--text-color)]"
                    }`}
                  >
                    <span className={`p-1 rounded-lg shrink-0 mt-0.5 ${isSelected ? "bg-white/20 text-white" : "text-violet-500 bg-violet-500/10"}`}>
                      {file.category === "projects" ? (
                        <Folder className="w-3.5 h-3.5" />
                      ) : file.category === "periodic" ? (
                        <Calendar className="w-3.5 h-3.5" />
                      ) : (
                        <FileText className="w-3.5 h-3.5" />
                      )}
                    </span>
                    <div className="min-w-0 flex-1">
                      <div className="text-xs truncate font-medium flex items-center justify-between">
                        <span className="truncate">{displayInfo.title}</span>
                        {file.category !== "root" && (
                          <button
                            type="button"
                            onClick={(e) => {
                              e.stopPropagation();
                              setNoteToDelete(file);
                              setIsDeleteModalOpen(true);
                            }}
                            className={`p-1 rounded hover:bg-red-500/20 text-red-400 opacity-0 group-hover:opacity-100 transition-opacity shrink-0 ml-1 cursor-pointer ${isSelected ? "hover:bg-white/20 text-white" : ""}`}
                            title="Move to trash"
                          >
                            <Trash2 className="w-3 h-3" />
                          </button>
                        )}
                      </div>
                      <div className="flex items-center gap-1.5 text-[10px] mt-0.5">
                        <span className={`px-1.5 py-0.2 rounded border text-[9px] font-bold ${isSelected ? "bg-white/20 text-white border-white/30" : displayInfo.badgeColor}`}>
                          {displayInfo.badge}
                        </span>
                        <span className={`truncate ${isSelected ? "text-white/80" : "text-[var(--text-muted)] font-mono"}`}>
                          {file.updated_at || "recently"}
                        </span>
                      </div>
                    </div>
                  </div>
                );
              })}
              {filteredFiles.length > visibleLimit && (
                <button
                  type="button"
                  onClick={() => setVisibleLimit((prev) => prev + 100)}
                  className="w-full py-2 px-3 mt-1 rounded-xl border border-[var(--border-color)] bg-[var(--surface-color)] hover:border-violet-500/40 text-xs font-semibold text-violet-600 dark:text-violet-400 transition-colors cursor-pointer"
                >
                  Show more ({filteredFiles.length - visibleLimit} remaining)
                </button>
              )}
              </>
            )}
          </div>

          {/* Quiet Explorer Footer */}
          <div className="px-3 py-2 border-t border-[var(--border-color)] flex items-center justify-between gap-2 text-xs text-[var(--text-muted)]">
            <button
              type="button"
              onClick={() => setIsMemoirModalOpen(true)}
              className="inline-flex items-center gap-1.5 hover:text-[var(--text-color)] transition-colors cursor-pointer"
              title="Compile a summary report from your notes"
            >
              <BookOpen className="w-3.5 h-3.5 text-violet-500" />
              <span>Summary Report</span>
            </button>
            <div className="flex items-center gap-1">
              <button
                type="button"
                onClick={async () => {
                  try {
                    await invoke("sync_vault_all");
                  } catch {
                    logger.warn("WikiVaultView", "sync_vault_failed");
                  }
                  await loadVaultStructure(selectedFile?.relative_path);
                }}
                className="p-1.5 rounded-lg hover:bg-zinc-500/10 hover:text-[var(--text-color)] transition-colors cursor-pointer"
                title="Refresh Notes"
              >
                <RefreshCw className={`w-3.5 h-3.5 ${isLoading ? "animate-spin text-violet-500" : ""}`} />
              </button>
              {vaultPath && (
                <button
                  type="button"
                  onClick={() => invoke("open_system_path", { path: vaultPath }).catch(() => logger.warn("WikiVaultView", "open_vault_dir_failed"))}
                  className="p-1.5 rounded-lg hover:bg-zinc-500/10 hover:text-[var(--text-color)] transition-colors cursor-pointer"
                  title="Open Folder"
                >
                  <FolderOpen className="w-3.5 h-3.5" />
                </button>
              )}
            </div>
          </div>
        </div>

        {/* Flexible Width Resizer Bar */}
        <div
          onMouseDown={startResizingSidebar}
          className={`w-1.5 relative group cursor-col-resize select-none shrink-0 transition-colors z-10 flex items-center justify-center ${
            isResizingSidebar
              ? "bg-violet-600 shadow-sm"
              : "hover:bg-violet-500/60 bg-[var(--border-color)]/60"
          }`}
          title="Drag to resize sidebar width"
        >
          {/* Expanded hit region for easy grabbing */}
          <div className="absolute inset-y-0 -left-1.5 -right-1.5 cursor-col-resize" />
        </div>

        {/* Center/Right Pane: Document Reader & Editor */}
        <div className="flex-1 flex flex-col overflow-hidden bg-[var(--bg-color)]/10 min-w-0 @container">
          {selectedFile ? (
            <>
              {/* Document Header & Actions */}
              <div className="px-4 py-3 sm:px-5 border-b border-[var(--border-color)] flex items-center justify-between gap-3 bg-[var(--card-bg)]">
                <div className="flex items-center gap-2.5 min-w-0">
                  <div className="flex items-center gap-1 shrink-0">
                    <button
                      type="button"
                      onClick={handleGoBack}
                      disabled={!prevHistoryFile}
                      className={`flex items-center gap-1 px-2 py-1.5 rounded-lg border border-[var(--border-color)] text-xs font-medium transition-colors ${
                        prevHistoryFile
                          ? "text-[var(--text-color)] hover:bg-[var(--border-color)] cursor-pointer"
                          : "text-[var(--text-muted)] opacity-40 cursor-not-allowed"
                      }`}
                      title={prevHistoryFile ? `Back to ${getNoteDisplayInfo(prevHistoryFile).title} (Alt+Left)` : "No previous note"}
                      aria-label={prevHistoryFile ? `Back to ${getNoteDisplayInfo(prevHistoryFile).title}` : "Go back"}
                    >
                      <ArrowLeft className="w-3.5 h-3.5" />
                      <span className="hidden sm:inline">Back</span>
                    </button>
                    <button
                      type="button"
                      onClick={handleGoForward}
                      disabled={!nextHistoryFile}
                      className={`p-1.5 rounded-lg border border-[var(--border-color)] transition-colors ${
                        nextHistoryFile
                          ? "text-[var(--text-color)] hover:bg-[var(--border-color)] cursor-pointer"
                          : "text-[var(--text-muted)] opacity-40 cursor-not-allowed"
                      }`}
                      title={nextHistoryFile ? `Forward to ${getNoteDisplayInfo(nextHistoryFile).title} (Alt+Right)` : "No next note"}
                      aria-label={nextHistoryFile ? `Forward to ${getNoteDisplayInfo(nextHistoryFile).title}` : "Go forward"}
                    >
                      <ArrowRight className="w-3.5 h-3.5" />
                    </button>
                  </div>

                  <div className="min-w-0">
                    {(() => {
                      const currentDisplay = getNoteDisplayInfo(selectedFile);
                      return (
                        <div className="flex items-center gap-1.5 text-xs text-[var(--text-muted)]">
                          <span className="capitalize shrink-0">{selectedFile.category}</span>
                          <ChevronRight className="w-3 h-3 opacity-60 shrink-0" />
                          <span className="text-[var(--text-color)] font-semibold truncate">{currentDisplay.title}</span>
                        </div>
                      );
                    })()}
                  </div>
                </div>

                <div className="flex items-center gap-1.5 shrink-0">
                  {selectedFile.category !== "root" && (
                    <button
                      type="button"
                      onClick={() => {
                        setNoteToDelete(selectedFile);
                        setIsDeleteModalOpen(true);
                      }}
                      className="p-1.5 rounded-lg border border-red-500/20 text-rose-600 dark:text-rose-400 hover:bg-rose-500/10 transition-colors cursor-pointer mr-1"
                      title="Move Note to Trash (.trash/)"
                      aria-label="Move note to trash"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  )}

                  <button
                    type="button"
                    onClick={handleOpenInObsidian}
                    className="p-1.5 rounded-lg border border-[var(--border-color)] text-[var(--text-muted)] hover:text-[var(--text-color)] hover:bg-[var(--border-color)] transition-colors cursor-pointer"
                    title="Open in Obsidian or default editor"
                    aria-label="Open in external editor"
                  >
                    <ExternalLink className="w-4 h-4" />
                  </button>

                  <button
                    type="button"
                    onClick={handleCopy}
                    className="p-1.5 rounded-lg border border-[var(--border-color)] text-[var(--text-muted)] hover:text-[var(--text-color)] hover:bg-[var(--border-color)] transition-colors cursor-pointer"
                    title="Copy Markdown"
                    aria-label="Copy Markdown"
                  >
                    {copySuccess ? <CheckCheck className="w-4 h-4 text-emerald-600 dark:text-emerald-400" /> : <Copy className="w-4 h-4" />}
                  </button>

                  {isEditing ? (
                    <div className="flex items-center gap-1.5">
                      <button
                        type="button"
                        onClick={() => {
                          setEditedText(content);
                          setIsEditing(false);
                        }}
                        className="px-2.5 py-1.5 rounded-xl border border-[var(--border-color)] text-xs font-medium text-[var(--text-muted)] hover:text-[var(--text-color)] transition-colors cursor-pointer"
                      >
                        Cancel
                      </button>
                      <button
                        type="button"
                        onClick={handleSaveFile}
                        disabled={isSaving}
                        className="flex items-center gap-1 px-3 py-1.5 rounded-xl bg-emerald-600 hover:bg-emerald-500 text-white text-xs font-semibold shadow-xs transition-colors cursor-pointer"
                      >
                        <Check className="w-3.5 h-3.5" />
                        <span>{isSaving ? "Saving..." : "Save"}</span>
                      </button>
                    </div>
                  ) : (
                    <button
                      type="button"
                      onClick={() => setIsEditing(true)}
                      className="flex items-center gap-1 px-3 py-1.5 rounded-xl border border-[var(--border-color)] hover:bg-[var(--border-color)] text-xs font-medium text-[var(--text-color)] transition-colors cursor-pointer"
                    >
                      <Edit2 className="w-3.5 h-3.5 text-violet-700 dark:text-violet-400" />
                      <span>Edit Note</span>
                    </button>
                  )}
                </div>
              </div>

              {/* Document Body */}
              <div className="flex-1 overflow-y-auto p-4 sm:p-6 custom-scrollbar">
                {isLoadingContent ? (
                  <div className="flex flex-col items-center justify-center py-24 gap-3 text-xs text-[var(--text-muted)]">
                    <div className="w-6 h-6 border-2 border-violet-500 border-t-transparent rounded-full animate-spin" />
                    <span>Loading note content...</span>
                  </div>
                ) : isEditing ? (
                  <textarea
                    value={editedText}
                    onChange={(e) => setEditedText(e.target.value)}
                    className="w-full h-full min-h-[500px] p-4 text-xs font-mono rounded-2xl bg-[var(--bg-color)] border border-[var(--border-color)] text-[var(--text-color)] focus:outline-none focus:ring-1 focus:ring-violet-500 resize-none custom-scrollbar"
                    placeholder="Write Markdown..."
                  />
                ) : (
                  <div className="max-w-3xl mx-auto p-6 sm:p-8 rounded-3xl bg-[var(--card-bg)] border border-[var(--border-color)] shadow-xs">
                    <MarkdownRenderer
                      content={content}
                      onWikilinkClick={handleWikilinkNavigation}
                    />
                  </div>
                )}
              </div>
            </>
          ) : (
            <div className="flex-1 flex flex-col items-center justify-center p-8 text-center space-y-3">
              <BookOpen className="w-8 h-8 text-violet-400/70" />
              <div className="space-y-1">
                <h3 className="text-sm font-semibold text-[var(--text-color)]">No notes yet</h3>
                <p className="text-xs text-[var(--text-muted)]">Create a project or general note to begin writing.</p>
              </div>
              <button
                type="button"
                onClick={() => setIsCreatingNew(true)}
                className="inline-flex items-center gap-1.5 px-4 py-2 rounded-xl bg-violet-600 hover:bg-violet-500 text-white text-xs font-semibold transition-colors cursor-pointer"
              >
                <Plus className="w-3.5 h-3.5" />
                <span>New Note</span>
              </button>
            </div>
          )}
        </div>
      </div>

      {/* Modal: New Note Dialog */}
      {isCreatingNew && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/60 backdrop-blur-sm"
          onClick={() => {
            setIsCreatingNew(false);
            setNewNoteTitle("");
          }}
        >
          <div
            role="dialog"
            aria-modal="true"
            aria-label="Create new note"
            onClick={(e) => e.stopPropagation()}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                setIsCreatingNew(false);
                setNewNoteTitle("");
              }
            }}
            className="bg-[var(--card-bg)] border border-[var(--border-color)] rounded-2xl p-6 max-w-sm w-full shadow-2xl space-y-4"
          >
            <h3 className="text-sm font-bold text-[var(--text-color)] flex items-center gap-2">
              <Plus className="w-4 h-4 text-violet-500" />
              <span>New Note</span>
            </h3>

            <div className="space-y-3">
              <div>
                <label className="text-xs font-semibold text-[var(--text-muted)] block mb-1">Category</label>
                <div className="grid grid-cols-2 gap-2">
                  <button
                    type="button"
                    onClick={() => setNewNoteCategory("projects")}
                    className={`py-1.5 px-3 text-xs font-medium rounded-xl border transition-colors cursor-pointer ${
                      newNoteCategory === "projects"
                        ? "bg-violet-600 text-white border-violet-600"
                        : "border-[var(--border-color)] text-[var(--text-color)]"
                    }`}
                  >
                    Project Note
                  </button>
                  <button
                    type="button"
                    onClick={() => setNewNoteCategory("topics")}
                    className={`py-1.5 px-3 text-xs font-medium rounded-xl border transition-colors cursor-pointer ${
                      newNoteCategory === "topics"
                        ? "bg-violet-600 text-white border-violet-600"
                        : "border-[var(--border-color)] text-[var(--text-color)]"
                    }`}
                  >
                    General Note
                  </button>
                </div>
              </div>

              <div>
                <label className="text-xs font-semibold text-[var(--text-muted)] block mb-1">Note Title</label>
                <input
                  type="text"
                  placeholder="e.g. Architecture Ideas or Lifemirror Roadmap"
                  value={newNoteTitle}
                  onChange={(e) => setNewNoteTitle(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && newNoteTitle.trim()) {
                      handleCreateNewNote();
                    }
                  }}
                  autoFocus
                  className="w-full px-3 py-2 text-xs rounded-xl bg-[var(--bg-color)] border border-[var(--border-color)] text-[var(--text-color)] focus:outline-none focus:ring-1 focus:ring-violet-500"
                />
              </div>
            </div>

            <div className="flex items-center justify-end gap-2 pt-2">
              <button
                type="button"
                onClick={() => {
                  setIsCreatingNew(false);
                  setNewNoteTitle("");
                }}
                className="px-3 py-1.5 rounded-xl border border-[var(--border-color)] text-xs font-medium text-[var(--text-muted)] hover:text-[var(--text-color)] transition-colors cursor-pointer"
              >
                Cancel
              </button>
              <button
                type="button"
                onClick={handleCreateNewNote}
                disabled={!newNoteTitle.trim()}
                className="px-4 py-1.5 rounded-xl bg-violet-600 hover:bg-violet-500 text-white text-xs font-semibold shadow-xs transition-colors cursor-pointer disabled:opacity-50"
              >
                Create Note
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Confirm Modal: Delete Note */}
      <ConfirmModal
        isOpen={isDeleteModalOpen}
        title="Move Note to Trash"
        message={`Move "${noteToDelete?.name}" to the notes trash (.trash/)? Links to it in index.md and log.md will be removed.`}
        onConfirm={async () => {
          if (!noteToDelete) return;
          try {
            await invoke("delete_vault_file", { relativePath: noteToDelete.relative_path });
            setIsDeleteModalOpen(false);
            setNoteToDelete(null);
            setSelectedFile(null);
            setContent("");
            await loadVaultStructure();
          } catch (err) {
            logger.error("WikiVaultView", "delete_note_failed");
          }
        }}
        onCancel={() => {
          setIsDeleteModalOpen(false);
          setNoteToDelete(null);
        }}
      />

      {/* Living Memoir Anthology Modal */}
      <MemoirModal
        isOpen={isMemoirModalOpen}
        onClose={() => setIsMemoirModalOpen(false)}
        vaultFiles={files}
        onSaveToVault={async (relativePath, content) => {
          await invoke("write_vault_file", { relativePath, content });
          await loadVaultStructure(relativePath);
        }}
      />
    </div>
  );
};
