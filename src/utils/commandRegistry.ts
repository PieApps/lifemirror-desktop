import React from "react";
import {
  Sunrise,
  Sunset,
  Shield,
  Settings,
  Calendar,
  Music,
  Maximize2,
  Volume2,
  VolumeX,
  Sun,
  Download,
  BookOpen
} from "lucide-react";

export interface QuickCommand {
  id: string;
  title: string;
  subtitle: string;
  icon: React.ReactNode;
  category: "flow" | "navigation" | "system";
  shortcut?: string;
  action: () => void | Promise<void>;
}

export function buildQuickCommands(handlers: {
  onOpenEpilogue: () => void;
  onOpenPrelude: () => void;
  onToggleZen: () => void;
  onToggleIncognito: () => void;
  onOpenSettings: (tab?: string) => void;
  onJumpToday: () => void;
  onOpenSoundtrack: () => void;
  onToggleSound?: () => void;
  onCycleTheme?: () => void;
  onOpenExport?: () => void;
  onToggleNotes?: () => void;
  isZenMode?: boolean;
  isIncognito?: boolean;
  isSoundEnabled?: boolean;
  theme?: string;
  isNotesView?: boolean;
}): QuickCommand[] {
  const nextThemeLabel =
    handlers.theme === "system" ? "Light" : handlers.theme === "light" ? "Dark" : "System";

  return [
    {
      id: "epilogue",
      title: "Wrap Up Day",
      subtitle: "Review highlights and save summary",
      icon: React.createElement(Sunset, { className: "w-4 h-4 text-amber-400" }),
      category: "flow",
      action: handlers.onOpenEpilogue,
    },
    {
      id: "prelude",
      title: "Set Today's Goal",
      subtitle: "Choose your main focus for today",
      icon: React.createElement(Sunrise, { className: "w-4 h-4 text-rose-400" }),
      category: "flow",
      action: handlers.onOpenPrelude,
    },
    {
      id: "toggle_zen",
      title: handlers.isZenMode ? "Exit Focus Mode" : "Enter Focus Mode",
      subtitle: "Distraction-free focus instrument",
      icon: React.createElement(Maximize2, { className: "w-4 h-4 text-violet-400" }),
      category: "system",
      shortcut: "⌘D",
      action: handlers.onToggleZen,
    },
    {
      id: "toggle_sound",
      title: handlers.isSoundEnabled ? "Mute Sound Effects" : "Enable Sound Effects",
      subtitle: handlers.isSoundEnabled ? "Mute tactile audio cues" : "Play subtle sound cues",
      icon: React.createElement(handlers.isSoundEnabled ? VolumeX : Volume2, { className: "w-4 h-4 text-violet-400" }),
      category: "system",
      shortcut: "⌘M",
      action: handlers.onToggleSound || (() => {}),
    },
    ...(handlers.onCycleTheme
      ? [{
          id: "cycle_theme",
          title: `Switch Theme to ${nextThemeLabel}`,
          subtitle: `Current: ${handlers.theme || "system"}`,
          icon: React.createElement(Sun, { className: "w-4 h-4 text-amber-400" }),
          category: "system" as const,
          action: handlers.onCycleTheme,
        }]
      : []),
    ...(handlers.onOpenExport
      ? [{
          id: "export_markdown",
          title: "Export Markdown",
          subtitle: "Save timeline summary to Markdown",
          icon: React.createElement(Download, { className: "w-4 h-4 text-sky-400" }),
          category: "flow" as const,
          action: handlers.onOpenExport,
        }]
      : []),
    {
      id: "toggle_incognito",
      title: handlers.isIncognito ? "Turn Off Incognito" : "Turn On Incognito",
      subtitle: handlers.isIncognito ? "Resume activity tracking" : "Pause all tracking privately",
      icon: React.createElement(Shield, { className: "w-4 h-4 text-amber-400" }),
      category: "system",
      action: handlers.onToggleIncognito,
    },
    {
      id: "soundtrack",
      title: "Focus Music",
      subtitle: "Open focus playlists or local audio",
      icon: React.createElement(Music, { className: "w-4 h-4 text-cyan-400" }),
      category: "flow",
      action: handlers.onOpenSoundtrack,
    },
    {
      id: "jump_today",
      title: "Jump to Today",
      subtitle: "Go to today's timeline",
      icon: React.createElement(Calendar, { className: "w-4 h-4 text-emerald-400" }),
      category: "navigation",
      action: handlers.onJumpToday,
    },
    ...(handlers.onToggleNotes
      ? [{
          id: "toggle_notes",
          title: handlers.isNotesView ? "Switch to Timeline" : "Open Notes",
          subtitle: handlers.isNotesView ? "Return to your daily river" : "Browse and write Markdown notes",
          icon: React.createElement(BookOpen, { className: "w-4 h-4 text-violet-400" }),
          category: "navigation" as const,
          action: handlers.onToggleNotes,
        }]
      : []),
    {
      id: "settings",
      title: "Settings",
      subtitle: "Tracking, privacy, AI, and notes folder",
      icon: React.createElement(Settings, { className: "w-4 h-4 text-zinc-400" }),
      category: "system",
      action: () => handlers.onOpenSettings(),
    },
  ];
}
