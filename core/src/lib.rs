//! Overgrove's launching engine: instances, downloads, Java, the game process and server pings.
//! Every failure comes back as a plain-English message a player can act on.

mod account;
pub mod bedrock;
mod discord;
mod dress;
mod java;
mod kinds;
mod launch;
mod loaders;
mod meta;
mod net;
mod ping;
mod realms;
mod repair;
pub mod recap;
pub mod skins;
mod store;
mod transfer;

pub use account::{Account, AccountKind, Accounts, Proof, SignIn, SignInStatus, ely_signin};
pub use bedrock::{Version, download as bedrock_download, download_url as bedrock_download_url, find as bedrock_find, is_downloaded as bedrock_is_downloaded, versions as bedrock_versions};
pub use discord::{Discord, Presence};
pub use dress::Dress;
pub use java::{JavaRuntime, detect_javas, install_adoptium};
pub use kinds::{KINDS, has_demo};
pub use launch::{horizon::{horizon_fit, horizon_versions}, horizon_apis, Launch, Phase, Player, Status, Steps, step};
pub use loaders::{LoaderVersion, loader_versions};
pub use meta::{VersionInfo, client_jar, versions};
pub use ping::{Ping, ping};
pub use realms::{Realm, realms};
pub use recap::{day_of, month_day, recap};
pub use repair::{Repair, repair};
pub use skins::{Cape, capes, ely_skin, set_cape, set_skin};
pub use store::{Instance, Loader, ModList, Platform, Server, SessionRecord, Settings, Store, VisualProfile};
pub use transfer::{Export, Found, Progress, duplicate, export, find_profiles, import_file, import_found};
