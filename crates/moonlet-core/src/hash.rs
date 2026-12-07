//! Bytes as lowercase hex, and the SHA-256 of bytes so: one build for a
//! page's version (X65), a snapshot's files (X65) and a phone's token (X39).

use sha2::{Digest, Sha256};

/// `bytes` as lowercase hex, two digits each.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The 32 bytes of a SHA-256 written as [`hex`] writes it: 64 lowercase
/// hex digits, nothing else.
pub fn sha256_from_hex(s: &str) -> Option<[u8; 32]> {
    let digits = s.as_bytes();
    if digits.len() != 64 || !digits.iter().all(|d| d.is_ascii_digit() || (b'a'..=b'f').contains(d)) {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

/// The SHA-256 of `data`, in lowercase hex.
pub fn sha256_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A SHA-256 in lowercase hex reads back as its 32 bytes; anything else
    /// (another length, upper case, a sign) is no SHA-256.
    #[test]
    fn a_sha256_reads_back_from_its_lowercase_hex_only() {
        // `printf abc | shasum -a 256`
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let bytes = sha256_from_hex(abc).unwrap();
        assert_eq!(bytes[..4], [0xba, 0x78, 0x16, 0xbf]);
        assert_eq!(hex(&bytes), abc);
        for bad in ["", &abc[..62], &abc.to_uppercase(), &format!("{}+1", &abc[..62]), &format!("{abc}00")] {
            assert_eq!(sha256_from_hex(bad), None, "{bad}");
        }
    }
}
