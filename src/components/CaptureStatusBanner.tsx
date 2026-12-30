import { useEffect, useState, useCallback } from "react";
import { invoke } from "@tauri-apps/api/core";

type CaptureHealth = "Healthy" | "Degraded" | "Unavailable" | "PermissionRequired";

interface CaptureStatus {
  state: CaptureHealth;
  active_backend: string | null;
  preferred_backend: string;
  session_type: string;
  desktop: string;
  reason: string | null;
  partial: boolean;
}

export function CaptureStatusBanner() {
  const [status, setStatus] = useState<CaptureStatus | null>(null);
  const [phase, setPhase] = useState<"idle" | "working" | "needs_relogin" | "enabled" | "error">("idle");
  const [logoutError, setLogoutError] = useState(false);
  const [dismissed, setDismissed] = useState(false);

  const refresh = useCallback(async () => {
    try {
      const next = await invoke<CaptureStatus>("get_capture_status");
      setStatus(next);
      if (next.state === "Healthy") {
        setPhase((prev) => (prev === "working" ? "enabled" : prev === "enabled" ? "enabled" : "idle"));
      } else if (next.reason === "gnome_extension_pending_relogin") {
        setPhase((prev) => (prev === "enabled" ? prev : "needs_relogin"));
      }
    } catch {
      // Ignore transient IPC errors
    }
  }, []);

  // Fetch once on mount; only keep polling while capture is not Healthy.
  useEffect(() => {
    refresh();
  }, [refresh]);

  useEffect(() => {
    if (status?.state === "Healthy") {
      return;
    }
    const id = window.setInterval(refresh, 5000);
    return () => window.clearInterval(id);
  }, [status?.state, refresh]);

  // Auto-hide the green confirmation banner after 2.5 seconds.
  useEffect(() => {
    if (phase !== "enabled") {
      return;
    }
    const timer = window.setTimeout(() => setPhase("idle"), 2500);
    return () => window.clearTimeout(timer);
  }, [phase]);

  if (!status || status.state === "Healthy") {
    if (phase === "enabled") {
      return (
        <div className="bg-emerald-500/10 border-b border-emerald-500/20 text-emerald-700 dark:text-emerald-300 px-4 py-2 text-sm flex items-center justify-center gap-2">
          <span className="font-medium">Window tracking is on</span>
        </div>
      );
    }
    return null;
  }

  const isGnomeIssue =
    status.reason === "gnome_extension_missing" ||
    status.reason === "gnome_extension_pending_relogin";

  if (!isGnomeIssue) {
    return null;
  }

  const handleEnable = async () => {
    setPhase("working");
    setLogoutError(false);
    try {
      const result = await invoke<string>("enable_gnome_window_extension");
      if (result === "enabled") {
        setPhase("enabled");
        await refresh();
      } else {
        setPhase("needs_relogin");
      }
    } catch {
      setPhase("error");
    }
  };

  const handleLogout = async () => {
    setLogoutError(false);
    try {
      await invoke("trigger_gnome_logout");
    } catch {
      setLogoutError(true);
    }
  };

  if (dismissed) {
    return (
      <div className="bg-amber-500/10 border-b border-amber-500/20 text-amber-700 dark:text-amber-300 px-4 py-1.5 text-xs flex items-center justify-between gap-3">
        <span>Browser tabs are still tracking. Only desktop app titles are paused.</span>
        <button
          type="button"
          onClick={() => setDismissed(false)}
          className="font-semibold underline hover:opacity-80 whitespace-nowrap"
        >
          Finish setup
        </button>
      </div>
    );
  }

  if (phase === "needs_relogin" || status.reason === "gnome_extension_pending_relogin") {
    return (
      <div className="bg-amber-500/10 border-b border-amber-500/20 text-amber-700 dark:text-amber-300 px-4 py-3 text-sm flex flex-wrap items-center justify-between gap-3">
        <div>
          <p className="font-semibold">Almost done — sign out once to finish</p>
          <p className="text-xs opacity-90">
            {logoutError
              ? "Could not open the sign-out dialog. Please sign out from the top-right system menu."
              : "LifeMirror will finish turning on automatically when you sign back in."}
          </p>
        </div>
        <div className="flex items-center gap-3">
          <button
            type="button"
            onClick={handleLogout}
            className="px-3.5 py-1.5 bg-amber-500/20 hover:bg-amber-500/30 text-amber-800 dark:text-amber-200 font-medium rounded-lg text-sm transition-colors border border-amber-500/30"
          >
            Sign Out Now
          </button>
          <button
            type="button"
            onClick={() => setDismissed(true)}
            className="text-xs opacity-80 hover:opacity-100 underline"
          >
            I'll do it later
          </button>
        </div>
      </div>
    );
  }

  return (
    <div className="bg-amber-500/10 border-b border-amber-500/20 text-amber-700 dark:text-amber-300 px-4 py-3 text-sm flex flex-wrap items-center justify-between gap-3">
      <div>
        <p className="font-semibold">Window tracking is paused</p>
        <p className="text-xs opacity-90">
          {phase === "error"
            ? "Could not turn on the helper automatically. Please try again."
            : "Ubuntu needs a one-time helper to see active apps. Browser tabs still track."}
        </p>
      </div>
      <div className="flex items-center gap-3">
        <button
          type="button"
          onClick={handleEnable}
          disabled={phase === "working"}
          className="px-3.5 py-1.5 bg-amber-500/20 hover:bg-amber-500/30 text-amber-800 dark:text-amber-200 font-medium rounded-lg text-sm transition-colors border border-amber-500/30 disabled:opacity-60"
        >
          {phase === "working" ? "Enabling..." : "Enable Window Tracking"}
        </button>
        <button
          type="button"
          onClick={() => setDismissed(true)}
          className="text-xs opacity-80 hover:opacity-100 underline"
        >
          Later
        </button>
      </div>
    </div>
  );
}
