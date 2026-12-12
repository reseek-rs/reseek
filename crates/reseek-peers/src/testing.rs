//! What the daemon's tests reach in the answers that a peer's request does not show them: the
//! files a search would offer before the answer needs a logged-in client, and the browse caches
//! being written. Also the picture the profile tests upload.

#![allow(clippy::unwrap_used, reason = "a test fails at the unwrap that breaks")]

use std::time::Instant;

use image::ImageEncoder;
use reseek_shares::{View, lock};
use soulseek_client::soulseek_proto::SearchQuery;

use crate::Edges;

/// A `width` by `height` PNG of one `pixel` color.
pub fn png(width: u32, height: u32, pixel: image::Rgba<u8>) -> Vec<u8> {
  let image = image::RgbaImage::from_pixel(width, height, pixel);
  let mut bytes = Vec::new();
  image::codecs::png::PngEncoder::new(&mut bytes)
    .write_image(&image, width, height, image::ExtendedColorType::Rgba8)
    .unwrap();
  bytes
}

/// The names of the files a search for `text` by `username` would be offered, `None` when it is
/// turned away or nothing matches. A search's reply needs a logged-in client, which a test of
/// what the shares, the filters and the blocks let through has none of.
pub async fn matched(edges: &Edges, username: &str, text: &str) -> Option<Vec<String>> {
  let options = edges.config.current();
  let query = SearchQuery::parse(text);
  let found =
    crate::search::matches(edges, &options.values, username, 1, &query, Instant::now()).await?;
  Some(
    found
      .files
      .into_iter()
      .map(|file| file.filename.as_str().to_string())
      .collect(),
  )
}

/// Waits until no browse writes the cache of `view`, then holds it as a browse writing it does,
/// until the returned value is dropped. A test makes a browse of `view` wait this way, which no
/// real write lasts long enough for.
pub async fn hold_rewrite(edges: &Edges, view: &View) -> impl Sized {
  edges.rebuilding.hold(view).await
}

/// How many views a browse holds or waits for the lock of. A test checks that a view nobody
/// holds is forgotten.
pub fn rewriting_views(edges: &Edges) -> usize {
  lock(&edges.rebuilding.0).len()
}
