//! The country database, for the attribution its license asks for where its countries are shown.

use api_types::users::{CountryDatabase, CountrySource};
use axum::extract::State;
use reseek_config::{CountryDatabase as Configured, DBIP_COUNTRY_LITE};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::Json;
use crate::app::AppState;
use crate::http::auth::{AnyRole, Authorized};

/// The country database route.
pub fn routes() -> OpenApiRouter<AppState> {
  OpenApiRouter::new().routes(routes!(country_database))
}

/// Where the countries of users' addresses come from, and when the database was last refreshed.
#[utoipa::path(
  get, path = "/users/country-database", tag = "users",
  responses((status = 200, body = CountryDatabase), (status = 401, body = api_types::ErrorBody))
)]
async fn country_database(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
) -> Json<CountryDatabase> {
  Json(CountryDatabase {
    source: source(&app.config.current().values.users.country_database),
    refreshed_at: app.countries.refreshed_at(),
  })
}

/// The kind of source `configured` is, DB-IP Lite told apart from any other URL.
fn source(configured: &Configured) -> CountrySource {
  match configured {
    Configured::Off => CountrySource::Off,
    Configured::Url(url) if url == DBIP_COUNTRY_LITE => CountrySource::DbIpLite,
    Configured::Url(_) => CountrySource::Url,
    Configured::File(_) => CountrySource::File,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  // asked of the function, since a daemon that names DB-IP Lite downloads it
  #[test]
  fn the_default_database_is_the_one_that_asks_for_attribution() {
    assert_eq!(source(&Configured::default()), CountrySource::DbIpLite);
    let other = Configured::from("https://geo.example/country.mmdb");
    assert_eq!(source(&other), CountrySource::Url);
  }
}
