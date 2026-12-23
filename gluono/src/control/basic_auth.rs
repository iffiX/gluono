//! The service's Basic authentication: the password of an `Authorization`
//! header, and its comparison with the machine key in constant time.

use std::hint::black_box;

use sha2::{Digest, Sha256};

use crate::config::Secret;

/// Returns the password of a Basic `Authorization` value, or `None` for a
/// value of another scheme or one that does not decode.
pub(super) fn basic_password(value: &str) -> Option<String> {
    let (scheme, encoded) = value.trim().split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("basic") {
        return None;
    }
    let decoded = String::from_utf8(decode_base64(encoded.trim())?).ok()?;
    let (_, password) = decoded.split_once(':')?;
    Some(password.to_owned())
}

/// Returns whether a password is the machine key. The time it takes depends
/// on neither value: both are hashed, and every byte of the hashes is
/// compared.
pub(super) fn is_machine_key(password: &str, machine_key: &Secret) -> bool {
    let given = Sha256::digest(password.as_bytes());
    let expected = Sha256::digest(machine_key.expose().as_bytes());
    let difference = given
        .iter()
        .zip(expected.iter())
        .fold(0_u8, |difference, (a, b)| difference | black_box(a ^ b));
    black_box(difference) == 0
}

/// Returns the bytes of standard base64 text with its padding, or `None`
/// for text that is no such encoding.
fn decode_base64(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(4) {
        return None;
    }
    let body = text.trim_end_matches('=');
    if text.len() - body.len() > 2 {
        return None;
    }
    let mut bytes = Vec::with_capacity(body.len() * 3 / 4);
    let mut buffer = 0_u32;
    let mut bits = 0;
    for character in body.bytes() {
        let value = match character {
            b'A'..=b'Z' => character - b'A',
            b'a'..=b'z' => character - b'a' + 26,
            b'0'..=b'9' => character - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((buffer >> bits) as u8);
        }
    }
    Some(bytes)
}

#[cfg(test)]
// A test fails by panicking.
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;

    #[test]
    fn base64_decodes_with_each_padding() {
        assert_eq!(decode_base64("").unwrap(), b"");
        assert_eq!(decode_base64("Zg==").unwrap(), b"f");
        assert_eq!(decode_base64("Zm8=").unwrap(), b"fo");
        assert_eq!(decode_base64("Zm9v").unwrap(), b"foo");
        assert_eq!(decode_base64("+/+/").unwrap(), [0xfb, 0xff, 0xbf]);
        for text in ["Zg", "Zg===", "Z===", "Zm9v!A==", "Zm 9v"] {
            assert_eq!(decode_base64(text), None, "{text}");
        }
    }

    #[test]
    fn the_password_is_after_the_first_colon() {
        // gluono:key:with:colons
        assert_eq!(
            basic_password("Basic Z2x1b25vOmtleTp3aXRoOmNvbG9ucw==").unwrap(),
            "key:with:colons"
        );
        assert_eq!(
            basic_password("basic  Z2x1b25vOjEyMzQ1Njc4").unwrap(),
            "12345678"
        );
        for value in [
            "Bearer Z2x1b25vOjEyMzQ1Njc4",
            "Basic",
            "Basic !!",
            "Basic Z2x1b25v",
        ] {
            assert_eq!(basic_password(value), None, "{value}");
        }
    }

    #[test]
    fn only_the_machine_key_matches() {
        let key = Secret::new("0123456789abcdef".to_owned());
        assert!(is_machine_key("0123456789abcdef", &key));
        for password in [
            "",
            "0123456789abcde",
            "0123456789abcdeF",
            "0123456789abcdef0",
        ] {
            assert!(!is_machine_key(password, &key), "{password}");
        }
    }
}
