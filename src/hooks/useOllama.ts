import { useState, useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { ActivityNode, SubSessionEvent, ChatMessage, DailySummary } from "../types";
import { logger } from "../utils/logger";
import { isVaultBusyError, isVaultBusyOrLockedError } from "../utils/vaultErrors";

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

interface UseOllamaOptions {
  ollamaUrl: string;
  ollamaModel: string;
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

export function useOllama({
  ollamaUrl,
  ollamaModel,
  isIncognito,
  selectedDate,
  viewMode,
  activities,
  subSessionEvents,
  weeklySummaries,
  monthlySummaries,
  chatMessages,
  setChatMessages,
}: UseOllamaOptions) {
  const [aiReflection, setAiReflection] = useState("");
  const [aiLoading, setAiLoading] = useState(false);
  const [activeAiTab, setActiveAiTab] = useState<"reflection" | "chat">("reflection");
  const [chatInput, setChatInput] = useState("");
  const [chatLoading, setChatLoading] = useState(false);
  const [chatSuggestions, setChatSuggestions] = useState<string[]>([]);
  const [loadingSuggestions, setLoadingSuggestions] = useState(false);
  const [volatileChatHistory, setVolatileChatHistory] = useState<ChatMessage[]>([]);

  const abortControllerRef = useRef<AbortController | null>(null);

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
      if (!isVaultBusyOrLockedError(e)) {
        logger.error("useOllama", "load_reflection_failed");
      }
    }
  };

  // ─── Context Rollup ────────────────────────────────────

  const compileContextRollup = (): string => {
    if (viewMode === "daily") {
      if (activities.length === 0) {
        return "No activity logs recorded for this day.";
      }

      const appDurations: Record<string, number> = {};
      activities.forEach((node) => {
        appDurations[node.app_name] = (appDurations[node.app_name] || 0) + node.duration;
      });

      const topApps = Object.entries(appDurations)
        .sort((a, b) => b[1] - a[1])
        .slice(0, 15)
        .map(([app, duration]) => `- ${app}: ${formatDurationForAI(duration)}`)
        .join("\n");

      const chronologicalFocus = [...activities].slice(0, 50).reverse();
      const recentFocus = chronologicalFocus
        .map((node) => {
          const time = new Date(node.start_time).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
          const noteText = node.notes ? ` (User Journal: "${node.notes}")` : "";
          return `[${time}] ${node.app_name} (${formatDurationForAI(node.duration)}) - "${node.window_title}"${noteText}`;
        })
        .join("\n");
        
      const chronologicalSubSessions = [...subSessionEvents].slice(0, 50).reverse();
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
      if (weeklySummaries.length === 0) {
        return "No activity summary recorded for this week.";
      }
      const appDurations: Record<string, number> = {};
      weeklySummaries.forEach((sum) => {
        appDurations[sum.app_name] = (appDurations[sum.app_name] || 0) + sum.total_duration;
      });
      const topApps = Object.entries(appDurations)
        .sort((a, b) => b[1] - a[1])
        .slice(0, 15)
        .map(([app, duration]) => `- ${app}: ${formatDurationForAI(duration)}`)
        .join("\n");
        
      const dates = Array.from(new Set(weeklySummaries.map(s => s.date))).sort();
      const dailyBreakdown = dates.map(dateStr => {
        const daySums = weeklySummaries.filter(s => s.date === dateStr);
        const top5 = [...daySums].sort((a,b) => b.total_duration - a.total_duration).slice(0, 5);
        const total = daySums.reduce((acc, s) => acc + s.total_duration, 0);
        return `${dateStr} (Total Focus: ${formatDurationForAI(total)}):\n` + 
               top5.map(s => `  - ${s.app_name}: ${formatDurationForAI(s.total_duration)}`).join("\n");
      }).join("\n\n");
      
      return `Selected Period: Week of ${selectedDate}\n\nTop Applications This Week:\n${topApps}\n\nDaily Breakdown (To compute averages/trends):\n${dailyBreakdown}`;
    } else {
      if (monthlySummaries.length === 0) {
        return "No activity summary recorded for this month.";
      }
      const appDurations: Record<string, number> = {};
      monthlySummaries.forEach((sum) => {
        appDurations[sum.app_name] = (appDurations[sum.app_name] || 0) + sum.total_duration;
      });
      
      const uniqueDays = new Set(monthlySummaries.map(s => s.date)).size || 1;
      const topApps = Object.entries(appDurations)
        .sort((a, b) => b[1] - a[1])
        .slice(0, 20)
        .map(([app, duration]) => `- ${app}: ${formatDurationForAI(duration)} (Daily Avg: ${formatDurationForAI(duration / uniqueDays)})`)
        .join("\n");
        
      return `Selected Period: Month of ${selectedDate.substring(0, 7)}\n\nTop Applications This Month:\n${topApps}`;
    }
  };

  const compileMessagesForOllama = (history: ChatMessage[]): { role: string; content: string }[] => {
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
    if (activities.length === 0) {
      setAiReflection("No activity nodes recorded to reflect on.");
      return;
    }

    if (!ollamaUrl || ollamaUrl === "false" || !ollamaModel || ollamaModel === "false") {
      setAiReflection("Ollama is disabled or the configuration is incomplete.");
      return;
    }

    setAiLoading(true);
    setAiReflection("");
    
    try {
      const summaryText = activities.slice(0, 10).map(node => 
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

      const response = await fetch(`${ollamaUrl}/api/generate`, {
        method: 'POST',
        headers: {
          'Content-Type': 'application/json',
        },
        body: JSON.stringify({
          model: ollamaModel,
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
      setAiReflection(data.response || "No response received.");
    } catch (err: any) {
      logger.error("useOllama", "generate_reflection_failed");
      setAiReflection(`Mindfulness engine failed: ${err.message || err}. Check that Ollama is running locally (${ollamaUrl}) and that you ran 'ollama pull ${ollamaModel}' first.`);
    } finally {
      setAiLoading(false);
    }
  };

  // ─── Chat ──────────────────────────────────────────────

  const scrollToBottom = () => {
    setTimeout(() => {
      const container = document.getElementById("chat-messages-container");
      if (container) {
        container.scrollTop = container.scrollHeight;
      }
    }, 50);
  };

  useEffect(() => {
    scrollToBottom();
  }, [chatMessages, volatileChatHistory]);

  const handleGenerateSuggestions = async () => {
    if (!ollamaUrl || ollamaUrl === "false" || !ollamaModel || ollamaModel === "false") return;
    setLoadingSuggestions(true);
    try {
      const suggestions = await invoke<string[]>("generate_chat_suggestions");
      setChatSuggestions(suggestions);
    } catch (e) {
      logger.error("useOllama", "generate_chat_suggestions_failed");
    } finally {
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
    const textToSend = (overrideText || chatInput).trim();
    if (!textToSend || chatLoading) {
      return;
    }

    if (!ollamaUrl || ollamaUrl === "false" || ollamaUrl === "disabled" || !ollamaModel || ollamaModel === "false" || ollamaModel === "disabled") {
      const errMsg = "Ollama is disabled or configuration is incomplete.";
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

    logger.debug("useOllama", "preparing_chat_request");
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
        logger.error("useOllama", "save_user_chat_message_failed");
        setChatLoading(false);
        return;
      }
    }

    scrollToBottom();

    try {
      logger.debug("useOllama", "compiling_context");
      const systemContext = compileMessagesForOllama(currentHistory);
      logger.debug("useOllama", "context_compiled");

      logger.debug("useOllama", "executing_fetch");
      const response = await fetch(`${ollamaUrl}/api/chat`, {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
        },
        body: JSON.stringify({
          model: ollamaModel,
          messages: systemContext,
          stream: true,
          options: {
            num_ctx: 4096
          }
        }),
        signal: abortControllerRef.current.signal,
      });

      logger.debug("useOllama", "fetch_response_received");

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
        throw new Error("Received HTML response. Ensure the Ollama URL is correct.");
      }

      if (!response.body) {
        logger.error("useOllama", "empty_response_body");
        throw new Error("No response body received from Ollama server.");
      }

      logger.debug("useOllama", "reading_response_stream");
      const reader = response.body.getReader();
      const decoder = new TextDecoder();
      let buffer = "";
      let accumulatedResponse = "";
      let chunkCount = 0;

      while (true) {
        const { value, done } = await reader.read();
        if (done) {
          logger.debug("useOllama", "stream_reading_completed");
          break;
        }

        chunkCount++;
        if (chunkCount === 1) {
          logger.debug("useOllama", "first_chunk_received");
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
            logger.warn("useOllama", "parse_stream_chunk_failed");
          }
        }
      }

      // Finalize non-incognito message in SQLite
      if (!isIncognito) {
        logger.debug("useOllama", "finalizing_chat_message");
        await invoke("add_chat_message", { date: selectedDate, role: "assistant", content: accumulatedResponse });
        const finalizedHistory = await invoke<ChatMessage[]>("get_chat_history", { date: selectedDate });
        setChatMessages(finalizedHistory);
      }
      logger.debug("useOllama", "chat_request_finished");
    } catch (err: any) {
      logger.error("useOllama", "chat_request_failed");
      if (err.name === "AbortError") {
        logger.info("useOllama", "chat_stream_aborted");
        return;
      }
      const errText = `Failed to get response: ${err.message || err}. Ensure Ollama is running at ${ollamaUrl} and '${ollamaModel}' model is pulled.`;
      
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
      setChatLoading(false);
      abortControllerRef.current = null;
      scrollToBottom();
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
        logger.error("useOllama", "clear_chat_history_failed");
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
  };
}
