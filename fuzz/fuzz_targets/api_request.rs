#![no_main]

use api_types::analysis::{AnalysisBatch, SetAnalysisOverride};
use api_types::application::{DisconnectReason, StatusChange};
use api_types::auth::session::LoginRequest;
use api_types::auth::tokens::{CreateToken, UpdateToken};
use api_types::events::SampleEvent;
use api_types::files::FileTokenRequest;
use api_types::live::{LiveFrame, LiveTopics};
use api_types::messaging::conversations::ConversationDraft;
use api_types::messaging::rooms::{JoinRoom, ReadMarker, RoomMemberName, TickerText};
use api_types::messaging::{ChatPin, MessageText, NotifySetting};
use api_types::options::{FilePatch, FileReplace, FileValidate, OptionsPatch};
use api_types::profile::PasswordChange;
use api_types::search::{AddWishlistItem, SearchRequest};
use api_types::transfers::{
  BulkRequest, EnqueueDownloadJobRequest, MoveQueuedDownloads, SendFilesRequest, SpeedLimitsSwitch,
  TransferState,
};
use api_types::users::blocking::{Block, BlockRequest};
use api_types::users::{
  BuddyChange, DirectoryRequest, GroupMove, PrivilegesGift, UserGroups, UserNotes,
};
use libfuzzer_sys::fuzz_target;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// A body that reads as `T` must write back to JSON that reads as the same value.
// no Debug bound: a body that holds a password has none, and libFuzzer keeps the input
fn round_trip<T: Serialize + DeserializeOwned + PartialEq>(data: &[u8]) {
  let Ok(value) = serde_json::from_slice::<T>(data) else {
    return;
  };
  let written = serde_json::to_vec(&value).expect("a read value writes");
  let again: T = serde_json::from_slice(&written).expect("a written value reads");
  assert!(again == value, "the value changed across a round trip");
}

// first byte: which request body or frame the rest is read as
fuzz_target!(|data: &[u8]| {
  let Some((&kind, rest)) = data.split_first() else {
    return;
  };
  match kind % 40 {
    0 => round_trip::<OptionsPatch>(rest),
    1 => round_trip::<FilePatch>(rest),
    2 => round_trip::<FileReplace>(rest),
    3 => round_trip::<FileValidate>(rest),
    4 => round_trip::<TransferState>(rest),
    5 => round_trip::<LoginRequest>(rest),
    6 => round_trip::<CreateToken>(rest),
    7 => round_trip::<UpdateToken>(rest),
    8 => round_trip::<SearchRequest>(rest),
    9 => round_trip::<EnqueueDownloadJobRequest>(rest),
    10 => round_trip::<BulkRequest>(rest),
    11 => round_trip::<BlockRequest>(rest),
    12 => round_trip::<Vec<Block>>(rest),
    13 => round_trip::<JoinRoom>(rest),
    14 => round_trip::<MessageText>(rest),
    15 => round_trip::<NotifySetting>(rest),
    16 => round_trip::<UserGroups>(rest),
    17 => round_trip::<GroupMove>(rest),
    18 => round_trip::<FileTokenRequest>(rest),
    19 => round_trip::<SetAnalysisOverride>(rest),
    20 => round_trip::<AnalysisBatch>(rest),
    21 => round_trip::<DisconnectReason>(rest),
    22 => round_trip::<StatusChange>(rest),
    23 => round_trip::<SampleEvent>(rest),
    24 => round_trip::<LiveTopics>(rest),
    25 => round_trip::<ConversationDraft>(rest),
    26 => round_trip::<ReadMarker>(rest),
    27 => round_trip::<RoomMemberName>(rest),
    28 => round_trip::<TickerText>(rest),
    29 => round_trip::<Vec<ChatPin>>(rest),
    30 => round_trip::<PasswordChange>(rest),
    31 => round_trip::<AddWishlistItem>(rest),
    32 => round_trip::<SendFilesRequest>(rest),
    33 => round_trip::<MoveQueuedDownloads>(rest),
    34 => round_trip::<SpeedLimitsSwitch>(rest),
    35 => round_trip::<BuddyChange>(rest),
    36 => round_trip::<UserNotes>(rest),
    37 => round_trip::<DirectoryRequest>(rest),
    38 => round_trip::<PrivilegesGift>(rest),
    _ => round_trip::<LiveFrame>(rest),
  }
});
