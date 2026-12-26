import { settings } from "./settings.svelte";

/** Whose time zone instants are shown in */
export type TimeZoneChoice = "browser" | "server" | "utc";

export const TIME_ZONE_LABELS: Record<TimeZoneChoice, string> = {
  browser: "Browser",
  server: "Server",
  utc: "UTC"
};

let named: () => string | null = () => null;

/** Hands over where the daemon's time zone is read, which the application does as it starts */
export const serverZoneFrom = (read: () => string | null) => {
  named = read;
};

const known = (zone: string) => {
  try {
    new Intl.DateTimeFormat([], { timeZone: zone });
    return true;
  } catch {
    // a RangeError: the daemon's TZ can hold what is not a zone's name, such as `EST5EDT4`
    return false;
  }
};

/** The daemon's time zone, when it names one this browser knows */
export const serverZone = (): string | null => {
  const zone = named();
  return zone && known(zone) ? zone : null;
};

/** The zone instants are shown in, as `Intl` takes it: undefined is the browser's own */
export const shownZone = (): string | undefined => {
  if (settings.timeZone === "utc") return "UTC";
  if (settings.timeZone === "server") return serverZone() ?? undefined;
  return undefined;
};
