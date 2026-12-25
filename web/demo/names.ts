/**
 * The made-up people and music every fixture draws on. The users, artists and albums are invented
 * here and taken from no one, written as compounds unlikely to be anyone's account or act, and
 * the addresses come from the documentation ranges
 */

/** Our own Soulseek account */
export const ME = "lanternfish_after_dark";

/** Other users, of every length a name comes in */
export const USERS: string[] = [
  "quietmoth_of_marram",
  "vinyl_archivist_of_1987",
  "kestrel_over_the_weir",
  "OstinatoPorchlight",
  "nightbus.fm.tapes",
  "the long way round the lake",
  "bramblecat_overcoat",
  "Qz7",
  "deep_cuts_only_in_jars",
  "fennel_and_fog_cassettes",
  "MiraSolsticeTapes",
  "tape-hiss-forever-and-ever",
  "owlery_of_dun_mallow",
  "Kōhaku_no_kawa",
  "basement_tapes_4242",
  "lowtide_at_marram",
  "ferrofluid_teaspoon",
  "slowcore_sundays_in_june",
  "anselm_the_cataloguer",
  "PaleBlueRecordsOfTheWeir",
  "drum_and_bassment_flat2",
  "juniper-at-dusk-again",
  "x0x9",
  "mono_not_stereo_please",
  "Harbinger of Lossless Things",
  "cobalt_dreams_of_tin",
  "teasmade_and_toast",
  "the_crate_digger_from_the_valley_below",
  "Ylva_of_the_fjord_tapes",
  "rarebird_at_the_sluice",
  "gloaming_and_gramophone",
  "hexagon_sun_choir",
  "marginalia_in_pencil",
  "PimPomPimpernel",
  "stillwater88_reels",
  "nocturne_oyster_bar",
  "Zephyrine_Quillfeather",
  "half-speed master of tin",
  "corduroy_cosmonaut",
  "Wren_in_the_rafters",
  "subsonic_salt_flats",
  "parallax_view_from_the_pier",
  "dustjacket_dreamer",
  "lumen_and_lint",
  "moss & lichen & more",
  "Teodor_Fjellstrøm_reels",
  "B-side_of_the_B-side",
  "sleeper_cell_of_jazz_77",
  "inkcap_mushroom_radio",
  "radiogram_in_the_attic",
  "Avocet_and_Ouzel",
  "groove.theory.of.tin",
  "seaglass_and_saltwater",
  "tumbleweed_connection_88",
  "Marisol_de_la_marea",
  "chromatic_aberration_42",
  "ninefold_lantern_choir",
  "hollowpoint_hymnal_77",
  "quill_and_inkhorn_99",
  "ÅngströmBoy_from_Kiruna"
];

/** The users at the top of our distributed branch, who are never otherwise met */
export const BRANCH = { root: "polestar_relay_north", parent: "midwinter_relay_house" };

/** The 25 users our distributed branch hands searches down to */
export const CHILDREN = [
  "ashfall_at_evensong",
  "bellwether_of_the_fold",
  "cinder_and_smoke_tapes",
  "driftwood_and_twine",
  "eventide_lamplighter",
  "foxglove_and_ferns",
  "greylag_over_marram",
  "heron_at_noon_again",
  "isobar_and_isotherm",
  "jackdaw_on_the_chimney",
  "kittiwake_cliffs_93",
  "larkspur_and_linen",
  "meadowsweet_jars",
  "nettlebed_crossing",
  "oxbow_lake_radio",
  "plover_on_the_shingle",
  "quartzite_and_quartz",
  "rushlight_reading_room",
  "saltmarsh_wireless",
  "thistledown_drift",
  "umbra_and_penumbra",
  "vesper_bell_ringer",
  "whinchat_on_the_gorse",
  "yarrow_and_yew",
  "zinnia_in_a_tin"
];

/** An address of the documentation range `n` falls in, the same for the same `n` */
export const address = (n: number) => {
  const ranges = ["192.0.2", "198.51.100", "203.0.113"];
  return `${ranges[n % ranges.length]}.${((n * 37) % 254) + 1}`;
};

/** Two-letter country codes, as the network gives them */
export const COUNTRIES = ["NL", "DE", "US", "GB", "FR", "SE", "JP", "BR", "PL", "CA", "AU", "IT"];

export type Track = { number: number; title: string; seconds: number };
export type Album = {
  artist: string;
  title: string;
  year: number;
  format: "FLAC" | "MP3 320" | "MP3 V0" | "FLAC 24-96" | "OGG";
  tracks: Track[];
};

