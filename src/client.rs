//! Overgrove's own small in-game mod: the jar is built into the launcher and switched on per instance.
use overgrove_core::{Instance, Loader};
use sha1::{Digest, Sha1};
use std::{fs, io, path::Path, sync::LazyLock};

const JAR: &[u8] = include_bytes!("../client/overgrove-client.jar");
const NAME: &str = "overgrove-client.jar";
pub static SHA1: LazyLock<String> = LazyLock::new(|| Sha1::digest(JAR).iter().map(|b| format!("{b:02x}")).collect());

pub fn fits(i: &Instance) -> bool {
    i.loader == Loader::Fabric && i.version == "26.4.1"
}

pub fn is_on(game: &Path) -> bool {
    game.join("mods").join(NAME).is_file()
}

pub fn turn_on(game: &Path) -> io::Result<()> {
    let mods = game.join("mods");
    let at = mods.join(NAME);
    if fs::read(&at).is_ok_and(|b| b == JAR) {
        return Ok(());
    }
    fs::create_dir_all(&mods)?;
    // written aside first, so the game never sees half a jar
    let part = mods.join("overgrove-client.jar.part");
    fs::write(&part, JAR)?;
    fs::rename(part, at)
}

pub fn turn_off(game: &Path) -> io::Result<()> {
    match fs::remove_file(game.join("mods").join(NAME)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Before a game: our jar is brought up to date, or taken out where it would stop Fabric from starting.
pub fn refresh(i: &Instance, game: &Path) -> io::Result<()> {
    match (is_on(game), fits(i)) {
        (false, _) => Ok(()),
        (true, true) => turn_on(game),
        (true, false) => turn_off(game),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_own_jar_is_written_and_removed() {
        let game = std::env::temp_dir().join(format!("overgrove-client-test-{}", std::process::id()));
        let mods = game.join("mods");
        fs::create_dir_all(&mods).unwrap();
        fs::write(mods.join("other.jar"), b"theirs").unwrap();
        fs::write(mods.join(NAME), b"an older copy").unwrap();
        turn_on(&game).unwrap();
        assert!(is_on(&game) && fs::read(mods.join(NAME)).unwrap() == JAR);
        turn_off(&game).unwrap();
        turn_off(&game).unwrap();
        assert!(!is_on(&game));
        assert_eq!(fs::read_dir(&mods).unwrap().count(), 1);
        fs::remove_dir_all(game).unwrap();
    }
}
