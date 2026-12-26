/**
 * Reports of the finished downloads and of files under the roots, their pictures and preview,
 * and the analysis queue. A file the demo made no report for gets the first one's reading
 */

import { layout, spectra, spectrogram, waveform, wav } from "../e2e/support/pictures.ts";
import type { Schemas } from "../src/lib/api/client.ts";
import { ago } from "./clock.ts";
import { bytes, get, json, type Route } from "./router.ts";
import { DOWNLOADS, downloads } from "./transfers.ts";

type Report = Schemas["AudioAnalysis"];

/** How long the made-up audio of every report runs, in seconds */
const DURATION = 62.5;

/** The readings reports are spread over: what the analyzer said, and where the content stops */
const READINGS: {
  verdict: Schemas["AnalysisVerdict"];
  cutoffHz: number;
  confidence: number;
  summary: string;
  codec: string;
  guess: Schemas["EncoderGuess"] | null;
  flags: Schemas["AnalysisFlag"][];
}[] = [
  {
    verdict: "consistent",
    cutoffHz: 22_050,
    confidence: 0.94,
    summary:
      "Content reaches the top of the file's range all the way through, as lossless audio does.",
    codec: "flac",
    guess: null,
    flags: []
  },
  {
    verdict: "likely_transcode",
    cutoffHz: 16_774,
    confidence: 0.89,
    summary:
      "100% of the time stops at 16.8 kHz with a sharp shelf, where an encoder at MP3 ~128 kbps cuts off.",
    codec: "flac",
    guess: { profile: "MP3 ~128 kbps", confidence: 0.95 },
    flags: []
  },
  {
    verdict: "consistent",
    cutoffHz: 22_050,
    confidence: 0.97,
    summary:
      "Content reaches the top of the file's range all the way through, as lossless audio does.",
    codec: "flac",
    guess: null,
    flags: []
  },
  {
    verdict: "possibly_lossy",
    cutoffHz: 19_600,
    confidence: 0.61,
    summary:
      "Most of the time stops near 19.6 kHz, where MP3 at 224-256 kbps cuts off, but the shelf is soft.",
    codec: "flac",
    guess: { profile: "MP3 ~256 kbps", confidence: 0.58 },
    flags: []
  },
  {
    verdict: "mixed_sources",
    cutoffHz: 18_600,
    confidence: 0.72,
    summary: "The first half reaches 22 kHz and the rest stops at 18.6 kHz: two sources joined.",
    codec: "flac",
    guess: { profile: "MP3 ~192 kbps", confidence: 0.66 },
    flags: ["dual_mono"]
  },
  {
    verdict: "inconclusive",
    cutoffHz: 15_200,
    confidence: 0.33,
    summary: "Little content above 15 kHz from the start, as quiet or old recordings often have.",
    codec: "flac",
    guess: null,
    flags: ["bit_padded"]
  },
  {
    verdict: "consistent",
    cutoffHz: 20_000,
    confidence: 0.9,
    summary: "An MP3 at 320 kbps that stops at 20 kHz, as one should.",
    codec: "mp3",
    guess: { profile: "MP3 320 kbps", confidence: 0.9 },
    flags: []
  }
];

