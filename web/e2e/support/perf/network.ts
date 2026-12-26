import type { CDPSession } from "@playwright/test";

/** One stage of the daemon's work on a request, as its `Server-Timing` header names it */
export type Stage = { name: string; ms: number };

/** One request a scenario made */
export type RequestRecord = {
  method: string;
  /** the path and query, without the origin, whose port changes from run to run */
  url: string;
  status: number | null;
  /** bytes on the wire, headers included */
  bytes: number;
  /** from the request being sent to its last byte, null for one still open at the end */
  ms: number | null;
  stages: Stage[];
};

/** A request made more than once */
export type Repeat = { request: string; count: number };

export type NetworkProfile = "loopback" | "remote";

/** The daemon reached over a WireGuard tunnel from elsewhere: 40 ms away, 20 Mbit/s each way */
const REMOTE = {
  offline: false,
  latency: 40,
  downloadThroughput: (20 * 1_000_000) / 8,
  uploadThroughput: (20 * 1_000_000) / 8
};

/** Shapes the page's connection as `profile` until the session closes */
export const shape = async (cdp: CDPSession, profile: NetworkProfile) => {
  if (profile === "remote") await cdp.send("Network.emulateNetworkConditions", REMOTE);
};

/** The stages of a `Server-Timing` header: `name;dur=<ms>, ...`. An entry without a duration is left out */
export const stagesOf = (header: string | undefined): Stage[] =>
  (header ?? "").split(",").flatMap((entry) => {
    const [name, ...params] = entry.split(";").map((part) => part.trim());
    const dur = params.find((param) => param.startsWith("dur="));
    const ms = Number(dur?.slice("dur=".length));
    return name && dur && Number.isFinite(ms) ? [{ name, ms }] : [];
  });

type Open = RequestRecord & { sentAt: number };

/** Records every request the page makes from now on. `made` gives them so far, in the order they were sent */
export const recordRequests = async (cdp: CDPSession) => {
  const requests = new Map<string, Open>();
  await cdp.send("Network.enable");
  cdp.on("Network.requestWillBeSent", ({ requestId, request, timestamp }) => {
    const url = new URL(request.url);
    // a data: or blob: URL is no request
    if (!url.protocol.startsWith("http")) return;
    requests.set(requestId, {
      method: request.method,
      url: url.pathname + url.search,
      status: null,
      bytes: 0,
      ms: null,
      stages: [],
      sentAt: timestamp
    });
  });
  cdp.on("Network.responseReceived", ({ requestId, response }) => {
    const request = requests.get(requestId);
    if (!request) return;
    request.status = response.status;
    const header = Object.entries(response.headers).find(
      ([name]) => name.toLowerCase() === "server-timing"
    );
    request.stages = stagesOf(header?.[1]);
  });
  // a stream never finishes, so its bytes are counted as they come
  cdp.on("Network.dataReceived", ({ requestId, encodedDataLength }) => {
    const request = requests.get(requestId);
    if (request) request.bytes += encodedDataLength;
  });
  cdp.on("Network.loadingFinished", ({ requestId, encodedDataLength, timestamp }) => {
    const request = requests.get(requestId);
    if (!request) return;
    request.bytes = encodedDataLength;
    request.ms = (timestamp - request.sentAt) * 1000;
  });
  return {
    made: (): RequestRecord[] =>
      [...requests.values()].map(({ method, url, status, bytes, ms, stages }) => ({
        method,
        url,
        status,
        bytes,
        ms,
        stages
      }))
  };
};

/** The requests made more than once, by method and URL, the most repeated first */
export const repeats = (requests: RequestRecord[]): Repeat[] => {
  const counts = Map.groupBy(requests, (r) => `${r.method} ${r.url}`);
  return [...counts]
    .filter(([, same]) => same.length > 1)
    .map(([request, same]) => ({ request, count: same.length }))
    .toSorted((a, b) => b.count - a.count);
};
