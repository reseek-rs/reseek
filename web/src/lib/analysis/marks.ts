import { type Judgment, JUDGMENTS, type Report } from "./analysis";

/** What a list shows of a file's analysis: the user's judgment, or else the analyzer's reading */
export type Mark = {
  verdict: Report["verdict"];
  /** the encoder profile the analyzer matched, such as `MP3 ~128 kbps` */
  profile: string | null;
  judgment: Judgment | null;
  note: string | null;
  /** analyzed by an older version, whose report this one cannot show */
  stale: boolean;
};

/** The mark of a report */
export const markOf = (r: Report): Mark => ({
  verdict: r.verdict,
  profile: r.encoderGuess?.profile ?? null,
  judgment: r.override?.verdict ?? null,
  note: r.override?.note ?? null,
  stale: r.stale
});

/** What a file's chip says, and its color as `Badge` names it */
type Chip = { label: string; tone: "danger" | "warning" | "success" | "neutral" };

/** The chip of each reading of the analyzer, worst first */
const READINGS = {
  likely_transcode: { label: "Transcode", tone: "danger" },
  mixed_sources: { label: "Mixed sources", tone: "danger" },
  possibly_lossy: { label: "Possibly lossy", tone: "warning" },
  consistent: { label: "Consistent", tone: "neutral" },
  inconclusive: { label: "Inconclusive", tone: "neutral" }
} as const satisfies Record<Report["verdict"], Chip>;

/** The chip of each of the user's judgments */
const JUDGED = {
  legit: { label: JUDGMENTS.legit, tone: "success" },
  fake: { label: JUDGMENTS.fake, tone: "danger" }
} as const satisfies Record<Judgment, Chip>;

// an older analyzer's reading is kept but not shown as one, so its chip names no reading
const STALE_CHIP: Chip = { label: "Analyzed", tone: "neutral" };

/** A mark's chip: the user's judgment, or else the analyzer's reading */
export const chipOf = (m: Mark): Chip => {
  if (m.judgment) return JUDGED[m.judgment];
  if (m.stale) return STALE_CHIP;
  return READINGS[m.verdict];
};

/** The longest word a chip shows, which lists make room for */
export const WIDEST_CHIP = [...Object.values(READINGS), ...Object.values(JUDGED), STALE_CHIP]
  .map((c) => c.label)
  .reduce((a, b) => (b.length > a.length ? b : a));

/** What a mark's chip says when it is pointed at, beside what the chip shows */
export const markHint = (m: Mark) => {
  if (m.judgment) return m.note ? `Your judgment: ${m.note}` : "Your judgment";
  if (m.stale) return "By an older version of reseek";
  return m.profile ? `Analyzer reading, matches ${m.profile}` : "Analyzer reading";
};

/** A filter over files by their analysis; `reading:` ones go by the analyzer's verdict */
export type MarkFilter =
  | "fake"
  | "genuine"
  | "analyzed"
  | "unanalyzed"
  | `reading:${Report["verdict"]}`;

/** The filters by the analyzer's reading, named as its chip names it */
const READING_FILTERS: { id: MarkFilter; label: string }[] = (
  Object.keys(READINGS) as Report["verdict"][]
).map((v) => ({ id: `reading:${v}`, label: `Analyzer: ${READINGS[v].label.toLowerCase()}` }));

/** Every filter offered wherever files are listed */
export const FILE_FILTERS: { id: MarkFilter; label: string }[] = [
  { id: "fake", label: "Marked fake" },
  { id: "analyzed", label: "Analyzed" },
  { id: "unanalyzed", label: "Not analyzed" },
  { id: "genuine", label: "Marked genuine" },
  ...READING_FILTERS
];

/**
 * Whether a file passes a filter, given its mark if it has been analyzed and whether the analyzer
 * is offered for its kind of file; a file the analyzer is not offered for is never "not analyzed"
 */
export const passes = (filter: MarkFilter, mark: Mark | undefined, analyzable: boolean) => {
  switch (filter) {
    case "fake":
      return mark?.judgment === "fake";
    case "genuine":
      return mark?.judgment === "legit";
    case "analyzed":
      return mark !== undefined;
    case "unanalyzed":
      return mark === undefined && analyzable;
    default:
      // a stale mark's chip names no reading, so no reading filter finds it
      return !!mark && !mark.stale && mark.verdict === filter.slice("reading:".length);
  }
};

/** The words of the filter language that filter by analysis */
const TOKENS = new Map<string, MarkFilter>([
  ["marked:fake", "fake"],
  ["marked:genuine", "genuine"],
  ["analyzed:yes", "analyzed"],
  ["analyzed:no", "unanalyzed"]
]);

/** The filter a `marked:` or `analyzed:` word of the filter language asks for, if it is one */
export const markToken = (token: string) => TOKENS.get(token);
