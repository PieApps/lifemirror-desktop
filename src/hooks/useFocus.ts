import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";

export function useFocus() {
  const [activeIntention, setActiveIntention] = useState("");
  const [intentionInput, setIntentionInput] = useState("");

  const handleStartFocus = async (overrideIntention?: string) => {
    const target = (overrideIntention ?? intentionInput).trim();
    if (!target) return;
    try {
      await invoke("set_db_setting", { key: "active_intention", value: target });
      setActiveIntention(target);
      setIntentionInput("");
    } catch (err) {
      console.error(err);
    }
  };

  const handleStopFocus = async () => {
    try {
      await invoke("set_db_setting", { key: "active_intention", value: "false" });
      setActiveIntention("");
    } catch (err) {
      console.error(err);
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
      console.error("Failed to load intention:", e);
    }
  };

  return {
    activeIntention,
    intentionInput,
    setIntentionInput,
    handleStartFocus,
    handleStopFocus,
    loadIntention,
  };
}
