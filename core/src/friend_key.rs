//! The key by which the friends service knows this player. Windows encrypts it for the current user.
use crate::account::dpapi;
use std::{fs, path::Path};
use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};

pub fn friend_key(root: &Path) -> Option<String> {
    let key = String::from_utf8(dpapi(&fs::read(root.join("friends.dat")).ok()?, false)?).ok()?;
    (key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit())).then_some(key)
}
pub fn new_friend_key(root: &Path) -> Result<String, String> {
    let mut b = [0u8; 32];
    let fail = || "Couldn't save your friends key on this PC.".to_string();
    unsafe { BCryptGenRandom(None, &mut b, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok().map_err(|_| fail())?;
    let key: String = b.iter().map(|b| format!("{b:02x}")).collect();
    fs::write(root.join("friends.dat"), dpapi(key.as_bytes(), true).ok_or_else(fail)?).map_err(|_| fail())?;
    Ok(key)
}
pub fn forget_friend_key(root: &Path) {
    let _ = fs::remove_file(root.join("friends.dat"));
}

#[test]
fn a_key_comes_back_and_is_not_readable_in_the_file() {
    let d = std::env::temp_dir().join(format!("overgrove-key-{}", std::process::id()));
    fs::create_dir_all(&d).unwrap();
    let k = new_friend_key(&d).unwrap();
    assert!(friend_key(&d).as_ref() == Some(&k) && !fs::read(d.join("friends.dat")).unwrap().windows(16).any(|w| w == &k.as_bytes()[..16]));
    forget_friend_key(&d);
    assert_eq!(friend_key(&d), None);
    fs::remove_dir_all(d).unwrap();
}
