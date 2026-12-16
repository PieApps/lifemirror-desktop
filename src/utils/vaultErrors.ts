export function isVaultBusyError(err: unknown): boolean {
  const msg = typeof err === "string" ? err : err instanceof Error ? err.message : String(err ?? "");
  return msg.includes("VAULT_BUSY");
}

export function isVaultLockedError(err: unknown): boolean {
  const msg = typeof err === "string" ? err : err instanceof Error ? err.message : String(err ?? "");
  return msg.includes("VAULT_LOCKED");
}

export function isVaultBusyOrLockedError(err: unknown): boolean {
  return isVaultBusyError(err) || isVaultLockedError(err);
}
