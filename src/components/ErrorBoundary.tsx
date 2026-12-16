import React from "react";
import { logger } from "../utils/logger";

interface ErrorBoundaryProps {
  children: React.ReactNode;
  fallbackTitle?: string;
}

interface ErrorBoundaryState {
  hasError: boolean;
}

export class ErrorBoundary extends React.Component<ErrorBoundaryProps, ErrorBoundaryState> {
  constructor(props: ErrorBoundaryProps) {
    super(props);
    this.state = { hasError: false };
  }

  static getDerivedStateFromError(): ErrorBoundaryState {
    return { hasError: true };
  }

  componentDidCatch(_error: unknown) {
    logger.error("ErrorBoundary", "ui_boundary_caught_error");
  }

  render() {
    if (this.state.hasError) {
      return (
        <div className="p-4 rounded-2xl border border-rose-500/30 bg-rose-500/10 text-xs text-[var(--text-color)] flex items-center justify-between gap-3">
          <span>{this.props.fallbackTitle || "This section failed to load."}</span>
          <button
            type="button"
            onClick={() => this.setState({ hasError: false })}
            className="px-2.5 py-1 rounded-lg bg-rose-500/20 hover:bg-rose-500/30 text-rose-300 font-semibold cursor-pointer"
          >
            Retry
          </button>
        </div>
      );
    }
    return this.props.children;
  }
}
