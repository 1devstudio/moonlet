//! How a synced folder's versions travel between hosts (X142 stack B): a
//! bundle carries a manifest and the blobs the other side lacks, each
//! length capped before it is read.

use std::collections::BTreeMap;

use crate::synced_folder::{Blob, Checked, Manifest, Refused};

/// The most a bundle's manifest takes: [`crate::synced_folder::MAX_FILES`]
/// files of at most 1,214 bytes each (path, two stamps, a blob id), with
/// room to spare.
pub const MANIFEST_CAP: u64 = 8 * 1024 * 1024;

const MAGIC: &[u8; 4] = b"MSB1";

/// A bundle as it came: a manifest not yet checked, and its blobs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bundle {
    pub manifest: Manifest,
    pub blobs: BTreeMap<Blob, Vec<u8>>,
}

/// The byte form of a bundle: magic, the manifest's length and bytes, the
/// blob count, then each blob's id, length and bytes.
pub fn encode_bundle(m: &Checked, blobs: &BTreeMap<Blob, Vec<u8>>) -> Vec<u8> {
    let manifest = crate::synced_folder::encode(m);
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&(manifest.len() as u32).to_be_bytes());
    out.extend_from_slice(&manifest);
    out.extend_from_slice(&(blobs.len() as u32).to_be_bytes());
    for (id, bytes) in blobs {
        out.extend_from_slice(&id.0);
        out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        out.extend_from_slice(bytes);
    }
    out
}

/// A bundle from its byte form. Each length is checked before what it
/// counts is read: the manifest against [`MANIFEST_CAP`], a blob against
/// [`crate::synced_store::BLOB_CAP`], and the blobs together against
/// [`crate::synced_store::WIKI_CAP`].
pub fn decode_bundle(bytes: &[u8]) -> Result<Bundle, Refused> {
    use crate::synced_store::{BLOB_CAP, WIKI_CAP};
    let mut r = bytes;
    let mut take = |n: u64| -> Result<&[u8], Refused> {
        if (r.len() as u64) < n {
            return Err(Refused::Malformed);
        }
        let (head, rest) = r.split_at(n as usize);
        r = rest;
        Ok(head)
    };
    let len = |b: &[u8]| u64::from(u32::from_be_bytes(b.try_into().expect("four bytes")));
    if take(4)? != MAGIC {
        return Err(Refused::Malformed);
    }
    let manifest_len = len(take(4)?);
    if manifest_len > MANIFEST_CAP {
        return Err(Refused::TooBig);
    }
    let manifest = crate::synced_folder::decode(take(manifest_len)?)?;
    let count = len(take(4)?);
    if count > crate::synced_folder::MAX_FILES as u64 {
        return Err(Refused::TooMany);
    }
    let (mut blobs, mut total) = (BTreeMap::new(), 0u64);
    for _ in 0..count {
        let id = Blob(take(32)?.try_into().expect("32 bytes"));
        let n = len(take(4)?);
        total += n;
        if n > BLOB_CAP || total > WIKI_CAP {
            return Err(Refused::TooBig);
        }
        if blobs.last_key_value().is_some_and(|(last, _)| *last >= id) {
            return Err(Refused::NotCanonical);
        }
        blobs.insert(id, take(n)?.to_vec());
    }
    if !r.is_empty() {
        return Err(Refused::Malformed);
    }
    Ok(Bundle { manifest, blobs })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synced_folder::{Version, check};
    use crate::synced_store::{BLOB_CAP, WIKI_CAP};
    use moonlet_proto::types::Stamp;

    const T0: u64 = 1_794_823_200_000;

    fn hex(s: &str) -> Vec<u8> {
        let s: String = s.split_whitespace().collect();
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    /// SHA-256 of `abc`, from FIPS 180-2's worked example.
    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn one_page() -> Checked {
        let v = Version { stamp: Stamp { ms: T0, n: 1, member: "mini".into() }, blob: Some(Blob(hex(ABC).try_into().unwrap())), base: None };
        check(Manifest::from([("index.md".to_string(), v)]), |_| true).unwrap()
    }

    /// One page and its blob, as bytes worked out by hand.
    #[test]
    fn a_bundle_has_one_byte_form() {
        let id = Blob(hex(ABC).try_into().unwrap());
        let bytes = encode_bundle(&one_page(), &BTreeMap::from([(id, b"abc".to_vec())]));
        let manifest = format!(
            "4d534631 00000001 0008 696e6465782e6d64 {:016x} 00000001 04 6d696e69 01 {ABC} 00",
            T0
        );
        let want = hex(&format!("4d534231 {:08x} {manifest} 00000001 {ABC} 00000003 616263", hex(&manifest).len()));
        assert_eq!(bytes, want);
        let back = decode_bundle(&bytes).unwrap();
        assert_eq!(back.manifest, one_page().files().clone());
        assert_eq!(back.blobs, BTreeMap::from([(id, b"abc".to_vec())]));
    }

    /// Lengths past their caps are refused from the length alone: none of
    /// these bundles holds the bytes it claims.
    #[test]
    fn a_bundle_is_refused_by_its_lengths_before_their_bytes_are_read() {
        let head = |manifest_len: u64| [b"MSB1".as_slice(), &(manifest_len as u32).to_be_bytes()].concat();
        assert_eq!(decode_bundle(&head(8 * 1024 * 1024 + 1)), Err(Refused::TooBig));
        let m = encode_bundle(&one_page(), &BTreeMap::new());
        let blob = |len: u64| [&m[..m.len() - 4], &1u32.to_be_bytes(), &[7u8; 32], &(len as u32).to_be_bytes()].concat();
        assert_eq!(decode_bundle(&blob(BLOB_CAP + 1)), Err(Refused::TooBig));
        assert_eq!(decode_bundle(&blob(BLOB_CAP)), Err(Refused::Malformed), "at the cap, only cut short");
        // 65 blobs of 1 MiB pass 64 MiB, refused at the 65th's length.
        let mut many = [&m[..m.len() - 4], &65u32.to_be_bytes()].concat();
        for n in 0..64u8 {
            many.extend_from_slice(&[n; 32]);
            many.extend_from_slice(&(BLOB_CAP as u32).to_be_bytes());
            many.extend(std::iter::repeat_n(n, BLOB_CAP as usize));
        }
        assert_eq!(64 * BLOB_CAP, WIKI_CAP);
        many.extend_from_slice(&[64u8; 32]);
        many.extend_from_slice(&1u32.to_be_bytes());
        assert_eq!(decode_bundle(&many), Err(Refused::TooBig));
        assert_eq!(decode_bundle(&[&m[..], b"x"].concat()), Err(Refused::Malformed), "bytes after its end");
        let mut twice = [&m[..m.len() - 4], &2u32.to_be_bytes()].concat();
        for _ in 0..2 {
            twice.extend_from_slice(&[1u8; 32]);
            twice.extend_from_slice(&1u32.to_be_bytes());
            twice.push(b'x');
        }
        assert_eq!(decode_bundle(&twice), Err(Refused::NotCanonical), "a blob twice");
    }
}
