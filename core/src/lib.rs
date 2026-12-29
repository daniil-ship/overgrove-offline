//! Overgrove's launching engine: instances, downloads, Java, the game process and server pings.
//! Every failure comes back as a plain-English message a player can act on.

mod account;
mod discord;
mod dress;
mod java;
mod launch;
mod loaders;
mod meta;
mod net;
mod ping;
mod repair;
pub mod skins;
mod store;
mod transfer;

pub use account::{Account, AccountKind, Accounts, Proof, SignIn, SignInStatus};
pub use discord::{Discord, Presence};
pub use dress::Dress;
pub use java::{JavaRuntime, detect_javas, install_adoptium};
pub use launch::{Launch, Phase, Player, Status};
pub use loaders::{LoaderVersion, loader_versions};
pub use meta::{VersionInfo, client_jar, versions};
pub use ping::{Ping, ping};
pub use repair::{Repair, repair};
pub use skins::{Cape, capes, set_cape, set_skin};
pub use store::{Instance, Loader, Server, SessionRecord, Settings, Store, VisualProfile};
pub use transfer::{Export, Found, Progress, duplicate, export, find_profiles, import_file, import_found};
