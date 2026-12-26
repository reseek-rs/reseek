//! What the made-up data is named: the users, the albums they share with every file's remote
//! path, size and attributes, and what is said in chats.

use std::collections::HashSet;

use chrono::{DateTime, Duration, Utc};
use rand::RngExt;
use rand::rngs::StdRng;
use rand::seq::IndexedRandom;
use uuid::Uuid;

/// The words usernames are made of.
const HANDLES: &[&str] = &[
  "vinyl",
  "crate",
  "digger",
  "tape",
  "hiss",
  "lofi",
  "dub",
  "plate",
  "needle",
  "groove",
  "bass",
  "treble",
  "analog",
  "wax",
  "sleeve",
  "bside",
  "flac",
  "lossless",
  "audiophile",
  "mixtape",
  "dj",
  "selector",
  "collector",
  "archive",
  "bootleg",
  "session",
  "reverb",
  "delay",
  "fuzz",
  "drone",
  "ambient",
  "krautrock",
  "shoegaze",
  "postpunk",
  "jungle",
  "garage",
  "techno",
  "house",
  "disco",
  "soul",
  "funk",
  "jazz",
  "blues",
  "folk",
  "metal",
  "doom",
  "sludge",
  "noise",
  "tropicalia",
  "cumbia",
  "highlife",
  "afrobeat",
  "citypop",
  "enka",
  "chanson",
  "fado",
  "rebetiko",
  "gamelan",
];

/// Usernames as they are, in scripts other than Latin and with what users put around a name.
const WHOLE_HANDLES: &[&str] = &[
  "ジャズ喫茶",
  "音楽好き",
  "Алексей_винил",
  "меломан",
  "müller_77",
  "françois.k",
  "señor_coconut",
  "Ωmega",
  "박재즈",
  "ΔΔΔ",
  "x",
  "dj",
  "ö",
  "the_quick_brown_fox_jumps_over_30",
  "[FLAC] only please",
  "~*~ nightshift ~*~",
];

/// Country codes, the commoner ones several times.
const COUNTRIES: &[&str] = &[
  "US", "US", "US", "US", "DE", "DE", "DE", "GB", "GB", "FR", "FR", "NL", "NL", "SE", "JP", "JP",
  "BR", "BR", "RU", "RU", "PL", "IT", "ES", "CA", "AU", "FI", "NO", "DK", "CZ", "AR", "MX", "KR",
  "UA", "PT", "GR", "TR", "CL", "BE", "AT", "CH", "HU", "NZ", "IE", "ZA",
];

const ARTISTS: &[&str] = &[
  "Boards of Canada",
  "Sigur Rós",
  "Björk",
  "坂本龍一",
  "細野晴臣",
  "Мумий Тролль",
  "Кино",
  "Françoise Hardy",
  "Os Mutantes",
  "Caetano Veloso",
  "Motörhead",
  "Hüsker Dü",
  "Can",
  "Neu!",
  "Cluster & Eno",
  "Godspeed You! Black Emperor",
  "The Jimi Hendrix Experience",
  "Alice Coltrane",
  "Pharoah Sanders",
  "Sun Ra and His Arkestra",
  "Fela Kuti & Africa 70",
  "Ali Farka Touré",
  "Mulatu Astatke",
  "Stereolab",
  "Broadcast",
  "My Bloody Valentine",
  "Cocteau Twins",
  "Talk Talk",
  "AC/DC",
  "Aphex Twin",
  "Autechre",
  "Burial",
  "J Dilla",
  "Madvillain",
  "A Tribe Called Quest",
  "Portishead",
  "Massive Attack",
  "Joni Mitchell",
  "Nick Drake",
  "Vashti Bunyan",
  "Various Artists",
];

