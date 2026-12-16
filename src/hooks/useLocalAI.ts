import { useState, useEffect, useRef, useCallback } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { ActivityNode, SubSessionEvent, ChatMessage, DailySummary } from "../types";
import { logger } from "../utils/logger";
import { handleVaultErrorSignal, isVaultBusyError, isVaultBusyOrLockedError } from "../utils/vaultErrors";

// ─── Helpers ────────────────────────────────────────────────

export const formatDurationForAI = (seconds: number) => {
  if (seconds < 60) return `${Math.floor(seconds)} seconds`;
  const mins = Math.floor(seconds / 60);
  const hrs = Math.floor(mins / 60);
  if (hrs > 0) {
    const remainingMins = mins % 60;
    return remainingMins > 0 ? `${hrs}h ${remainingMins}m` : `${hrs}h`;
  }
  return `${mins}m`;
};

// ─── Hook ───────────────────────────────────────────────────

interface UseLocalAIOptions {
  aiUrl: string;
  aiModel: string;
  aiMode?: "local" | "cloud" | "off";
  cloudModel?: string;
  excludedDomains?: { domain: string }[];
  isIncognito: boolean;
  selectedDate: string;
  viewMode: "daily" | "weekly" | "monthly";

  // Data sources for context
  activities: ActivityNode[];
  subSessionEvents: SubSessionEvent[];
  weeklySummaries: DailySummary[];
  monthlySummaries: DailySummary[];

  // Chat message state managed in useActivityData
  chatMessages: ChatMessage[];
  setChatMessages: (msgs: ChatMessage[] | ((prev: ChatMessage[]) => ChatMessage[])) => void;

  // Period label for chat context banner
  getPeriodLabel: () => string;
}

