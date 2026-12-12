use std::time::{Duration, SystemTime};

use reseek::testing::app;
use reseek_transfer_records::fixtures::transfer_snapshot;
use reseek_transfer_records::shown::ShownSpeeds;
use soulseek_client::transfer::State;

#[tokio::test]
async fn the_speed_of_a_transfer_under_way_is_the_speed_it_shows() {
  let app = app("", &[]).await;
  let shown = ShownSpeeds::default();
  let mut transfer = transfer_snapshot();
  transfer.state = State::InProgress;
  (transfer.size, transfer.start_offset) = (10_000, 0);
  transfer.bytes_transferred = 3000;
  transfer.start_time = Some(SystemTime::now() - Duration::from_secs(2));
  transfer.average_speed = 777.0;
  let speed = shown.progressed(&transfer);
  let family = app.state.telemetry.metrics().transfers();
  family.uploads.pace(std::slice::from_ref(&transfer), &shown);
  assert_eq!(family.uploads.figures().in_progress.total_speed, speed);
}
