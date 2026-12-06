//! A folder every host of an account writes (X142 stack B), the pure core:
//! no disk, no store, no network. Each file's version carries the account's
//! hybrid-clock stamp from when this daemon saw the change, never the
//! file's mtime, and the stamp of the version it replaced (`base`). The
//! central host is the one place versions meet: a version on top of the
//! head is a plain update; any other is concurrent, the later stamp wins
//! (ties by member name, the stamp's own order) and the other is handed
//! back to be set aside.

use std::collections::BTreeMap;

use moonlet_proto::types::Stamp;

/// A file's content id: the SHA-256 of its bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Blob(pub [u8; 32]);

/// One version of one file: its blob (`None` for a delete), when its
/// change was seen, and the version it replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub stamp: Stamp,
    pub blob: Option<Blob>,
    pub base: Option<Stamp>,
}

/// A folder's files by path, deletes kept as versions with no blob.
pub type Manifest = BTreeMap<String, Version>;

/// The most files a folder holds, deletes included.
pub const MAX_FILES: usize = 5_000;
/// The longest path, in bytes.
pub const MAX_PATH: usize = 1_024;
/// The most folders a path goes through: `projects/<project>/<page>`.
pub const MAX_DEPTH: usize = 3;
/// The longest member name a stamp may carry, in bytes.
pub const MAX_MEMBER: usize = 64;

const MAGIC: &[u8; 4] = b"MSF1";

/// Why a manifest or a bundle is refused, whole. It names no path and no
/// blob: a refused offer is not looked into further.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Not a manifest: cut short, another format, bytes after its end.
    Malformed,
    /// More than [`MAX_FILES`] files.
    TooMany,
    /// A path or member name past its limit, or empty.
    TooLong,
    /// A path twice, or out of order.
    NotCanonical,
    /// A path the folder's check refuses, a delete's included.
    NotAFile,
    /// A blob whose bytes are not what its id says.
    HashMismatch,
    /// A blob the manifest does not name.
    StrayBlob,
}

/// The one byte form of a manifest: the same files give the same bytes on
/// every host.
pub fn encode(m: &Manifest) -> Vec<u8> {
    fn stamp(out: &mut Vec<u8>, s: &Stamp) {
        out.extend_from_slice(&s.ms.to_be_bytes());
        out.extend_from_slice(&s.n.to_be_bytes());
        out.push(s.member.len() as u8);
        out.extend_from_slice(s.member.as_bytes());
    }
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&(m.len() as u32).to_be_bytes());
    for (path, v) in m {
        out.extend_from_slice(&(path.len() as u16).to_be_bytes());
        out.extend_from_slice(path.as_bytes());
        stamp(&mut out, &v.stamp);
        match &v.blob {
            Some(b) => {
                out.push(1);
                out.extend_from_slice(&b.0);
            }
            None => out.push(0),
        }
        match &v.base {
            Some(s) => {
                out.push(1);
                stamp(&mut out, s);
            }
            None => out.push(0),
        }
    }
    out
}

