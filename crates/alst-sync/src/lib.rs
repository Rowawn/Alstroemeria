//! LAN sync (SPEC §9): the wire protocol, the session state machine, and the Noise/TCP transport.
//! Pure Rust, no Tauri. Everything that touches synced tables goes through `alst_core::Store`.

pub mod assets;
pub mod discovery;
pub mod failure;
pub mod noise;
pub mod peers;
pub mod proto;
pub mod service;
pub mod session;

pub use failure::{Failure, Refusal};
pub use proto::{Msg, Transport};
pub use session::{Outcome, PeerInfo, Role, SessionConfig, run};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Store(#[from] alst_core::Error),
    #[error("connection: {0}")]
    Io(std::io::Error),
    #[error("protocol: {0}")]
    Protocol(String),
    /// Pairing did not go through; the text is meant for the user.
    #[error("{0}")]
    Refused(String),
    #[error("The other device closed the connection.")]
    Closed,
    /// The reason is known. Shown without the device's name; `Failure::message` puts it in.
    #[error("{}", .0.message(""))]
    Failed(Failure),
}

pub type Result<T> = std::result::Result<T, Error>;

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        use std::io::ErrorKind::*;
        match e.kind() {
            UnexpectedEof | ConnectionReset | ConnectionAborted | BrokenPipe => Error::Closed,
            _ => Error::Io(e),
        }
    }
}
