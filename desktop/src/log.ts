// The activity log lives in memory only and is gone on disconnect.
export type Level = "info" | "ok" | "warn" | "error";

export interface Entry {
  time: Date;
  level: Level;
  message: string;
  detail?: unknown;
}

const LIMIT = 500;
const entries: Entry[] = [];
const listeners: ((entry: Entry) => void)[] = [];

export function log(level: Level, message: string, detail?: unknown) {
  const entry = { time: new Date(), level, message, detail };
  entries.push(entry);
  if (entries.length > LIMIT) entries.shift();
  listeners.forEach((listener) => listener(entry));
}

export const onLog = (listener: (entry: Entry) => void) => listeners.push(listener);
export const allEntries = () => entries;
export const clearLog = () => entries.splice(0);
