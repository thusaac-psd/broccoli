//! Every key the plugin provides is named in the user's language.

use crate::common::{E2eTestApp, assert_provided_keys_named};

/// Every contest type, problem type and checker format the plugin registers
/// has its `identifier.<kind>.<key>` text in every pack it ships, so no
/// picker or page shows a raw key in any language.
#[tokio::test(flavor = "multi_thread")]
async fn every_key_it_provides_is_named_in_every_pack_it_ships() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    assert_provided_keys_named(&app, "communication-evaluator").await;
}
