pub mod api;
pub mod board_feed;
pub mod ceremony_feed;
pub mod contest;
pub mod delivery_feed;
pub mod run_feed;
pub mod score;
pub mod sealed;
pub mod visibility;

// The wire/domain types and SdkError live in the dependency-light `broccoli-types`
// crate at the bottom of the graph. Re-export them here so the published guest SDK
// surface (`broccoli_server_sdk::types::*`, `::error`, and the prelude) is unchanged
// for every plugin and downstream crate.
/// The one rule for the language a checker source compiles in: the checker
/// plugin compiles by it, and the host derives a problem's checker language
/// by it from the plugin's declared `checker_languages`.
pub use broccoli_types::manifest::checker_language;
pub use broccoli_types::{error, permissions, refusal_codes, types};

#[cfg(not(target_arch = "wasm32"))]
pub mod testing;

#[cfg(feature = "guest")]
pub mod db;
#[cfg(feature = "guest")]
pub mod evaluator;
#[cfg(feature = "guest")]
pub(crate) mod host;
#[cfg(feature = "guest")]
mod sdk;

#[cfg(feature = "guest")]
pub use sdk::*;

pub mod prelude {
    pub use crate::api::{Answer, ApiError, Created, SharedAnswer, parse_body};
    pub use crate::error::SdkError;
    pub use crate::refusal_codes;
    pub use crate::types::*;
    pub use crate::visibility::{DETAIL_TEXT_RESPONSE_LIMIT_BYTES, cap_submission_detail_texts};

    #[cfg(target_arch = "wasm32")]
    pub use crate::api::run_api_handler;
    #[cfg(feature = "guest")]
    pub use crate::contest;
    #[cfg(feature = "guest")]
    pub use crate::db::Params;
    #[cfg(feature = "guest")]
    pub use crate::evaluator;
    #[cfg(feature = "guest")]
    pub use crate::sdk::*;
}
