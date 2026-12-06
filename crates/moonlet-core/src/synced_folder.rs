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
/// The most parts a path has, as the wiki's `projects/<project>/<page>`.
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
    /// A path of more than [`MAX_DEPTH`] parts.
    TooDeep,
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

/// A manifest whose every path, a delete's too, the folder takes as a
/// file. Only a checked manifest is looked into further: a refused one
/// names no blob to fetch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked(Manifest);

impl Checked {
    pub fn files(&self) -> &Manifest {
        &self.0
    }
}

/// Checks the whole tree of `m` with the folder's own rule, `is_file`.
pub fn check(m: Manifest, is_file: impl Fn(&str) -> bool) -> Result<Checked, Refused> {
    for path in m.keys() {
        if path.is_empty() || path.len() > MAX_PATH {
            return Err(Refused::TooLong);
        }
        if path.split('/').count() > MAX_DEPTH {
            return Err(Refused::TooDeep);
        }
        if !is_file(path) {
            return Err(Refused::NotAFile);
        }
    }
    Ok(Checked(m))
}

/// The blobs `m` names that `have` says this host lacks, each once.
///
/// ```compile_fail
/// use moonlet_core::synced_folder::{missing, Manifest};
/// missing(&Manifest::new(), |_| false); // only a checked manifest
/// ```
pub fn missing(m: &Checked, have: impl Fn(&Blob) -> bool) -> Vec<Blob> {
    let named: std::collections::BTreeSet<Blob> = m.0.values().filter_map(|v| v.blob).collect();
    named.into_iter().filter(|b| !have(b)).collect()
}

/// Checks the blobs sent with `m`: each is what its id says and named by
/// `m`.
pub fn check_bundle(m: &Checked, blobs: &BTreeMap<Blob, Vec<u8>>) -> Result<(), Refused> {
    use sha2::{Digest, Sha256};
    for (id, bytes) in blobs {
        if !m.0.values().any(|v| v.blob == Some(*id)) {
            return Err(Refused::StrayBlob);
        }
        if Sha256::digest(bytes).as_slice() != id.0 {
            return Err(Refused::HashMismatch);
        }
    }
    Ok(())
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

    fn page(path: &str, stamp_ms: u64, blob: Option<Blob>) -> (String, Version) {
        (path.into(), Version { stamp: stamp(stamp_ms, 0, "mini"), blob, base: None })
    }

    fn wiki(p: &str) -> bool {
        crate::team_memory::is_wiki_page(p, &["shop".into()])
    }

    #[test]
    fn a_manifest_is_checked_whole_with_the_folders_own_rule_deletes_included() {
        let fine = Manifest::from([page("index.md", T0, Some(Blob([1; 32]))), page("projects/shop/naming.md", T0, None)]);
        assert_eq!(check(fine.clone(), wiki).map(|c| c.files().clone()), Ok(fine));
        // A write and a delete of a file the wiki holds no page as.
        for bad in ["team/AGENTS.md", "team/Naming.md", "projects/other/naming.md", "notes.txt"] {
            for blob in [Some(Blob([1; 32])), None] {
                let m = Manifest::from([page("index.md", T0, None), page(bad, T0, blob)]);
                assert_eq!(check(m, wiki), Err(Refused::NotAFile), "{bad} {blob:?}");
            }
        }
    }

    #[test]
    fn a_path_of_more_than_three_parts_is_refused_whatever_the_folder_takes() {
        let m = Manifest::from([page("a/b/c/d.md", T0, None)]);
        assert_eq!(check(m, |_| true), Err(Refused::TooDeep));
        assert!(check(Manifest::from([page("a/b/c.md", T0, None)]), |_| true).is_ok());
    }

    #[test]
    fn only_the_blobs_this_host_lacks_are_missing_each_once() {
        let m = Manifest::from([
            page("index.md", T0, Some(Blob([1; 32]))),
            page("team/a.md", T0, Some(Blob([2; 32]))),
            page("team/b.md", T0, Some(Blob([2; 32]))),
            page("team/c.md", T0, None),
        ]);
        let m = check(m, wiki).unwrap();
        assert_eq!(missing(&m, |b| *b == Blob([1; 32])), vec![Blob([2; 32])]);
    }

    /// SHA-256 of `abc`, from FIPS 180-2's worked example.
    const ABC: [u8; 32] = [
        0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae, 0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17,
        0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61, 0xf2, 0x00, 0x15, 0xad,
    ];

    #[test]
    fn a_bundle_is_refused_for_a_blob_that_is_not_what_its_id_says_or_that_no_file_names() {
        let m = check(Manifest::from([page("index.md", T0, Some(Blob(ABC)))]), wiki).unwrap();
        assert_eq!(check_bundle(&m, &BTreeMap::from([(Blob(ABC), b"abc".to_vec())])), Ok(()));
        assert_eq!(check_bundle(&m, &BTreeMap::from([(Blob(ABC), b"abd".to_vec())])), Err(Refused::HashMismatch));
        let stray = BTreeMap::from([(Blob(ABC), b"abc".to_vec()), (Blob([9; 32]), Vec::new())]);
        assert_eq!(check_bundle(&m, &stray), Err(Refused::StrayBlob));
    }
}