/// The words album and track titles are made of.
const TITLE_WORDS: &[&str] = &[
  "Blue", "Midnight", "Echoes", "Signal", "Harvest", "Glass", "Paper", "Winter", "Summer", "River",
  "Mountain", "Ocean", "Static", "Velvet", "Golden", "Hollow", "Electric", "Silent", "Burning",
  "Distant", "Memory", "Machine", "Garden", "Mirror", "Shadow", "Light", "Dust", "Rain", "Fever",
  "Dream", "Hours", "Rooms", "Letters", "Tides", "Wires", "Saudade", "夜", "Über", "Ночь",
];

/// What follows an album's name in its folder.
const EDITIONS: &[&str] = &[
  "",
  "",
  "",
  " (Remastered)",
  " (Deluxe Edition)",
  " [Vinyl Rip]",
  " (Japan)",
  " - EP",
];

/// The top of a share as its user named it, before the artist folders.
const SHARE_ROOTS: &[&str] = &[
  "Music",
  "music",
  "FLAC",
  "shared\\Music",
  "Audio\\Albums",
  "My Music",
  "soulseek\\complete",
  "mp3",
];

const SAYINGS: &[&str] = &[
  "hey",
  "hi, thanks for the share",
  "do you have this in flac?",
  "sure, give me a minute",
  "queueing it now",
  "that pressing is the 1997 one, right?",
  "yes, the Japanese one with the bonus tracks",
  "lol",
  "nice collection btw",
  "can you free up a slot? been queued since yesterday",
  "sorry, my connection keeps dropping",
  "no worries",
  "thanks!!",
  "any chance you have the b-sides too?",
  "let me check the other drive",
  "found it, sharing in a sec",
  "you're a legend",
  "what's your ratio policy?",
  "none, just share something",
  "the log says 100% but track 4 has a click around 2:13",
  "I'll re-rip it this weekend",
  "have you heard the new reissue? https://example.org/reissues/2026/boards-of-canada-remaster",
  "not yet, is it any good?",
  "better than the 2013 one, less compressed",
  "ok adding to the wishlist",
  "спасибо!",
  "ありがとう",
  "merci beaucoup, c'est exactement ce que je cherchais",
  "👍",
  "🎶🎶🎶",
  "brb",
  "back",
  "it's the one where the whole second side is a single twenty minute piece and the label \
   printed the sleeve upside down for the first thousand copies, so the matrix number is the \
   only way to tell which one you have",
];

/// A file format with what it weighs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
  /// 16 bit, 44.1 kHz
  Flac,
  /// 24 bit, 96 kHz
  FlacHiRes,
  /// 320 kbps, constant
  Mp3,
  /// about 245 kbps, variable
  Mp3Vbr,
  /// 256 kbps AAC
  M4a,
  /// about 160 kbps
  Ogg,
}

impl Format {
  const ALL: [(Self, u32); 6] = [
    (Self::Flac, 40),
    (Self::Mp3, 25),
    (Self::Mp3Vbr, 15),
    (Self::FlacHiRes, 8),
    (Self::M4a, 7),
    (Self::Ogg, 5),
  ];

  pub fn extension(self) -> &'static str {
    match self {
      Self::Flac | Self::FlacHiRes => "flac",
      Self::Mp3 | Self::Mp3Vbr => "mp3",
      Self::M4a => "m4a",
      Self::Ogg => "ogg",
    }
  }

  /// The bit rate a file of it reports, in kbps.
  pub fn bit_rate(self) -> u32 {
    match self {
      Self::Flac => 900,
      Self::FlacHiRes => 2_900,
      Self::Mp3 => 320,
      Self::Mp3Vbr => 245,
      Self::M4a => 256,
      Self::Ogg => 160,
    }
  }

  pub fn is_variable(self) -> bool {
    matches!(self, Self::Mp3Vbr | Self::Ogg)
  }

  /// The sample rate and bit depth, which only lossless files report.
  pub fn resolution(self) -> Option<(u32, u32)> {
    match self {
      Self::Flac => Some((44_100, 16)),
      Self::FlacHiRes => Some((96_000, 24)),
      Self::Mp3 | Self::Mp3Vbr | Self::M4a | Self::Ogg => None,
    }
  }

  /// What albums in it are tagged with in their folder's name.
  fn tag(self) -> &'static str {
    match self {
      Self::Flac => " [FLAC]",
      Self::FlacHiRes => " [24-96]",
      Self::Mp3 => " [320]",
      Self::Mp3Vbr => " [V0]",
      Self::M4a | Self::Ogg => "",
    }
  }
}