const WORDS = [
  [
    "Paper",
    "Harbour",
    "Hollow",
    "Amber",
    "Northern",
    "Sleeping",
    "Distant",
    "Velvet",
    "Cold",
    "Small"
  ],
  [
    "Lanterns",
    "Weather",
    "Orchard",
    "Signal",
    "Rivers",
    "Engines",
    "Hours",
    "Mirrors",
    "Fields",
    "Static"
  ]
];

/** A track title, the same for the same album and number */
const title = (seed: number, n: number) => {
  const a = WORDS[0][(seed * 7 + n * 3) % WORDS[0].length];
  const b = WORDS[1][(seed * 5 + n * 11) % WORDS[1].length];
  if (n % 5 === 0) return `${a} ${b} (Reprise)`;
  if (n % 7 === 3) return `The ${b} Under ${a} Skies`;
  return `${a} ${b}`;
};

const album = (
  seed: number,
  artist: string,
  name: string,
  year: number,
  format: Album["format"],
  count: number
): Album => ({
  artist,
  title: name,
  year,
  format,
  tracks: Array.from({ length: count }, (_, i) => ({
    number: i + 1,
    title: title(seed, i + 1),
    seconds: 150 + ((seed * 53 + i * 97) % 300)
  }))
});

/** The albums the users share and we fetch */
export const ALBUMS: Album[] = [
  album(1, "Velvet Cartography", "Maps of the Inland Sea", 2019, "FLAC", 11),
  album(2, "Velvet Cartography", "Contour Lines", 2022, "FLAC 24-96", 9),
  album(3, "The Lumen Tides", "Brightwater", 2015, "MP3 320", 12),
  album(4, "Odile Marchetti", "Nocturnes for a Small Room", 2021, "FLAC", 8),
  album(5, "Sundial Ferns", "Photosynthesis at Night", 2018, "MP3 V0", 10),
  album(6, "Kasimir & the Low Hum", "Undertow", 2012, "FLAC", 13),
  album(7, "Harbor Static", "Shipping Forecast Lullabies", 2020, "OGG", 7),
  album(8, "Mira Okonkwo Trio", "Live at the Lantern Hall", 2017, "FLAC 24-96", 6),
  album(9, "Vellum & the Weir", "Refraction", 2023, "FLAC", 10),
  album(10, "Northbound Moth", "Porchlight Season", 2016, "MP3 320", 11),
  album(11, "Petrichor Assembly", "After the Rain, Before the Bus", 2024, "FLAC", 12),
  album(12, "Inés Valcárcel", "Cartas al Mar", 2014, "FLAC", 9),
  album(13, "Dead Reckoning Choir", "Hymns for Navigators", 2010, "MP3 V0", 14),
  album(14, "The Copper Kettle Lullaby Society", "Oxidise", 2021, "FLAC", 8),
  album(15, "Yuki Tanabe Quartet", "Four Seasons in Kanazawa", 2019, "FLAC 24-96", 4),
  album(16, "The Bellfounder's Daughters", "Bonfire Accord", 2013, "MP3 320", 10),
  album(17, "The Quiet Meridian", "Longitude", 2022, "FLAC", 11),
  album(18, "Sable & Rook", "Feathers in the Gearbox", 2011, "OGG", 9),
  album(19, "Tidal Archive", "Low Water Mark", 2025, "FLAC", 10),
  album(20, "Brass Orchard", "Windfall", 2018, "MP3 320", 12)
];

/** The extension of an album's files */
export const extension = (format: Album["format"]) =>
  format.startsWith("FLAC") ? "flac" : format === "OGG" ? "ogg" : "mp3";

/** How many bytes a second of an album's files takes */
export const bytesPerSecond = (format: Album["format"]) =>
  ({ "FLAC": 110_000, "FLAC 24-96": 420_000, "MP3 320": 40_000, "MP3 V0": 31_000, "OGG": 28_000 })[
    format
  ];

/** The folder an album sits in, as a share names it */
export const albumFolder = (a: Album) => `${a.year} - ${a.title} [${a.format}]`;

/** A track's file name */
export const trackFile = (a: Album, t: Track) =>
  `${String(t.number).padStart(2, "0")} - ${t.title}.${extension(a.format)}`;

/** The size of a track's file */
export const trackSize = (a: Album, t: Track) => t.seconds * bytesPerSecond(a.format) + 41_234;

/** Where `username` shares their music from: a Windows share for some, a Unix one for others */
export const shareRoot = (username: string) =>
  username.length % 2 === 0
    ? { root: `@@${username.slice(0, 3)}\\Music`, separator: "\\" }
    : { root: "music", separator: "/" };

/** `username`'s remote path of an album's folder, or of one of its tracks */
export const remotePath = (username: string, a: Album, t?: Track) => {
  const { root, separator } = shareRoot(username);
  return [root, a.artist, albumFolder(a), ...(t ? [trackFile(a, t)] : [])].join(separator);
};
