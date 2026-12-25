/** When the demo started, which the daemon's uptime and the running transfers count from */
export const STARTED = Date.now();

/** The time `minutes` ago, so the screens read as recent however long the demo runs */
export const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();

/** The time `minutes` from now */
export const ahead = (minutes: number) => new Date(Date.now() + minutes * 60_000).toISOString();

/** Seconds since the demo started, which moves what is in progress */
export const elapsed = () => (Date.now() - STARTED) / 1000;
