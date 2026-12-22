use anyhow::Result;
use async_trait::async_trait;

use crate::event::GenericEvent;

pub enum HookAction {
    Pass,
    Stop,
    Modified(GenericEvent),
    Reject(String),
}

// `async_trait` marks each method `#[must_use]` on top of its boxed future.
#[allow(clippy::double_must_use)]
#[async_trait]
pub trait GenericHook: Send + Sync {
    type Context: Send + Sync + 'static;

    fn id(&self) -> &str;
    fn topics(&self) -> &[String];

    async fn on_event(&self, ctx: Self::Context, e: &GenericEvent) -> Result<HookAction>;
}
