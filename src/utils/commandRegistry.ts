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
  VolumeX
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
  isZenMode?: boolean;
  isIncognito?: boolean;
  isSoundEnabled?: boolean;
}): QuickCommand[] {
  return [
    {
      id: "epilogue",
      title: "Daily Review",
      subtitle: "Review today's highlights and save a summary",
      icon: React.createElement(Sunset, { className: "w-4 h-4 text-amber-400" }),
      category: "flow",
      action: handlers.onOpenEpilogue,
    },
    {
      id: "prelude",
      title: "Set Daily Goal",
      subtitle: "Choose your main focus for today",
      icon: React.createElement(Sunrise, { className: "w-4 h-4 text-rose-400" }),
      category: "flow",
      action: handlers.onOpenPrelude,
    },
    {
      id: "toggle_sound",
      title: handlers.isSoundEnabled ? "Mute Sound Effects" : "Enable Sound Effects",
      subtitle: handlers.isSoundEnabled ? "Mute UI sounds" : "Play subtle sound feedback",
      icon: React.createElement(handlers.isSoundEnabled ? VolumeX : Volume2, { className: "w-4 h-4 text-violet-400" }),
      category: "system",
      shortcut: "⌘M",
      action: handlers.onToggleSound || (() => {}),
    },
    {
      id: "toggle_zen",
      title: handlers.isZenMode ? "Exit Focus Mode" : "Enter Focus Mode",
      subtitle: "Distraction-free full-screen timeline",
      icon: React.createElement(Maximize2, { className: "w-4 h-4 text-violet-400" }),
      category: "system",
      shortcut: "⌘D",
      action: handlers.onToggleZen,
    },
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