export function useLocalAI({
  aiUrl,
  aiModel,
  aiMode = "local",
  cloudModel = "llama-3.3-70b-versatile",
  excludedDomains = [],
  isIncognito,
  selectedDate,
  viewMode,
  activities,
  subSessionEvents,
  weeklySummaries,
  monthlySummaries,
  setChatMessages,
}: UseLocalAIOptions) {
  const [aiReflection, setAiReflection] = useState("");
  const [aiLoading, setAiLoading] = useState(false);
  const [activeAiTab, setActiveAiTab] = useState<"reflection" | "chat">("reflection");
  const [chatInput, setChatInput] = useState("");
  const [chatLoading, setChatLoading] = useState(false);
  const [chatSuggestions, setChatSuggestions] = useState<string[]>([]);
  const [loadingSuggestions, setLoadingSuggestions] = useState(false);
  const [volatileChatHistory, setVolatileChatHistory] = useState<ChatMessage[]>([]);

  const abortControllerRef = useRef<AbortController | null>(null);
  const reflectionInFlightRef = useRef(false);
  const chatInFlightRef = useRef(false);
  const suggestionsInFlightRef = useRef(false);
  const isIncognitoRef = useRef(isIncognito);

  useEffect(() => {
    isIncognitoRef.current = isIncognito;
    if (isIncognito) {
      abortControllerRef.current?.abort();
    }
  }, [isIncognito]);

  useEffect(() => {
    return () => {
      abortControllerRef.current?.abort();
    };
  }, []);

  const debugLog = (_msg: string) => {
    if (import.meta.env.DEV && !isIncognitoRef.current) {
      logger.debug("useLocalAI", "ai_flow_event");
    }
  };

  // Load saved reflection on mount
  const loadReflection = async () => {
    try {
      const reflection = await invoke<string>("get_db_setting", { key: "last_ai_reflection" });
      if (reflection && reflection !== "false") setAiReflection(reflection);
    } catch (e) {
      if (isVaultBusyError(e)) {
        setTimeout(loadReflection, 750);
        return;
      }
      if (!handleVaultErrorSignal(e) && !isVaultBusyOrLockedError(e)) {
        logger.error("useLocalAI", "load_reflection_failed");
      }
    }
  };

  const clearAICache = useCallback(() => {
    abortControllerRef.current?.abort();
    abortControllerRef.current = null;
    reflectionInFlightRef.current = false;
    chatInFlightRef.current = false;
    suggestionsInFlightRef.current = false;
    setAiReflection("");
    setAiLoading(false);
    setChatInput("");
    setChatLoading(false);
    setChatSuggestions([]);
    setLoadingSuggestions(false);
    setVolatileChatHistory([]);
  }, []);

  // ─── Context Rollup ────────────────────────────────────

  const compileContextRollup = (): string => {
    // Filter out incognito and excluded domains to prevent privacy leaks
    const safeActivities = activities.filter(node => {
      if (isIncognito || node.app_name === "Incognito") return false;
      if (excludedDomains && excludedDomains.some(ex => 
        (node.domain_tag && node.domain_tag.toLowerCase().includes(ex.domain.toLowerCase())) || 
        (node.window_title && node.window_title.toLowerCase().includes(ex.domain.toLowerCase())) ||
        (node.app_name && node.app_name.toLowerCase().includes(ex.domain.toLowerCase()))
      )) {
        return false;
      }
      return true;
    });

    const safeSubSessions = subSessionEvents.filter(e => {
      if (isIncognito) return false;
      if (excludedDomains && excludedDomains.some(ex => 
        (e.context_tag && e.context_tag.toLowerCase().includes(ex.domain.toLowerCase())) ||
        (e.title && e.title.toLowerCase().includes(ex.domain.toLowerCase()))
      )) {
        return false;
      }
      return true;
    });

    if (viewMode === "daily") {
      if (safeActivities.length === 0) {
        return "No activity logs recorded for this day.";
      }

      const appDurations: Record<string, number> = {};
      safeActivities.forEach((node) => {
        appDurations[node.app_name] = (appDurations[node.app_name] || 0) + node.duration;
      });

      const topApps = Object.entries(appDurations)
        .sort((a, b) => b[1] - a[1])
        .slice(0, 15)
        .map(([app, duration]) => `- ${app}: ${formatDurationForAI(duration)}`)
        .join("\n");

      const chronologicalFocus = [...safeActivities].slice(0, 50).reverse();
      const recentFocus = chronologicalFocus
        .map((node) => {
          const time = new Date(node.start_time).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
          const noteText = node.notes ? ` (User Journal: "${node.notes}")` : "";
          return `[${time}] ${node.app_name} (${formatDurationForAI(node.duration)}) - "${node.window_title}"${noteText}`;
        })
        .join("\n");
        
      const chronologicalSubSessions = [...safeSubSessions].slice(0, 50).reverse();
      const recentSubSessions = chronologicalSubSessions.length > 0 
        ? "\n\nDetailed Browser Tab Switching Events:\n" + chronologicalSubSessions
            .map((e) => {
              const noteText = e.metadata ? ` (Context: ${e.metadata})` : "";
              return `[${new Date(e.timestamp).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}] Switch to tab: "${e.title}" (${e.context_tag || 'Unknown domain'})${noteText}`;
            })
            .join("\n")
        : "";

      return `Selected Date: ${selectedDate}\n\nTop Applications by Duration:\n${topApps}\n\nChronological Focus Transitions:\n${recentFocus}${recentSubSessions}`;
    } else if (viewMode === "weekly") {
      const safeWeeklySummaries = weeklySummaries.filter(sum => {
        if (isIncognito || sum.app_name === "Incognito") return false;
        if (excludedDomains && excludedDomains.some(ex => 
          sum.app_name.toLowerCase().includes(ex.domain.toLowerCase())
        )) {
          return false;
        }
        return true;
      });

      if (safeWeeklySummaries.length === 0) {
        return "No activity summary recorded for this week.";
      }
      const appDurations: Record<string, number> = {};
      safeWeeklySummaries.forEach((sum) => {
        appDurations[sum.app_name] = (appDurations[sum.app_name] || 0) + sum.total_duration;
      });
      const topApps = Object.entries(appDurations)
        .sort((a, b) => b[1] - a[1])
        .slice(0, 15)
        .map(([app, duration]) => `- ${app}: ${formatDurationForAI(duration)}`)
        .join("\n");
        
      const dates = Array.from(new Set(safeWeeklySummaries.map(s => s.date))).sort();
      const dailyBreakdown = dates.map(dateStr => {
        const daySums = safeWeeklySummaries.filter(s => s.date === dateStr);
        const top5 = [...daySums].sort((a,b) => b.total_duration - a.total_duration).slice(0, 5);
        const total = daySums.reduce((acc, s) => acc + s.total_duration, 0);
        return `${dateStr} (Total Focus: ${formatDurationForAI(total)}):\n` + 
               top5.map(s => `  - ${s.app_name}: ${formatDurationForAI(s.total_duration)}`).join("\n");
      }).join("\n\n");
      
      return `Selected Period: Week of ${selectedDate}\n\nTop Applications This Week:\n${topApps}\n\nDaily Breakdown (To compute averages/trends):\n${dailyBreakdown}`;
    } else {
      const safeMonthlySummaries = monthlySummaries.filter(sum => {
        if (isIncognito || sum.app_name === "Incognito") return false;
        if (excludedDomains && excludedDomains.some(ex => 
          sum.app_name.toLowerCase().includes(ex.domain.toLowerCase())
        )) {
          return false;
        }
        return true;
      });

      if (safeMonthlySummaries.length === 0) {
        return "No activity summary recorded for this month.";
      }
      const appDurations: Record<string, number> = {};
      safeMonthlySummaries.forEach((sum) => {
        appDurations[sum.app_name] = (appDurations[sum.app_name] || 0) + sum.total_duration;
      });
      
      const uniqueDays = new Set(safeMonthlySummaries.map(s => s.date)).size || 1;
      const topApps = Object.entries(appDurations)
        .sort((a, b) => b[1] - a[1])
        .slice(0, 20)
        .map(([app, duration]) => `- ${app}: ${formatDurationForAI(duration)} (Daily Avg: ${formatDurationForAI(duration / uniqueDays)})`)
        .join("\n");
        
      return `Selected Period: Month of ${selectedDate.substring(0, 7)}\n\nTop Applications This Month:\n${topApps}`;
    }
  };

  const compileMessagesForAI = (history: ChatMessage[]): { role: string; content: string }[] => {
    const systemContent = `You are a helpful local productivity AI companion for the LifeMirror desktop application.
You have access to the user's activity log summary for the currently selected period.
Use these logs to answer user questions about their focus, time spent, or productivity if relevant. If they ask about unrelated topics, answer them normally.
Always be concise, supportive, and friendly.

${compileContextRollup()}`;

    const systemMessage = {
      role: "system",
      content: systemContent,
    };

    const slidingWindow = history.slice(-6).map((msg) => ({
      role: msg.role,
      content: msg.content,
    }));

    return [systemMessage, ...slidingWindow];
  };

  // ─── Reflection ────────────────────────────────────────

  const generateAIReflection = async () => {
    if (reflectionInFlightRef.current || aiLoading) return;

    if (aiMode === "off") {
      setAiReflection("AI is currently turned off. You can enable On-Device or Online AI in Settings.");
      return;
    }

    // Filter out incognito sessions and excluded domains
    const safeActivities = activities.filter(node => {
      if (isIncognito || node.app_name === "Incognito") return false;
      if (excludedDomains && excludedDomains.some(ex => 
        (node.domain_tag && node.domain_tag.toLowerCase().includes(ex.domain.toLowerCase())) || 
        (node.window_title && node.window_title.toLowerCase().includes(ex.domain.toLowerCase())) ||
        (node.app_name && node.app_name.toLowerCase().includes(ex.domain.toLowerCase()))
      )) {
        return false;
      }
      return true;
    });

    if (safeActivities.length === 0) {
      setAiReflection("No non-incognito activity logs recorded to reflect on.");
      return;
    }

    if (aiMode === "local" && (!aiUrl || aiUrl === "false" || !aiModel || aiModel === "false")) {
      setAiReflection("On-Device AI is not configured. Please check your settings.");
      return;
    }

    reflectionInFlightRef.current = true;
    setAiLoading(true);
    setAiReflection("");
    
    try {
      // Just-In-Time (JIT) memory indexing only in Local mode (never in Cloud mode)
      if (aiMode === "local") {
        invoke("sync_day_memories", { date: selectedDate }).catch(() => {
          logger.debug("useLocalAI", "jit_memory_sync_notice");
        });
      }

      const summaryText = safeActivities.slice(0, 10).map(node => 
        `- App: ${node.app_name}, Session Title: ${node.window_title}, Spent: ${formatDurationForAI(node.duration)}`
      ).join("\n");

      const prompt = `You are a personal productivity coach. Below is a log of my recent desktop focus events. Provide exactly 3 specific, data-driven insights about my productivity. Each must include a concrete number from the logs. Format: one short sentence per insight, each on its own line. Be direct and specific. Examples of good insights:
- "Chrome stole 41 minutes today."
- "61% of your distractions came from YouTube."
- "Your longest uninterrupted coding session was 52 minutes."
Do NOT write generic advice. Only reference what actually happened.

Logs:
${summaryText}

Insights (exactly 3 lines):`;

      if (aiMode === "cloud") {
        const result = await invoke<string>("run_cloud_ai_completion", { prompt });
        const tagged = `[Cloud: ${cloudModel || 'AI'}]\n\n${result.trim()}`;
        setAiReflection(tagged);
        return;
      }

      // Local Ollama flow
      const response = await fetch(`${aiUrl}/api/generate`, {
        method: 'POST',
        headers: {
          'Content-Type': 'application/json',
        },
        body: JSON.stringify({
          model: aiModel,
          prompt: prompt,
          stream: false
        })
      });

      if (!response.ok) {
        let errorMsg = `status ${response.status}`;
        try {
          const errData = await response.json();
          if (errData && errData.error) {
            errorMsg = errData.error;
          }
        } catch (_) {}
        throw new Error(errorMsg);
      }

      const data = await response.json();
      const tagged = `[Local: ${aiModel}]\n\n${data.response || "No response received."}`;
      setAiReflection(tagged);
    } catch (err: any) {
      logger.error("useLocalAI", "generate_reflection_failed");
      if (aiMode === "cloud") {
        setAiReflection(`Cloud AI reflection failed: ${err.message || err}. Check your API key and network connection in Settings.`);
      } else {
        setAiReflection(`Mindfulness engine failed: ${err.message || err}. Check that Ollama is running locally (${aiUrl}) and that you ran 'ollama pull ${aiModel}' first.`);
      }
    } finally {
      reflectionInFlightRef.current = false;
      setAiLoading(false);
    }
  };

  // ─── Chat ──────────────────────────────────────────────



  const handleGenerateSuggestions = async () => {
    if (suggestionsInFlightRef.current || loadingSuggestions) return;
    if (aiMode === "off") return;
    if (aiMode === "local" && (!aiUrl || aiUrl === "false" || !aiModel || aiModel === "false")) return;
    suggestionsInFlightRef.current = true;
    setLoadingSuggestions(true);
    try {
      const suggestions = await invoke<string[]>("generate_chat_suggestions");
      setChatSuggestions(suggestions);
    } catch (e) {
      logger.error("useLocalAI", "generate_chat_suggestions_failed");
    } finally {
      suggestionsInFlightRef.current = false;
      setLoadingSuggestions(false);
    }
  };

  useEffect(() => {
    if (activeAiTab !== "chat") {
      setChatSuggestions([]);
    }
  }, [activeAiTab]);

  // Reset on date/incognito change
  useEffect(() => {
    abortControllerRef.current?.abort();
    setVolatileChatHistory([]);
    setChatInput("");
    setChatLoading(false);
  }, [selectedDate, isIncognito]);

  const handleSendChat = async (overrideText?: string) => {
    debugLog("[DEBUG Chat Flow] Starting chat request");

    const textToSend = (overrideText || chatInput).trim();
    if (!textToSend || chatLoading || chatInFlightRef.current) {
      debugLog("[DEBUG Chat Flow] Skipping request because text is empty or already loading.");
      return;
    }

    if (
      aiMode === "local" &&
      (!aiUrl || aiUrl === "false" || aiUrl === "disabled" || !aiModel || aiModel === "false" || aiModel === "disabled")
    ) {
      debugLog("[DEBUG Chat Flow] Skipping request because Local AI is disabled or incomplete.");
      const errMsg = "AI engine is disabled or configuration is incomplete.";
      if (isIncognito) {
        setVolatileChatHistory(prev => [
          ...prev, 
          { date: selectedDate, role: "user", content: textToSend, timestamp: new Date().toISOString() },
          { date: selectedDate, role: "assistant", content: errMsg, timestamp: new Date().toISOString() }
        ]);
      } else {
        setChatMessages(prev => [
          ...prev, 
          { date: selectedDate, role: "user", content: textToSend, timestamp: new Date().toISOString() },
          { date: selectedDate, role: "assistant", content: errMsg, timestamp: new Date().toISOString() }
        ]);
      }
      return;
    }

    debugLog(`[DEBUG Chat Flow] Preparing to send request. Mode: ${aiMode}`);

    // On-Demand JIT memory sync only in Local mode (never in Cloud mode)
    if (aiMode === "local") {
      invoke("sync_day_memories", { date: selectedDate }).catch(() => {
        logger.debug("useLocalAI", "jit_chat_sync_notice");
      });
    }

    chatInFlightRef.current = true;
    setChatLoading(true);
    setChatInput("");
    abortControllerRef.current?.abort();
    abortControllerRef.current = new AbortController();

    const timestamp = new Date().toISOString();
    let currentHistory: ChatMessage[] = [];

    if (isIncognito) {
      const updatedHistory: ChatMessage[] = [
        ...volatileChatHistory,
        { date: selectedDate, role: "user", content: textToSend, timestamp }
      ];
      setVolatileChatHistory([
        ...updatedHistory,
        { date: selectedDate, role: "assistant", content: "", timestamp: new Date().toISOString() }
      ]);
      currentHistory = updatedHistory;
    } else {
      try {
        await invoke("add_chat_message", { date: selectedDate, role: "user", content: textToSend });
        const history = await invoke<ChatMessage[]>("get_chat_history", { date: selectedDate });
        setChatMessages([
          ...history,
          { date: selectedDate, role: "assistant", content: "", timestamp: new Date().toISOString() }
        ]);
        currentHistory = history;
      } catch {
        logger.error("useLocalAI", "save_user_chat_message_failed");
        chatInFlightRef.current = false;
        setChatLoading(false);
        return;
      }
    }



    if (aiMode === "off") {
      const offNotice = "AI reflections and chat are currently turned off. You can enable On-Device or Online AI in Settings.";
      if (isIncognito) {
        setVolatileChatHistory(prev => {
          const next = [...prev];
          if (next.length > 0) next[next.length - 1].content = offNotice;
          return next;
        });
      } else {
        setChatMessages(prev => {
          const next = [...prev];
          if (next.length > 0) next[next.length - 1].content = offNotice;
          return next;
        });
      }
      chatInFlightRef.current = false;
      setChatLoading(false);
      return;
    }

    try {
      debugLog("[DEBUG Chat Flow] Compiling messages for context...");
      const systemContext = compileMessagesForAI(currentHistory);
      debugLog(`[DEBUG Chat Flow] Context generated with ${systemContext.length} messages.`);

      if (aiMode === "cloud") {
        try {
          const fullPrompt = systemContext.map(m => `[${m.role.toUpperCase()}]: ${m.content}`).join("\n\n");
          const reply = await invoke<string>("run_cloud_ai_completion", { prompt: fullPrompt });
          const replyWithTag = `[Cloud: ${cloudModel || 'AI'}]\n\n${reply.trim()}`;

          if (isIncognito || isIncognitoRef.current) {
            setVolatileChatHistory(prev => {
              const next = [...prev];
              if (next.length > 0) next[next.length - 1].content = replyWithTag;
              return next;
            });
          } else {
            setChatMessages(prev => {
              const next = [...prev];
              if (next.length > 0) next[next.length - 1].content = replyWithTag;
              return next;
            });
            invoke("add_chat_message", { date: selectedDate, role: "assistant", content: replyWithTag }).catch(() => logger.error("useLocalAI", "save_cloud_chat_reply_failed"));
          }
        } catch (err: any) {
          logger.error("useLocalAI", "cloud_chat_error");
          const errMsg = `Cloud AI error: ${err.message || err}`;
          if (isIncognito) {
            setVolatileChatHistory(prev => {
              const next = [...prev];
              if (next.length > 0) next[next.length - 1].content = errMsg;
              return next;
            });
          } else {
            setChatMessages(prev => {
              const next = [...prev];
              if (next.length > 0) next[next.length - 1].content = errMsg;
              return next;
            });
          }
        } finally {
          chatInFlightRef.current = false;
          setChatLoading(false);
        }
        return;
      }

      debugLog("[DEBUG Chat Flow] Executing local fetch request");
      const response = await fetch(`${aiUrl}/api/chat`, {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
        },
        body: JSON.stringify({
          model: aiModel,
          messages: systemContext,
          stream: true,
          options: {
            num_ctx: 4096
          }
        }),
        signal: abortControllerRef.current.signal,
      });

      debugLog(`[DEBUG Chat Flow] Fetch response received. Status: ${response.status}`);

      if (!response.ok) {
        let errorMsg = `HTTP status ${response.status}`;
        try {
          const errData = await response.json();
          if (errData && errData.error) {
            errorMsg = errData.error;
          }
        } catch (_) {}
        throw new Error(errorMsg);
      }

      const contentType = response.headers.get("content-type") || "";
      if (contentType.includes("text/html")) {
        throw new Error("Received HTML response. Ensure the AI server URL is correct.");
      }

      if (!response.body) {
        debugLog("[DEBUG Chat Flow] Error: Response body is null.");
        throw new Error("No response body received from AI server.");
      }

      debugLog("[DEBUG Chat Flow] Starting to read response stream.");
      const reader = response.body.getReader();
      const decoder = new TextDecoder();
      let buffer = "";
      let accumulatedResponse = "";
      let chunkCount = 0;

      while (true) {
        const { value, done } = await reader.read();
        if (done) {
          debugLog("[DEBUG Chat Flow] Stream reading completed.");
          break;
        }

        chunkCount++;
        if (chunkCount === 1) {
          debugLog("[DEBUG Chat Flow] First data chunk received from stream.");
        }

        buffer += decoder.decode(value, { stream: true });
        const lines = buffer.split("\n");
        buffer = lines.pop() || "";

        for (const line of lines) {
          if (line.trim() === "") continue;
          try {
            const parsed = JSON.parse(line);
            const textChunk = parsed.message?.content || "";
            accumulatedResponse += textChunk;

            if (isIncognito) {
              setVolatileChatHistory(prev => {
                const next = [...prev];
                if (next.length > 0) {
                  next[next.length - 1] = {
                    ...next[next.length - 1],
                    content: accumulatedResponse,
                  };
                }
                return next;
              });
            } else {
              setChatMessages(prev => {
                const next = [...prev];
                if (next.length > 0) {
                  next[next.length - 1] = {
                    ...next[next.length - 1],
                    content: accumulatedResponse,
                  };
                }
                return next;
              });
            }
          } catch (jsonErr) {
            logger.warn("useLocalAI", "parse_stream_chunk_failed");
          }
        }
      }

      // Finalize non-incognito message in SQLite (re-check live ref in case Incognito activated mid-stream)
      if (!isIncognito && !isIncognitoRef.current) {
        debugLog("[DEBUG Chat Flow] Finalizing message to local database.");
        await invoke("add_chat_message", { date: selectedDate, role: "assistant", content: accumulatedResponse });
        const finalizedHistory = await invoke<ChatMessage[]>("get_chat_history", { date: selectedDate });
        setChatMessages(finalizedHistory);
      }
      debugLog("[DEBUG Chat Flow] Chat request finished successfully.");
    } catch (err: any) {
      debugLog(`[DEBUG Chat Flow] Caught error during request: ${err.message || err}`);
      if (err.name === "AbortError") {
        logger.info("useLocalAI", "chat_stream_aborted");
        return;
      }
      logger.error("useLocalAI", "chat_stream_failed");
      const errText = `Failed to get response: ${err.message || err}. Ensure AI engine is running at ${aiUrl} and '${aiModel}' model is pulled.`;
      
      if (isIncognito) {
        setVolatileChatHistory(prev => {
          const next = [...prev];
          if (next.length > 0) {
            next[next.length - 1] = {
              ...next[next.length - 1],
              content: errText,
            };
          }
          return next;
        });
      } else {
        setChatMessages(prev => {
          const next = [...prev];
          if (next.length > 0) {
            next[next.length - 1] = {
              ...next[next.length - 1],
              content: errText,
            };
          }
          return next;
        });
      }
    } finally {
      chatInFlightRef.current = false;
      setChatLoading(false);
      abortControllerRef.current = null;

    }
  };

  const clearChat = async () => {
    abortControllerRef.current?.abort();
    setChatLoading(false);
    
    if (isIncognito) {
      setVolatileChatHistory([]);
    } else {
      try {
        await invoke("clear_chat_history", { date: selectedDate });
        setChatMessages([]);
      } catch (err) {
        logger.error("useLocalAI", "clear_chat_history_failed");
      }
    }
  };

  return {
    // Reflection
    aiReflection,
    aiLoading,
    generateAIReflection,
    loadReflection,

    // Chat
    activeAiTab,
    setActiveAiTab,
    chatInput,
    setChatInput,
    chatLoading,
    chatSuggestions,
    loadingSuggestions,
    volatileChatHistory,
    handleSendChat,
    handleGenerateSuggestions,
    clearChat,

    // Context (exposed for potential reuse)
    compileContextRollup,
    clearAICache,
  };
}
