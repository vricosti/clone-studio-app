//! The stage: the assistant's interface in a browser page the host drives
//! (`docs/stage.md`). The host pushes scenes built from a fixed catalogue
//! of blocks and receives the user's events over a WebSocket on 127.0.0.1.
//!
//! - [`protocol`]: the messages and nodes, as on the wire.
//! - [`scene`]: the catalogue and the checks of a model's scene, events and
//!   patches.
//! - [`session`]: the current scene and `rev`, presence (and the press on
//!   it, `host-presence`), pages, the pending `ui_ask`, approval cards,
//!   host-bound blocks.
//! - [`approvals`]: the trusted approval cards and what an answer needs.
//! - [`server`]: HTTP and WebSocket, with their checks.
//! - [`files`]: the page's files.
//! - [`browser`]: opening the page in an app-mode browser window.
//! - [`StageWindow`]: what the tools need to open and close that window.
//!
//! **Trust.** Model scenes are untrusted, always: [`scene::parse_scene`]
//! never marks a node trusted and refuses the marker, `host-` ids and
//! unknown props. Trusted nodes exist only in approval cards, built by the
//! host's code, outside the scene. Consent and approvals are decided in
//! [`approvals`] from events on those cards; nothing from a model, a spoken
//! answer or a `custom` iframe reaches them.

pub mod approvals;
pub mod browser;
#[cfg(debug_assertions)]
pub mod dev;
pub mod files;
pub mod install_scene;
pub mod paste;
pub mod protocol;
pub mod scene;
pub mod server;
pub mod session;

pub use approvals::{Approval, ApprovalHost, Consent, Decision};
pub use files::StaticFiles;
pub use protocol::{
    Activity, AudioSource, IGNORED_ACTION_ID, IgnoredOffer, Node, PresenceState, PresenceStyle,
    PressAction, Role, ServerMsg, Tone,
};
pub use server::{BadAncestor, Framing, StageServer, StageStartError, page_url, start};
pub use session::{
    Answer, Ask, AskError, INSTALL_UPDATE_EVERY, IgnoredHost, LinkHost, PasteHost, PresenceHost,
    Stage,
};

/// The browser window of the stage, as the host drives it ("affiche-toi",
/// "cache-toi").
#[async_trait::async_trait]
pub trait StageWindow: Send + Sync + 'static {
    /// Opens the stage, or brings it to the front if it is open. Returns
    /// what happened, in plain words.
    async fn open(&self) -> crate::ApiResult<String>;
    async fn close(&self) -> crate::ApiResult<String>;
}
