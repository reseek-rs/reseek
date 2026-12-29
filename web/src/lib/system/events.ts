import type { Schemas } from "#lib/api/client.js";
import { getFileName, plural } from "#lib/format.js";
import { ROLE_NAME } from "#lib/roleName.js";
import { PRESENCE_NAME } from "#lib/users/presenceName.js";

/** how long the events page waits after a raised event, so a burst of them is read once */
export const RAISED_SETTLE_MS = 250;

// one entry per type the daemon raises; the record's type makes a missing or stale one an error
const TYPES: Record<Schemas["EventType"], true> = {
  downloadFileComplete: true,
  downloadFileFailed: true,
  downloadDirectoryComplete: true,
  uploadFileComplete: true,
  privateMessageReceived: true,
  roomMessageReceived: true,
  userBlocked: true,
  userUnblocked: true,
  buddyPresenceChanged: true,
  tokenCreated: true,
  tokenRevoked: true,
  sessionCreated: true,
  sessionRevoked: true,
  loginFailed: true,
  fileAnalysisComplete: true,
  scriptRunCompleted: true,
  soulseekClientConnected: true,
  soulseekClientDisconnected: true,
  relayAgentConnected: true,
  relayAgentDisconnected: true,
  relayAgentSharesUpdated: true,
  jobFinished: true,
  noop: true
};

/** The event types the log can be filtered by */
export const EVENT_TYPES = Object.keys(TYPES) as Schemas["EventType"][];

/** What an event's data column says: the user it is about, shown as a name, and the rest in words */
export type EventSummary = { user: string | null; text: string };

const SESSION_ENDS: Record<Schemas["SessionRevokeReason"], string> = {
  logout: "logged out",
  admin: "logged out by an administrator",
  backchannel: "ended by the identity provider",
  proxy: "ended by the reverse proxy",
  expired: "expired",
  configuration: "ended, no role in the configuration",
  password: "ended, the password changed"
};

const JOB_ENDINGS: Record<Schemas["JobEnding"], string> = {
  succeeded: "succeeded",
  finishedWithFailures: "finished with failures",
  failed: "failed",
  canceled: "canceled"
};

/** An event's data in a few words, for its line in the event log */
export const eventSummary = (e: Schemas["Event"]): EventSummary => {
  const say = (text: string, user: string | null = null) => ({ user, text });
  switch (e.type) {
    case "downloadFileComplete":
    case "uploadFileComplete":
      return say(getFileName(e.data.remoteFilename), e.data.transfer.username);
    case "downloadFileFailed":
      return say(
        `${getFileName(e.data.remoteFilename)}: ${e.data.reason}`,
        e.data.transfer.username
      );
    case "downloadDirectoryComplete":
      return say(getFileName(e.data.localDirectoryName), e.data.username);
    case "privateMessageReceived":
      return say(e.data.message.message, e.data.message.username);
    case "roomMessageReceived":
      return say(
        `in ${e.data.message.roomName}: ${e.data.message.message}`,
        e.data.message.username
      );
    case "userBlocked":
      return say(e.data.reason || e.data.scopes.join(", "), e.data.username);
    case "userUnblocked":
      return say(e.data.reason === "expired" ? "block expired" : "unblocked", e.data.username);
    case "buddyPresenceChanged":
      return say(
        `${PRESENCE_NAME[e.data.previous]} to ${PRESENCE_NAME[e.data.presence]}`,
        e.data.username
      );
    case "tokenCreated":
    case "tokenRevoked":
      return say(`${e.data.name}, ${ROLE_NAME[e.data.role]}`);
    case "sessionCreated":
      return say(
        `${e.data.name}, ${ROLE_NAME[e.data.role]}${e.data.ip ? `, from ${e.data.ip}` : ""}`
      );
    case "sessionRevoked":
      return say(SESSION_ENDS[e.data.reason]);
    case "loginFailed":
      return say(`${e.data.provider} from ${e.data.ip}: ${e.data.reason}`);
    case "fileAnalysisComplete":
      return say(`${getFileName(e.data.path)}: ${e.data.summary}`);
    case "scriptRunCompleted": {
      const d = e.data;
      const outcome = d.succeeded
        ? "succeeded"
        : d.timedOut
          ? "timed out"
          : d.exitCode != null
            ? `failed with exit code ${d.exitCode}`
            : `failed${d.error ? `: ${d.error}` : ""}`;
      return say(`${d.script} for ${d.eventType} ${outcome}`);
    }
    case "soulseekClientDisconnected":
      return say(
        e.data.exception ? `${e.data.message}: ${e.data.exception.message}` : e.data.message
      );
    case "relayAgentConnected":
      return say(`${e.data.agent} from ${e.data.ipAddress}`);
    case "relayAgentDisconnected":
      return say(`${e.data.agent}: ${e.data.reason}`);
    case "relayAgentSharesUpdated":
      return say(
        `${e.data.agent}: ${plural(e.data.files, "file", "files")} in ${plural(e.data.directories, "folder", "folders")}`
      );
    case "jobFinished":
      return say(`${e.data.name}: ${e.data.summary || JOB_ENDINGS[e.data.ending]}`);
    case "soulseekClientConnected":
    case "noop":
      return say("");
  }
};

/**
 * An event's data as indented JSON, except that a string of several lines, such as a script's
 * output, is written out on its lines
 */
export const payloadText = (value: unknown, pad = ""): string => {
  const inner = `${pad}  `;
  if (typeof value === "string") {
    const lines = value.split("\n").map((line) => JSON.stringify(line).slice(1, -1));
    return `"${lines.join(`\n${inner}`)}"`;
  }
  if (Array.isArray(value)) {
    if (!value.length) return "[]";
    return `[\n${value.map((v) => inner + payloadText(v, inner)).join(",\n")}\n${pad}]`;
  }
  if (value !== null && typeof value === "object") {
    const entries = Object.entries(value);
    if (!entries.length) return "{}";
    const lines = entries.map(([k, v]) => `${inner}${JSON.stringify(k)}: ${payloadText(v, inner)}`);
    return `{\n${lines.join(",\n")}\n${pad}}`;
  }
  return JSON.stringify(value);
};
