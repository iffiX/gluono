//! The pointer file git commits in place of an LFS object: its version
//! line, the object's oid and its size.

use crate::backends::Oid;
use crate::constants::{
    LFS_POINTER_OID_PREFIX, LFS_POINTER_SIZE_MAX, LFS_POINTER_SIZE_PREFIX,
    LFS_POINTER_VERSION_HAWSER, LFS_POINTER_VERSION_PREFIX,
};

/// A pointer file: the oid and the size of the object it stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LfsPointer {
    /// The object's oid.
    pub oid: Oid,
    /// The object's size in bytes, 0 when the pointer names none.
    pub size: u64,
}

impl LfsPointer {
    /// Returns the pointer a file's bytes are, or `None` for any other file.
    ///
    /// A pointer is under 1024 bytes of text. Its first line is a spec
    /// version of git-lfs, and one line is `oid sha256:` and 64 lowercase
    /// hex digits. Lines may end in `\r\n`, and the size line may be absent.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() as u64 >= LFS_POINTER_SIZE_MAX {
            return None;
        }
        let text = std::str::from_utf8(bytes).ok()?;
        let mut lines = text.lines().map(|line| line.trim_end_matches('\r'));
        let version = lines.next()?;
        if !version.starts_with(LFS_POINTER_VERSION_PREFIX) && version != LFS_POINTER_VERSION_HAWSER
        {
            return None;
        }
        let mut oid = None;
        let mut size = 0;
        for line in lines {
            if let Some(text) = line.strip_prefix(LFS_POINTER_OID_PREFIX) {
                oid = Some(Oid::parse(text)?);
            } else if let Some(text) = line.strip_prefix(LFS_POINTER_SIZE_PREFIX) {
                size = text.parse().unwrap_or(0);
            }
        }
        Some(Self { oid: oid?, size })
    }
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

    const OID: &str = "4d7a214614ab2935c943f9e0ff69d22eadbb8f32b1258daaa5e2ca24d17e2393";

    #[test]
    fn the_pointer_git_lfs_writes_parses() {
        let text =
            format!("version https://git-lfs.github.com/spec/v1\noid sha256:{OID}\nsize 12345\n");
        let pointer = LfsPointer::parse(text.as_bytes()).unwrap();
        assert_eq!(pointer.oid.as_str(), OID);
        assert_eq!(pointer.size, 12345);
    }

    #[test]
    fn crlf_extensions_the_old_version_and_no_size_parse() {
        let crlf = format!(
            "version https://git-lfs.github.com/spec/v1\r\next-0-foo sha256:{OID}\r\noid sha256:{OID}\r\nsize 7\r\n"
        );
        assert_eq!(LfsPointer::parse(crlf.as_bytes()).unwrap().size, 7);
        let hawser =
            format!("version https://hawser.github.com/spec/v1\noid sha256:{OID}\nsize 3\n");
        assert_eq!(LfsPointer::parse(hawser.as_bytes()).unwrap().size, 3);
        let sizeless = format!("version https://git-lfs.github.com/spec/v1\noid sha256:{OID}\n");
        assert_eq!(LfsPointer::parse(sizeless.as_bytes()).unwrap().size, 0);
    }

    #[test]
    fn any_other_file_is_no_pointer() {
        let long = format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{OID}\nsize 1\n{}",
            "x".repeat(1024)
        );
        for text in [
            String::new(),
            "plain notes\n".to_owned(),
            format!("oid sha256:{OID}\nsize 1\n"),
            format!("version https://example.com/spec/v1\noid sha256:{OID}\n"),
            "version https://git-lfs.github.com/spec/v1\nsize 1\n".to_owned(),
            format!(
                "version https://git-lfs.github.com/spec/v1\noid sha256:{}\n",
                OID.to_uppercase()
            ),
            long,
        ] {
            assert_eq!(LfsPointer::parse(text.as_bytes()), None, "{text}");
        }
        assert_eq!(LfsPointer::parse(&[0xff, 0xfe, 0x00]), None);
    }
}
