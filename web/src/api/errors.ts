/** The public REST error envelope; never stringify it as "[object Object]". */
export function apiErrorMessage(error: unknown, fallback: string): string {
  if (error instanceof Error && error.message) return error.message;
  if (typeof error !== "object" || error === null) return fallback;
  const envelope = error as { error?: { message?: unknown } };
  return typeof envelope.error?.message === "string" && envelope.error.message
    ? envelope.error.message
    : fallback;
}

/** What the server says went wrong, without the kind of error in front ("validation: "). */
export function serverReason(error: unknown): string | undefined {
  if (typeof error !== "object" || error === null) return undefined;
  const { error: inner, message } = error as { error?: { message?: unknown }; message?: unknown };
  const text = inner?.message ?? message;
  return typeof text === "string" ? text.replace(/^[a-z][a-z_ ]*:\s+/, "") || undefined : undefined;
}
