import type { Schemas } from "#lib/api/client.js";
import { clockTime, sameDay, shortDate } from "#lib/format.js";

export type LogRecord = Schemas["LogRecord"];

/** A log record as the live log shows it, numbered in the order the page got it */
export type Line = { seq: number; record: LogRecord };

type LogLevel = Schemas["LogLevel"];

/** Each level's name and short name, and how its rows look, from the quietest up */
export const LEVEL: Record<LogLevel, { label: string; short: string; row: string }> = {
  trace: { label: "Verbose", short: "VRB", row: "text-fg-muted" },
  debug: { label: "Debug", short: "DBG", row: "text-fg-muted" },
  info: { label: "Information", short: "INF", row: "" },
  warn: { label: "Warning", short: "WRN", row: "bg-warning-soft/50" },
  error: { label: "Error", short: "ERR", row: "bg-danger-soft/50" }
};

/** The levels in order, with how each is shown */
export const LEVELS = Object.entries(LEVEL).map(([level, shown]) => ({
  // the keys of a Record<LogLevel, _> literal are exactly the levels
  level: level as LogLevel,
  ...shown
}));

/** A level's name as the log view writes it: "Information" */
export const levelLabel = (level: LogLevel) => LEVEL[level].label;

let next = 0;

/** A record arriving now, as a new line */
export const logLine = (record: LogRecord): Line => ({ seq: ++next, record });

const identity = (r: LogRecord) => `${r.timestamp}|${r.context}|${r.level}|${r.message}`;

/**
 * Whether `record` is shown in `lines` already: a stream that resumed to follow the log replays
 * records a read just before it brought
 */
export const isShown = (record: LogRecord, lines: Line[]) =>
  lines.some(
    ({ record: r }) =>
      r.timestamp === record.timestamp &&
      r.message === record.message &&
      r.context === record.context &&
      r.level === record.level
  );

/**
 * Lines for records read again (oldest first), the ones already shown keeping their lines so
 * their rows stay; records alike are matched in order
 */
export const numbered = (records: LogRecord[], shown: Line[] = []): Line[] => {
  const kept = new Map<string, Line[]>();
  for (const line of shown.toReversed()) {
    const key = identity(line.record);
    kept.set(key, [...(kept.get(key) ?? []), line]);
  }
  return records.map((record) => kept.get(identity(record))?.shift() ?? logLine(record));
};

/**
 * The time of a record, `HH:mm:ss` in the shown time zone, after the day when it is not
 * today's: "Mar 14 09:05:01"
 */
export const logTime = (iso: string, now = Date.now()) =>
  sameDay(iso, now) ? clockTime(iso) : `${shortDate(iso, now)} ${clockTime(iso)}`;