/// A manifest from its byte form, refused unless the bytes are exactly
/// what [`encode`] makes of it. Every length is checked against its limit
/// before anything is read or allocated for it.
pub fn decode(bytes: &[u8]) -> Result<Manifest, Refused> {
    let mut r = Reader(bytes);
    if r.take(4)? != MAGIC {
        return Err(Refused::Malformed);
    }
    let count = u32::from_be_bytes(r.array()?) as usize;
    if count > MAX_FILES {
        return Err(Refused::TooMany);
    }
    let mut m = Manifest::new();
    for _ in 0..count {
        let len = u16::from_be_bytes(r.array()?) as usize;
        if len == 0 || len > MAX_PATH {
            return Err(Refused::TooLong);
        }
        let path = r.text(len)?;
        let stamp = r.stamp()?;
        let blob = if r.flag()? { Some(Blob(r.array()?)) } else { None };
        let base = if r.flag()? { Some(r.stamp()?) } else { None };
        if m.last_key_value().is_some_and(|(last, _)| *last >= path) {
            return Err(Refused::NotCanonical);
        }
        m.insert(path, Version { stamp, blob, base });
    }
    if !r.0.is_empty() {
        return Err(Refused::Malformed);
    }
    Ok(m)
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Refused> {
        if self.0.len() < n {
            return Err(Refused::Malformed);
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Refused> {
        Ok(self.take(N)?.try_into().expect("took N bytes"))
    }

    fn text(&mut self, n: usize) -> Result<String, Refused> {
        std::str::from_utf8(self.take(n)?).map(str::to_owned).map_err(|_| Refused::Malformed)
    }

    fn flag(&mut self) -> Result<bool, Refused> {
        match self.array::<1>()?[0] {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Refused::Malformed),
        }
    }

    fn stamp(&mut self) -> Result<Stamp, Refused> {
        let ms = u64::from_be_bytes(self.array()?);
        let n = u32::from_be_bytes(self.array()?);
        let len = self.array::<1>()?[0] as usize;
        if len == 0 || len > MAX_MEMBER {
            return Err(Refused::TooLong);
        }
        Ok(Stamp { ms, n, member: self.text(len)? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: u64 = 1_794_823_200_000;

    fn stamp(ms: u64, n: u32, member: &str) -> Stamp {
        Stamp { ms, n, member: member.into() }
    }

    fn hex(s: &str) -> Vec<u8> {
        let s: String = s.split_whitespace().collect();
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    /// One page and one delete, as bytes worked out by hand: magic, count,
    /// then per file its path, stamp, blob and base.
    #[test]
    fn a_manifest_has_one_byte_form() {
        let m = Manifest::from([
            ("index.md".into(), Version { stamp: stamp(T0, 1, "mini"), blob: Some(Blob([0xab; 32])), base: None }),
            ("team/a.md".into(), Version { stamp: stamp(T0 + 1, 0, "lap"), blob: None, base: Some(stamp(T0, 1, "mini")) }),
        ]);
        let want = hex(
            "4d534631 00000002
             0008 696e6465782e6d64 000001a1e3cc9d00 00000001 04 6d696e69
               01 abababababababababababababababababababababababababababababababab 00
             0009 7465616d2f612e6d64 000001a1e3cc9d01 00000000 03 6c6170
               00 01 000001a1e3cc9d00 00000001 04 6d696e69",
        );
        assert_eq!(encode(&m), want);
        assert_eq!(decode(&want), Ok(m));
    }

    /// A length is checked against its limit before anything is read or
    /// allocated for it.
    #[test]
    fn a_length_past_its_limit_is_refused_before_it_is_read() {
        // A path said to be 1,025 bytes long, with none of them sent.
        assert_eq!(decode(&hex("4d534631 00000001 0401")), Err(Refused::TooLong));
        // A member name said to be 65 bytes.
        assert_eq!(decode(&hex("4d534631 00000001 0001 61 000001a1e3cc9d00 00000000 41")), Err(Refused::TooLong));
        // 5,001 files, with none sent.
        assert_eq!(decode(&hex("4d534631 00001389")), Err(Refused::TooMany));
    }

    #[test]
    fn a_manifest_holding_a_path_twice_or_out_of_order_is_refused() {
        let page = "0008 696e6465782e6d64 000001a1e3cc9d00 00000000 01 61 00 00";
        let other = "0009 7465616d2f612e6d64 000001a1e3cc9d00 00000000 01 61 00 00";
        assert_eq!(decode(&hex(&format!("4d534631 00000002 {page} {page}"))), Err(Refused::NotCanonical));
        assert_eq!(decode(&hex(&format!("4d534631 00000002 {other} {page}"))), Err(Refused::NotCanonical));
        assert!(decode(&hex(&format!("4d534631 00000002 {page} {other}"))).is_ok());
    }

    #[test]
    fn bytes_that_are_not_exactly_a_manifest_are_refused() {
        let page = "0008 696e6465782e6d64 000001a1e3cc9d00 00000000 01 61 00 00";
        for bad in [
            String::new(),
            "4d534632 00000000".into(),                        // another format
            format!("4d534631 00000001 {page} 00"),             // a byte after its end
            "4d534631 00000001 0008 696e6465".into(),           // cut short
            format!("4d534631 00000001 {}", page.replace("01 61 00 00", "01 61 02 00")), // a flag that is not 0 or 1
            "4d534631 00000001 0002 c328 000001a1e3cc9d00 00000000 01 61 00 00".into(), // not UTF-8
        ] {
            assert_eq!(decode(&hex(&bad)), Err(Refused::Malformed), "{bad}");
        }
    }
}
