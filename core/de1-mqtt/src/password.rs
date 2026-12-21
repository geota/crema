//! The broker password Crema makes (B4): the shells draw the random bytes
//! from the platform's secure source, and this formats them the same way on
//! both.

/// 32 characters with no lookalikes: no `0`, `1`, `l` or `o`.
pub const PASSWORD_ALPHABET: &[u8; 32] = b"23456789abcdefghijkmnpqrstuvwxyz";
/// Characters in a password: 100 bits.
pub const PASSWORD_CHARS: usize = 20;
/// The username on Android.
pub const USERNAME_ANDROID: &str = "crema";
/// The username on web, so the two can be revoked apart.
pub const USERNAME_WEB: &str = "crema-web";

/// A password from [`PASSWORD_CHARS`] random bytes, in groups of four
/// joined by `-` (`tq7m-kd2x-9fhw-p4cz-r8ne`). The dashes are part of it.
/// Each byte gives one character (its low 5 bits: 256 is a multiple of 32,
/// so every character is as likely).
///
/// # Errors
///
/// When there aren't exactly [`PASSWORD_CHARS`] bytes.
pub fn format_broker_password(bytes: &[u8]) -> Result<String, String> {
    if bytes.len() != PASSWORD_CHARS {
        return Err(format!(
            "A password needs {PASSWORD_CHARS} random bytes, not {}",
            bytes.len()
        ));
    }
    let chars: Vec<char> = bytes
        .iter()
        .map(|b| char::from(PASSWORD_ALPHABET[usize::from(b & 31)]))
        .collect();
    Ok(chars
        .chunks(4)
        .map(|group| group.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join("-"))
}
