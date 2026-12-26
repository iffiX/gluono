//! The packets of SFTP version 3 the SFTP kind sends and reads: a request
//! built field by field, and a reply read from the bytes of one packet.

use bytes::{BufMut, Bytes, BytesMut};

use crate::constants::{
    SFTP_ATTR_ACMODTIME, SFTP_ATTR_EXTENDED, SFTP_ATTR_PERMISSIONS, SFTP_ATTR_SIZE,
    SFTP_ATTR_UIDGID, SFTP_FILE_TYPE_DIRECTORY, SFTP_FILE_TYPE_MASK, SFTP_FILE_TYPE_REGULAR,
    SFTP_PACKET_ATTRS, SFTP_PACKET_DATA, SFTP_PACKET_EXTENDED_REPLY, SFTP_PACKET_HANDLE,
    SFTP_PACKET_INIT, SFTP_PACKET_NAME, SFTP_PACKET_STATUS, SFTP_PACKET_VERSION,
};

/// Returns the packet `SSH_FXP_INIT` of a version, with its length.
pub(super) fn init_packet(version: u32) -> Bytes {
    let mut body = BytesMut::with_capacity(9);
    body.put_u32(5);
    body.put_u8(SFTP_PACKET_INIT);
    body.put_u32(version);
    body.freeze()
}

/// Reads the packet `SSH_FXP_VERSION`: the server's version and its
/// extensions by name.
pub(super) fn parse_version(packet: &Bytes) -> Option<(u32, Vec<(String, Bytes)>)> {
    let mut reader = PacketReader::new(packet.clone());
    if reader.u8()? != SFTP_PACKET_VERSION {
        return None;
    }
    let version = reader.u32()?;
    let mut extensions = Vec::new();
    while !reader.is_empty() {
        let name = reader.text()?;
        let data = reader.string()?;
        extensions.push((name, data));
    }
    Some((version, extensions))
}

/// Reads a reply: its request id and its contents.
pub(super) fn parse_reply(packet: Bytes) -> Option<(u32, SftpReply)> {
    let mut reader = PacketReader::new(packet);
    let kind = reader.u8()?;
    let id = reader.u32()?;
    let reply = match kind {
        SFTP_PACKET_STATUS => {
            let code = reader.u32()?;
            // A server of version 3 can leave the message out.
            let message = reader.text().unwrap_or_default();
            SftpReply::Status { code, message }
        }
        SFTP_PACKET_HANDLE => SftpReply::Handle(reader.string()?),
        SFTP_PACKET_DATA => SftpReply::Data(reader.string()?),
        SFTP_PACKET_NAME => {
            let count = reader.u32()?;
            let mut entries = Vec::new();
            for _ in 0..count {
                let name = reader.string()?;
                let _long_name = reader.string()?;
                let attributes = reader.attributes()?;
                entries.push(SftpNameEntry { name, attributes });
            }
            SftpReply::Name(entries)
        }
        SFTP_PACKET_ATTRS => SftpReply::Attributes(reader.attributes()?),
        SFTP_PACKET_EXTENDED_REPLY => SftpReply::Extended(reader.rest()),
        _ => return None,
    };
    Some((id, reply))
}

/// A request packet, built field by field after its type and id.
pub(super) struct SftpRequest {
    body: BytesMut,
}

impl SftpRequest {
    /// Returns a request of a type and an id.
    pub(super) fn new(kind: u8, id: u32) -> Self {
        let mut body = BytesMut::with_capacity(64);
        body.put_u32(0);
        body.put_u8(kind);
        body.put_u32(id);
        Self { body }
    }

    /// Adds a `uint32`.
    pub(super) fn u32(mut self, value: u32) -> Self {
        self.body.put_u32(value);
        self
    }

    /// Adds a `uint64`.
    pub(super) fn u64(mut self, value: u64) -> Self {
        self.body.put_u64(value);
        self
    }

    /// Adds a `string`: its length and its bytes.
    pub(super) fn string(mut self, value: &[u8]) -> Self {
        self.body
            .put_u32(u32::try_from(value.len()).unwrap_or(u32::MAX));
        self.body.put_slice(value);
        self
    }

    /// Adds attributes with no field set.
    pub(super) fn no_attributes(self) -> Self {
        self.u32(0)
    }

