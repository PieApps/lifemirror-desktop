import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { logger } from "../utils/logger";
import { handleVaultErrorSignal, isVaultBusyError, isVaultBusyOrLockedError } from "../utils/vaultErrors";

export function useFocus() {
  const [activeIntention, setActiveIntention] = useState("");
  const [intentionInput, setIntentionInput] = useState("");

  const handleStartFocus = async (overrideIntention?: string) => {
    const target = (overrideIntention ?? intentionInput).trim();
    if (!target) return;
    try {
      await invoke("start_focus_run", { intention: target });
      setActiveIntention(target);
      setIntentionInput("");
      window.dispatchEvent(new CustomEvent("activity-data-changed"));
    } catch (e) {
      if (!handleVaultErrorSignal(e)) {
        logger.error("useFocus", "set_intention_failed");
      }
    }
  };

  const handleStopFocus = async () => {
    try {
      await invoke("complete_focus_run");
      await invoke("hide_toast").catch(() => {});
      setActiveIntention("");
      window.dispatchEvent(new CustomEvent("activity-data-changed"));
    } catch (e) {
      if (!handleVaultErrorSignal(e)) {
        logger.error("useFocus", "clear_intention_failed");
      }
    }
  };

  // Load persisted intention on mount
  const loadIntention = async () => {
    try {
      const intent = await invoke<string>("get_db_setting", { key: "active_intention" });
      if (intent && intent !== "false") {
        setActiveIntention(intent);
      }
    } catch (e) {
      if (isVaultBusyError(e)) {
        setTimeout(loadIntention, 750);
        return;
      }
      if (!handleVaultErrorSignal(e) && !isVaultBusyOrLockedError(e)) {
        logger.error("useFocus", "load_intention_failed");
      }
    }
  };

  const clearFocusCache = () => {
    setActiveIntention("");
    setIntentionInput("");
  };

  return {
    activeIntention,
    intentionInput,
    setIntentionInput,
    handleStartFocus,
    handleStopFocus,
    loadIntention,
    clearFocusCache,
  };
}
