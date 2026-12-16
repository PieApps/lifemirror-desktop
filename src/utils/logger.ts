/**
 * Redacted frontend logger for LifeMirror Desktop.
 * Emits only static component/category tags — never window titles, URLs,
 * search queries, or raw backend error strings, including in development builds.
 */
export const logger = {
  info(_component: string, _event: string): void {
    // Intentionally silent to prevent leaking runtime activity/state to browser/webview consoles.
  },
  debug(_component: string, _event: string): void {
    // Intentionally silent even in dev builds.
  },
  warn(component: string, category: string): void {
    // eslint-disable-next-line no-console
    console.warn(`[${component}] ${category}`);
  },
  error(component: string, category: string): void {
    // eslint-disable-next-line no-console
    console.error(`[${component}] ${category}`);
  },
};
