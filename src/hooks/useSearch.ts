import { useState, useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { ActivityNode, MemoryNode } from "../types";

export function useSearch() {
  const [searchQuery, setSearchQuery] = useState("");
  const [searchResults, setSearchResults] = useState<ActivityNode[]>([]);
  const [memoryResults, setMemoryResults] = useState<MemoryNode[]>([]);
  const [isSearching, setIsSearching] = useState(false);
  const requestIdRef = useRef(0);

  useEffect(() => {
    const trimmed = searchQuery.trim();
    // Allow single-character local SQL LIKE queries (including CJK); clear only when empty
    if (trimmed.length === 0) {
      requestIdRef.current += 1;
      setSearchResults([]);
      setMemoryResults([]);
      setIsSearching(false);
      return;
    }

    const reqId = ++requestIdRef.current;
    setIsSearching(true);
    
    // Debounce the search invocation by 450ms
    const timer = setTimeout(async () => {
      try {
        const [rawResultsResult, memoryResultsResult] = await Promise.allSettled([
          invoke<ActivityNode[]>("search_activities", { query: trimmed, limit: 30 }),
          invoke<MemoryNode[]>("search_memory_nodes", { query: trimmed, limit: 5 })
        ]);

        // Discard stale responses if a newer query has been issued
        if (requestIdRef.current !== reqId) return;

        if (rawResultsResult.status === "fulfilled") {
          setSearchResults(rawResultsResult.value);
        } else {
          console.error("Raw search failed:", rawResultsResult.reason);
          setSearchResults([]);
        }

        if (memoryResultsResult.status === "fulfilled") {
          setMemoryResults(memoryResultsResult.value);
        } else {
          console.error("Memory search failed:", memoryResultsResult.reason);
          setMemoryResults([]);
        }

      } catch (err) {
        if (requestIdRef.current !== reqId) return;
        console.error("Search failed:", err);
      } finally {
        if (requestIdRef.current === reqId) {
          setIsSearching(false);
        }
      }
    }, 450);

    return () => clearTimeout(timer);
  }, [searchQuery]);

  return {
    searchQuery,
    setSearchQuery,
    searchResults,
    memoryResults,
    isSearching,
  };
}