    /// Returns the packet with its length in front.
    pub(super) fn finish(mut self) -> Bytes {
        let length = u32::try_from(self.body.len().saturating_sub(4)).unwrap_or(u32::MAX);
        if let Some(prefix) = self.body.get_mut(..4) {
            prefix.copy_from_slice(&length.to_be_bytes());
        }
        self.body.freeze()
    }
}

/// A reply of the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum SftpReply {
    /// `SSH_FXP_STATUS`: a status code and its message.
    Status {
        /// The code, as `SSH_FX_NO_SUCH_FILE`.
        code: u32,
        /// The server's message.
        message: String,
    },
    /// `SSH_FXP_HANDLE`: an open file's or directory's handle.
    Handle(Bytes),
    /// `SSH_FXP_DATA`: bytes read from a file.
    Data(Bytes),
    /// `SSH_FXP_NAME`: the entries of a directory.
    Name(Vec<SftpNameEntry>),
    /// `SSH_FXP_ATTRS`: a file's attributes.
    Attributes(SftpAttributes),
    /// `SSH_FXP_EXTENDED_REPLY`: the data of an extension's reply.
    Extended(Bytes),
}

/// An entry of a directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SftpNameEntry {
    /// The entry's name, in the server's bytes.
    pub(super) name: Bytes,
    /// The entry's attributes.
    pub(super) attributes: SftpAttributes,
}

/// The attributes of a file the SFTP kind reads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct SftpAttributes {
    /// The size in bytes.
    pub(super) size: Option<u64>,
    /// The permissions, the file's type among them.
    pub(super) permissions: Option<u32>,
    /// The modification time, in seconds since 1970.
    pub(super) modified: Option<u32>,
}

impl SftpAttributes {
    /// Returns whether the attributes name a directory, or `None` when
    /// they carry no type.
    pub(super) fn is_directory(&self) -> Option<bool> {
        self.permissions
            .map(|permissions| permissions & SFTP_FILE_TYPE_MASK == SFTP_FILE_TYPE_DIRECTORY)
    }

    /// Returns whether the attributes name a regular file, or `None` when
    /// they carry no type.
    pub(super) fn is_regular_file(&self) -> Option<bool> {
        self.permissions
            .map(|permissions| permissions & SFTP_FILE_TYPE_MASK == SFTP_FILE_TYPE_REGULAR)
    }
}

/// Reads the fields of one packet in order.
struct PacketReader {
    data: Bytes,
}

impl PacketReader {
    fn new(data: Bytes) -> Self {
        Self { data }
    }

    fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    fn take(&mut self, length: usize) -> Option<Bytes> {
        (self.data.len() >= length).then(|| self.data.split_to(length))
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1)?.first().copied()
    }

    fn u32(&mut self) -> Option<u32> {
        let bytes: [u8; 4] = self.take(4)?.as_ref().try_into().ok()?;
        Some(u32::from_be_bytes(bytes))
    }

    fn u64(&mut self) -> Option<u64> {
        let bytes: [u8; 8] = self.take(8)?.as_ref().try_into().ok()?;
        Some(u64::from_be_bytes(bytes))
    }

    fn string(&mut self) -> Option<Bytes> {
        let length = usize::try_from(self.u32()?).ok()?;
        self.take(length)
    }

    fn text(&mut self) -> Option<String> {
        Some(String::from_utf8_lossy(&self.string()?).into_owned())
    }

    fn rest(&mut self) -> Bytes {
        std::mem::take(&mut self.data)
    }

    fn attributes(&mut self) -> Option<SftpAttributes> {
        let flags = self.u32()?;
        let mut attributes = SftpAttributes::default();
        if flags & SFTP_ATTR_SIZE != 0 {
            attributes.size = Some(self.u64()?);
        }
        if flags & SFTP_ATTR_UIDGID != 0 {
            self.u32()?;
            self.u32()?;
        }
        if flags & SFTP_ATTR_PERMISSIONS != 0 {
            attributes.permissions = Some(self.u32()?);
        }
        if flags & SFTP_ATTR_ACMODTIME != 0 {
            self.u32()?;
            attributes.modified = Some(self.u32()?);
        }
        if flags & SFTP_ATTR_EXTENDED != 0 {
            for _ in 0..self.u32()? {
                self.string()?;
                self.string()?;
            }
        }
        Some(attributes)
    }
}

