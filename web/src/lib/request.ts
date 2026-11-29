/** What an API call came to: its data, or why it failed in words for a person */
export type Outcome<T> =
  | { ok: true; data: T }
  /** `body` is the error body as sent, for callers that place its detail themselves */
  | { ok: false; error: string; status: number; body?: unknown };

/** The error body every 4xx and 5xx carries, unchecked: a proxy's may hold anything */
type ErrorBody = { error?: unknown; detail?: unknown };

/** What openapi-fetch hands back: the body on success, the error body otherwise */
type Reply<T> = { data?: T; error?: unknown; response: Response };

/** The message for a failed request that never got an answer */
export const UNREACHABLE = "Cannot reach reseek. Check that it is running.";

/** Why a request failed: the daemon's own message with its detail when it sent one */
export const reason = (status: number, body?: unknown): string => {
  const { error, detail } = (body && typeof body === "object" ? body : {}) as ErrorBody;
  if (typeof error === "string" && error) {
    return typeof detail === "string" && detail ? `${error}: ${detail}` : error;
  }
  if (typeof body === "string" && body) return body;
  if (status === 403) return "Permission denied";
  if (status === 404) return "Not found";
  if (status === 429) return "Too many attempts, try again shortly";
  if (status >= 500) return `Server error (HTTP ${status})`;
  return `HTTP ${status}`;
};

/** Runs an openapi-fetch call, telling a request that got no answer from one that was refused */
export const call = async <T>(request: () => Promise<Reply<T>>): Promise<Outcome<T>> => {
  let reply: Reply<T>;
  try {
    reply = await request();
  } catch {
    // fetch rejects only when no response came back at all
    return { ok: false, error: UNREACHABLE, status: 0 };
  }
  const { data, error, response } = reply;
  // a 204 has no body, which openapi-fetch reads as undefined data
  if (response.ok) return { ok: true, data: data as T };
  // openapi-fetch hands back a body that is not JSON as its text; only plain text is a message,
  // an HTML page such as a proxy's 502 leaves the status to say why
  const plain = response.headers.get("content-type")?.startsWith("text/plain") ?? false;
  const said = typeof error === "string" && !plain ? undefined : error;
  return { ok: false, error: reason(response.status, said), status: response.status, body: error };
};
