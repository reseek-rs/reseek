//! The event log calls.

use api_types::Page;
use api_types::events::{EventRecord, EventType, EventsQuery, SampleEvent};

use super::{Client, Result, Route, json};

impl Client {
  /// `GET /events`: a page of the event log, with how many events match.
  pub async fn events(&self, query: &EventsQuery) -> Result<Page<EventRecord>> {
    json(self.get(Route::new("events").query(query)?)).await
  }

  /// `POST /events/{type}`: raises a sample event whose texts start with `prefix`.
  pub async fn raise_sample_event(
    &self,
    event_type: EventType,
    prefix: &str,
  ) -> Result<EventRecord> {
    let route = Route::new("events").segment(event_type.name());
    let body = SampleEvent {
      prefix: prefix.to_string(),
    };
    json(self.post(route).json(&body)).await
  }
}
