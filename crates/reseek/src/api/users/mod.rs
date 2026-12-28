//! The users routes: asking the network about a user, the directory of users we know with our
//! notes and groups for them, the groups themselves, and blocking. A username is the
//! `{username}` path segment, or `?username=` when given, which reaches names a path cannot hold
//! such as `..`.
//!
//! Reading takes the ReadOnly role and changing what we keep about a user, their groups
//! included, ReadWrite; forgetting a user, importing blocks, giving privileges and changing the
//! picture a group is shown take Administrator.

mod answers;
mod blocking;
mod country;
mod directory;
mod groups;
mod network;
mod privileges;

pub(super) use answers::picture_url as group_picture_url;

use utoipa_axum::router::OpenApiRouter;

use crate::app::AppState;

/// The users routes.
pub fn routes() -> OpenApiRouter<AppState> {
  network::routes()
    .merge(directory::routes())
    .merge(groups::routes())
    .merge(answers::routes())
    .merge(country::routes())
    .merge(blocking::routes())
    .merge(privileges::routes())
}
