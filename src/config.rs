//! The few values that belong to whoever publishes Overgrove. None of them is a secret.

/// Microsoft "Application (client) ID". While this is empty, sign-in, offline accounts and capes stay locked.
pub const MICROSOFT_APP: &str = match option_env!("OVERGROVE_MICROSOFT_APP") { Some(v) => v, None => "" };
/// Discord application ID, for the "Playing" status. While this is empty, Discord is left alone.
pub const DISCORD_APP: &str = match option_env!("OVERGROVE_DISCORD_APP") { Some(v) => v, None => "1587854038949437595" };
/// "owner/name" on GitHub. While this is empty, there are no updates, and bug reports are copied instead of opened.
pub const REPOSITORY: &str = match option_env!("OVERGROVE_REPOSITORY") { Some(v) => v, None => "daniil-ship/overgrove-offline" };
/// Where the friends service answers, see `service/`. While this is empty, friends lists are left out.
pub const FRIENDS: &str = match option_env!("OVERGROVE_FRIENDS") { Some(v) => v, None => "" };
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