/// One file of an album.
#[derive(Clone, Debug)]
pub struct Track {
  /// the file's name
  pub name: String,
  /// bytes
  pub size: u64,
  /// seconds of audio, none for a picture or a text file
  pub seconds: Option<u32>,
}

/// An album as one user shares it.
#[derive(Clone, Debug)]
pub struct Album {
  /// the artist's folder
  pub artist: String,
  /// the album's folder under it
  pub title: String,
  /// what its audio files are
  pub format: Format,
  /// 8 to 20 files
  pub tracks: Vec<Track>,
}

impl Album {
  /// The remote path of the album's folder under the share `root`, as Soulseek sends it.
  pub fn folder(&self, root: &str) -> String {
    format!("{root}\\{}\\{}", self.artist, self.title)
  }

  /// The remote path of `track` under the share `root`.
  pub fn path(&self, root: &str, track: &Track) -> String {
    format!("{}\\{}", self.folder(root), track.name)
  }
}

/// A user with what the server says of them.
#[derive(Clone, Debug)]
pub struct Peer {
  pub username: String,
  pub country: Option<String>,
  /// their average upload speed in bytes per second
  pub speed: u32,
  /// the top of their share, such as `@@kxqzp\Music`
  pub root: String,
}

/// One of `items`, which is never empty.
pub fn pick<'a, T>(rng: &mut StdRng, items: &'a [T]) -> &'a T {
  items.choose(rng).expect("the list is not empty")
}

/// A version 4 id made from `rng`, so a seed gives the same ids every time.
pub fn id(rng: &mut StdRng) -> Uuid {
  uuid::Builder::from_random_bytes(rng.random()).into_uuid()
}

/// A time between `from` and `to`.
pub fn between(rng: &mut StdRng, from: DateTime<Utc>, to: DateTime<Utc>) -> DateTime<Utc> {
  let span = (to - from).num_seconds().max(1);
  from + Duration::seconds(rng.random_range(0..span))
}

fn title(rng: &mut StdRng) -> String {
  let words = rng.random_range(1..=4);
  (0..words)
    .map(|_| *pick(rng, TITLE_WORDS))
    .collect::<Vec<_>>()
    .join(" ")
}

fn username(rng: &mut StdRng) -> String {
  let (a, b) = (*pick(rng, HANDLES), *pick(rng, HANDLES));
  let number = rng.random_range(0..10_000);
  match rng.random_range(0..10) {
    0 => a.to_string(),
    1 => format!("{a}{number}"),
    2 => format!("{a}_{b}"),
    3 => format!("{a}.{b}.{number}"),
    4 => format!("xX_{a}_Xx"),
    5 => format!("{}{b}", a.to_uppercase()),
    6 => format!("{a}-{b}-{}", pick(rng, HANDLES)),
    7 => format!("{a} {b}"),
    8 => format!("{a}{b}{number:04}"),
    _ => format!("the_{a}_{b}_{}_{number}", pick(rng, HANDLES)),
  }
}