const report = (
  n: number,
  file: { root: Schemas["FileRoot"]; relativePath: string; transferId: string | null; size: number }
): Report => {
  const reading = READINGS[n % READINGS.length];
  const mp3 = file.relativePath.endsWith(".mp3");
  return {
    path: `${file.root === "downloads" ? DOWNLOADS : "/srv/reseek/incomplete"}/${file.relativePath}`,
    root: file.root,
    relativePath: file.relativePath,
    transferId: file.transferId,
    size: file.size,
    analyzedAt: ago(n * 11 + 2),
    durationSeconds: DURATION,
    claimed: {
      codec: mp3 ? "mp3" : reading.codec,
      sampleRate: 44_100,
      bitDepth: mp3 ? null : 16,
      channels: 2,
      bitrateKbps: mp3 ? 320 : null
    },
    verdict: reading.verdict,
    confidence: reading.confidence,
    flags: reading.flags,
    grid: reading.guess ? { codec: "MP3", encoder: "LAME" } : null,
    encoderGuess: reading.guess,
    summary: reading.summary,
    measures: {
      cutoffHzHistogram: [[Math.round(reading.cutoffHz / 500) * 500, Math.floor(DURATION)]],
      cutoffMedianHz: reading.cutoffHz,
      shelfSharpnessDbP95: reading.verdict === "likely_transcode" ? 61.8 : 12.4,
      topBandHoles: null,
      frameArtifactScore: reading.verdict === "likely_transcode" ? 0.31 : 0.02,
      upsampleRatio: null,
      bitDepthEffective: reading.flags.includes("bit_padded") ? 12 : 16,
      noiseFloorDbfs: -88 + (n % 5) * 6,
      stereoCorrelation: reading.flags.includes("dual_mono") ? 1 : 0.62,
      sideEnergyDb: -9,
      dcOffset: 0,
      clippedSamplesPct: n % 4 === 3 ? 0.4 : 0,
      peakDbfs: -0.3 - (n % 3)
    },
    windows: Array.from({ length: Math.floor(DURATION) }, (_, t) => ({
      t,
      cutoffHz: reading.cutoffHz,
      shelfDb: reading.verdict === "likely_transcode" ? 61.8 : 12.4,
      rmsDbfs: -20 + 6 * Math.sin(t / 5)
    })),
    spectrogramUrl: `/api/v0/files/${file.root}/files/${Buffer.from(file.relativePath).toString("base64url")}/analysis/spectrogram`,
    spectrogram: layout(DURATION, "log", reading.cutoffHz),
    override:
      n % 9 === 4
        ? {
            verdict: "legit",
            by: "local:reseek",
            at: ago(n * 11),
            note: "vinyl rip, the top end is the cut"
          }
        : reading.verdict === "likely_transcode" && n % 2 === 1
          ? {
              verdict: "fake",
              by: "local:reseek",
              at: ago(n * 13),
              note: "mp3 at 16 kHz in a flac"
            }
          : null,
    limitations: reading.guess
      ? ["Of several lossy generations, only the lowest cutoff shows"]
      : [],
    stale: false
  };
};

const ANALYZABLE = /\.(flac|mp3|wav|aiff|m4a|ape|wv)$/;

/** Every report, the finished downloads' first, then files in the incomplete folder */
const REPORTS: Report[] = [
  ...downloads()
    .filter(
      (t) => t.state === "Completed, Succeeded" && t.localPath && ANALYZABLE.test(t.localPath)
    )
    .slice(0, 48)
    .map((t, n) =>
      report(n, {
        root: "downloads",
        relativePath: (t.localPath ?? "").slice(DOWNLOADS.length + 1),
        transferId: t.id,
        size: t.size
      })
    ),
  ...["Field Tapes/rain on the shed roof.flac", "Field Tapes/harbour at 5am.flac"].map(
    (relativePath, i) =>
      report(i + 3, {
        root: "incomplete",
        relativePath,
        transferId: null,
        size: 48_000_000 + i * 3_100_000
      })
  )
];

/** The report of a target, the first when the demo made none for it */
const byFile = (root: string, encoded: string) => {
  const relativePath = Buffer.from(encoded, "base64url").toString("utf8");
  return REPORTS.find((r) => r.root === root && r.relativePath === relativePath) ?? REPORTS[0];
};
const byDownload = (id: string) => REPORTS.find((r) => r.transferId === id) ?? REPORTS[0];

const tile = (query: URLSearchParams) => {
  const asked = query.get("tile");
  return asked === null ? null : Number(asked);
};

const cutoff = (r: Report) => r.measures.cutoffMedianHz ?? 22_050;

const octets = (body: Uint8Array) => ({ type: "application/octet-stream", body });

/** A window's spectrum, as the chart under the spectrogram reads it */
const windowSpectrum = (r: Report, index: number): Schemas["WindowSpectrum"] => {
  const hz = Array.from({ length: 128 }, (_, i) => Math.round(((i + 0.5) * 22_050) / 128));
  return {
    index,
    t: index,
    hz,
    db: hz.map((f, i) => (f < cutoff(r) ? -30 - i * 0.25 + 4 * Math.sin(index + i / 6) : -120))
  };
};