/// Reads the `uint64` fields of an extension's reply in order.
pub(super) fn parse_u64_fields(data: &Bytes, count: usize) -> Option<Vec<u64>> {
    let mut reader = PacketReader::new(data.clone());
    (0..count).map(|_| reader.u64()).collect()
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
    use crate::constants::{SFTP_PACKET_OPEN, SFTP_STATUS_NO_SUCH_FILE};

    /// Returns a packet's bytes after its length, checking the length.
    fn without_length(packet: &Bytes) -> Bytes {
        let length = u32::from_be_bytes(packet[..4].try_into().unwrap()) as usize;
        assert_eq!(length, packet.len() - 4);
        packet.slice(4..)
    }

    #[test]
    fn a_request_has_its_length_type_id_and_fields() {
        let packet = SftpRequest::new(SFTP_PACKET_OPEN, 7)
            .string(b"/srv/a")
            .u32(0x1a)
            .no_attributes()
            .finish();
        assert_eq!(
            packet.as_ref(),
            [
                &[0, 0, 0, 23, 3, 0, 0, 0, 7, 0, 0, 0, 6][..],
                b"/srv/a",
                &[0, 0, 0, 0x1a, 0, 0, 0, 0],
            ]
            .concat()
        );
        assert_eq!(without_length(&init_packet(3)).as_ref(), [1, 0, 0, 0, 3]);
    }

    #[test]
    fn a_version_lists_its_extensions() {
        let mut packet = BytesMut::new();
        packet.put_u8(SFTP_PACKET_VERSION);
        packet.put_u32(3);
        for (name, data) in [("posix-rename@openssh.com", "1"), ("copy-data", "1")] {
            packet.put_u32(name.len() as u32);
            packet.put_slice(name.as_bytes());
            packet.put_u32(data.len() as u32);
            packet.put_slice(data.as_bytes());
        }
        let (version, extensions) = parse_version(&packet.freeze()).unwrap();
        assert_eq!(version, 3);
        let names: Vec<&str> = extensions.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["posix-rename@openssh.com", "copy-data"]);
    }

    #[test]
    fn a_name_reply_reads_each_entry_s_size_type_and_time() {
        let mut packet = BytesMut::new();
        packet.put_u8(SFTP_PACKET_NAME);
        packet.put_u32(9);
        packet.put_u32(2);
        for (name, permissions) in [("ab", 0o040_755_u32), ("oid", 0o100_644)] {
            packet.put_u32(name.len() as u32);
            packet.put_slice(name.as_bytes());
            packet.put_u32(4);
            packet.put_slice(b"long");
            packet.put_u32(
                SFTP_ATTR_SIZE | SFTP_ATTR_UIDGID | SFTP_ATTR_PERMISSIONS | SFTP_ATTR_ACMODTIME,
            );
            packet.put_u64(42);
            packet.put_u32(1000);
            packet.put_u32(1000);
            packet.put_u32(permissions);
            packet.put_u32(1);
            packet.put_u32(1_800_000_000);
        }
        let (id, reply) = parse_reply(packet.freeze()).unwrap();
        assert_eq!(id, 9);
        let SftpReply::Name(entries) = reply else {
            panic!("{reply:?}");
        };
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name.as_ref(), b"ab");
        assert_eq!(entries[0].attributes.is_directory(), Some(true));
        assert_eq!(entries[1].attributes.is_regular_file(), Some(true));
        assert_eq!(entries[1].attributes.size, Some(42));
        assert_eq!(entries[1].attributes.modified, Some(1_800_000_000));
    }

    #[test]
    fn a_status_without_a_message_reads_and_a_short_packet_does_not() {
        let mut packet = BytesMut::new();
        packet.put_u8(SFTP_PACKET_STATUS);
        packet.put_u32(1);
        packet.put_u32(SFTP_STATUS_NO_SUCH_FILE);
        let packet = packet.freeze();
        assert_eq!(
            parse_reply(packet.clone()).unwrap().1,
            SftpReply::Status {
                code: SFTP_STATUS_NO_SUCH_FILE,
                message: String::new()
            }
        );
        assert!(parse_reply(packet.slice(..7)).is_none());
        let mut data = BytesMut::new();
        data.put_u8(SFTP_PACKET_DATA);
        data.put_u32(2);
        data.put_u32(10);
        data.put_slice(b"short");
        assert!(parse_reply(data.freeze()).is_none());
    }
}