/// `count` users with different names, the first of them the ones named in other scripts.
pub fn peers(rng: &mut StdRng, count: usize) -> Vec<Peer> {
  let mut taken = HashSet::new();
  let mut names: Vec<String> = WHOLE_HANDLES.iter().map(ToString::to_string).collect();
  taken.extend(names.iter().cloned());
  while names.len() < count {
    let name = username(rng);
    if taken.insert(name.clone()) {
      names.push(name);
    }
  }
  names.truncate(count);
  names
    .into_iter()
    .map(|username| {
      let hidden: String = (0..5)
        .map(|_| char::from(rng.random_range(b'a'..=b'z')))
        .collect();
      Peer {
        username,
        country: rng
          .random_bool(0.7)
          .then(|| pick(rng, COUNTRIES).to_string()),
        // most between 100 kB/s and 3 MB/s, a few much faster
        speed: if rng.random_bool(0.1) {
          rng.random_range(5_000_000..40_000_000)
        } else {
          rng.random_range(100_000..3_000_000)
        },
        root: format!("@@{hidden}\\{}", pick(rng, SHARE_ROOTS)),
      }
    })
    .collect()
}

/// An album of 8 to 20 files: its tracks, and now and then a cover, a cue sheet and a rip log.
pub fn album(rng: &mut StdRng) -> Album {
  let total: u32 = Format::ALL.iter().map(|(_, weight)| weight).sum();
  let mut roll = rng.random_range(0..total);
  let format = Format::ALL
    .iter()
    .find_map(|(format, weight)| {
      if roll < *weight {
        return Some(*format);
      }
      roll -= weight;
      None
    })
    .expect("the roll is under the total of the weights");
  let mut extras = Vec::new();
  if rng.random_bool(0.4) {
    extras.push(Track {
      name: pick(rng, &["cover.jpg", "folder.jpg", "front.png"]).to_string(),
      size: rng.random_range(80_000..4_000_000),
      seconds: None,
    });
  }
  if format.resolution().is_some() && rng.random_bool(0.3) {
    for name in ["album.cue", "rip.log"] {
      extras.push(Track {
        name: name.to_string(),
        size: rng.random_range(900..20_000),
        seconds: None,
      });
    }
  }
  let files = rng.random_range(8..=20usize);
  let mut tracks: Vec<Track> = (1..=files - extras.len())
    .map(|number| {
      let seconds = rng.random_range(95..560);
      let audio = u64::from(seconds) * u64::from(format.bit_rate()) * 125;
      Track {
        name: format!("{number:02} - {}.{}", title(rng), format.extension()),
        // the tags and the padding
        size: audio + rng.random_range(20_000..400_000),
        seconds: Some(seconds),
      }
    })
    .collect();
  tracks.extend(extras);
  let year = rng.random_range(1958..=2026);
  Album {
    artist: pick(rng, ARTISTS).to_string(),
    title: format!(
      "{} ({year}){}{}",
      title(rng),
      pick(rng, EDITIONS),
      format.tag()
    ),
    format,
    tracks,
  }
}

/// Something said in a chat.
pub fn saying(rng: &mut StdRng) -> String {
  pick(rng, SAYINGS).to_string()
}

/// A search someone would type for `album`.
pub fn search_text(rng: &mut StdRng, album: &Album) -> String {
  let artist = album.artist.to_lowercase();
  // the album's name without its year and what follows it
  let name = album.title.split(" (").next().unwrap_or(&album.title);
  match rng.random_range(0..4) {
    0 => artist,
    1 => format!("{} {name}", album.artist),
    2 => format!("{artist} flac"),
    _ => format!("{artist} -live"),
  }
}

/// `count` times between `start` and `end` in order, most of them seconds after the one before
/// as in one sitting, the sittings hours to days apart.
pub fn bursts(
  rng: &mut StdRng,
  start: DateTime<Utc>,
  end: DateTime<Utc>,
  count: usize,
) -> Vec<DateTime<Utc>> {
  let span = (end - start).num_seconds().max(1);
  let mut offsets: Vec<i64> = (0..count).map(|_| rng.random_range(0..span)).collect();
  offsets.sort_unstable();
  // messages of one sitting follow each other closely
  for i in 1..offsets.len() {
    if rng.random_bool(0.85) {
      offsets[i] = (offsets[i - 1] + rng.random_range(2..90)).min(span);
    }
  }
  offsets.sort_unstable();
  offsets
    .into_iter()
    .map(|offset| start + Duration::seconds(offset))
    .collect()
}