const QUEUE: Schemas["AnalysisQueue"] = {
  backlog: 15,
  jobs: REPORTS.slice(3, 7).map((r, i) => ({
    id: `a11a5e00-0000-4000-8000-${String(i).padStart(12, "0")}`,
    path: r.path,
    root: r.root,
    relativePath: r.relativePath,
    transferId: r.transferId,
    queuedAt: ago(3 - i * 0.5),
    state: i === 0 ? "running" : "queued",
    startedAt: i === 0 ? ago(0.5) : null,
    progress: i === 0 ? 0.42 : null
  }))
};

export const analysisRoutes: Route[] = [
  get("/api/v0/analysis", ({ query }) => {
    const verdict = query.get("verdict");
    const offset = Number(query.get("offset") ?? 0);
    const found = REPORTS.filter((r) => !verdict || r.verdict === verdict);
    return {
      items: found
        .slice(offset, offset + Number(query.get("limit") ?? 50))
        .map((r) => ({ ...r, windows: null })),
      total: found.length
    };
  }),
  get("/api/v0/analysis/jobs", () => QUEUE),
  json("post", "/api/v0/analysis/batch", ({ body }) => ({
    queued: body.files.length,
    current: 0,
    refused: [],
    jobId: "5e1d2c3b-4a59-4687-9a0b-000000000001"
  })),
  json("post", "/api/v0/analysis/uploads", () => ({
    root: "temporary",
    path: "1f2e3d4c/upload.flac",
    size: 31_457_280
  })),
  get("/api/v0/files/{root}/files/{path}/analysis", ({ path }) => byFile(path.root, path.path)),
  get("/api/v0/transfers/downloads/{username}/{id}/analysis", ({ path }) => byDownload(path.id)),
  json("post", "/api/v0/files/{root}/files/{path}/analysis", () => ({ jobId: QUEUE.jobs[0].id })),
  json("post", "/api/v0/transfers/downloads/{username}/{id}/analysis", () => ({
    jobId: QUEUE.jobs[0].id
  })),
  bytes("get", "/api/v0/files/{root}/files/{path}/analysis/spectrogram", ({ path, query }) =>
    octets(spectrogram(DURATION, tile(query), cutoff(byFile(path.root, path.path))))
  ),
  bytes(
    "get",
    "/api/v0/transfers/downloads/{username}/{id}/analysis/spectrogram",
    ({ path, query }) => octets(spectrogram(DURATION, tile(query), cutoff(byDownload(path.id))))
  ),
  bytes("get", "/api/v0/files/{root}/files/{path}/analysis/waveform", ({ query }) =>
    octets(waveform(DURATION, tile(query)))
  ),
  bytes("get", "/api/v0/transfers/downloads/{username}/{id}/analysis/waveform", ({ query }) =>
    octets(waveform(DURATION, tile(query)))
  ),
  bytes("get", "/api/v0/files/{root}/files/{path}/analysis/spectra", () =>
    octets(spectra(Math.floor(DURATION)))
  ),
  bytes("get", "/api/v0/transfers/downloads/{username}/{id}/analysis/spectra", () =>
    octets(spectra(Math.floor(DURATION)))
  ),
  get("/api/v0/files/{root}/files/{path}/analysis/windows/{index}", ({ path }) =>
    windowSpectrum(byFile(path.root, path.path), Number(path.index))
  ),
  get("/api/v0/transfers/downloads/{username}/{id}/analysis/windows/{index}", ({ path }) =>
    windowSpectrum(byDownload(path.id), Number(path.index))
  ),
  bytes("get", "/api/v0/files/{root}/files/{path}/wav", () => ({
    type: "audio/wav",
    body: wav(DURATION)
  })),
  bytes("get", "/api/v0/transfers/downloads/{username}/{id}/wav", () => ({
    type: "audio/wav",
    body: wav(DURATION)
  })),
  bytes("get", "/api/v0/files/{root}/files/{path}/content", () => octets(wav(DURATION))),
  bytes("get", "/api/v0/transfers/downloads/{username}/{id}/content", () => octets(wav(DURATION)))
];
