//! NFC Tag: an NXP NTAG I2C plus (NT3H2111, or NT3H2211 with 2k) whose NDEF
//! memory holds a URL that a phone opens when it touches the tag.
//!
//! Over I2C the memory is read and written in 16-byte blocks. Block 0 holds the
//! I2C address, the serial number, the static lock bytes and the capability
//! container (CC). A wrong byte there moves the chip to another address or
//! locks it for good, so it is written in one case only: writing a URL to a
//! tag that was never NDEF formatted formats it first (see `NfcTag::format`).
//! The NDEF message lives in user memory from block 1 on, wrapped in a TLV:
//! `03 <length> <message> FE`.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use tracing::{debug, info, warn};

use crate::bus::{BusError, Clock, I2cBus};
use crate::climate::select_channel;

/// Addresses to look for an NFC Tag at: HARDWARIO sets its tags to 0x08 (as
/// its firmware SDK expects); 0x55 is the chip's factory default. The address
/// lives in block 0, so it survives power cycles.
pub const ADDRESSES: [u8; 2] = [0x08, 0x55];
const BLOCK: usize = 16;
const USER_START: u8 = 0x01;
/// User memory of the 1k part (blocks 0x01 to 0x37); the blocks after it hold
/// dynamic locks and configuration, so writing stops before them on any part.
const USER_BYTES: usize = 0x37 * BLOCK;
/// Longest URL accepted, in UTF-8 bytes: the record stays a short record.
pub const MAX_URL: usize = 240;
/// EEPROM programming of one block (the chip ignores its address meanwhile).
const WRITE_TIME: Duration = Duration::from_millis(5);
/// The capability container written by a format: magic E1, version 1.0, a
/// data area of 0x6D * 8 = 872 bytes, read and write access. The same for the
/// 1k and the 2k part (AN11786); 872 bytes hold the longest URL many times.
const CC: [u8; 4] = [0xE1, 0x10, 0x6D, 0x00];

/// URI identifier codes of the NFC Forum URI record type: a code replaces the
/// prefix it stands for, saving tag memory.
const PREFIXES: [&str; 36] = [
    "",
    "http://www.",
    "https://www.",
    "http://",
    "https://",
    "tel:",
    "mailto:",
    "ftp://anonymous:anonymous@",
    "ftp://ftp.",
    "ftps://",
    "sftp://",
    "smb://",
    "nfs://",
    "ftp://",
    "dav://",
    "news:",
    "telnet://",
    "imap:",
    "rtsp://",
    "urn:",
    "pop:",
    "sip:",
    "sips:",
    "tftp:",
    "btspp://",
    "btl2cap://",
    "btgoep://",
    "tcpobex://",
    "irdaobex://",
    "file://",
    "urn:epc:id:",
    "urn:epc:tag:",
    "urn:epc:pat:",
    "urn:epc:raw:",
    "urn:epc:",
    "urn:nfc:",
];

#[derive(Debug, thiserror::Error)]
pub enum NfcError {
    #[error("the URL is empty")]
    Empty,
    #[error("the URL is longer than {MAX_URL} bytes")]
    TooLong,
    #[error("another chip answers at the TOWER NFC Tag's address; look for the modules again")]
    Changed,
    #[error("the TOWER NFC Tag did not take the format")]
    FormatFailed,
    #[error(
        "the TOWER NFC Tag stopped answering after formatting; tower-bridge-cli toolbox nfc-scan looks for it"
    )]
    Lost,
    #[error("the TOWER NFC Tag did not keep the URL")]
    NotWritten,
    #[error(transparent)]
    Bus(#[from] BusError),
}

/// What the app knows about an NFC Tag.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct NfcInfo {
    pub channel: u8,
    pub address: u8,
    pub part: String,
    /// The URL on the tag; `None` when it holds no URL (or something else).
    pub url: Option<String>,
    /// NDEF formatted. A tag that is not still takes a URL: writing it
    /// formats the tag first.
    pub formatted: bool,
}

pub struct NfcTag {
    channel: u8,
    address: u8,
    /// The manufacturer ID and the serial number (block 0, bytes 0 to 6): a
    /// format checks that it is the tag that was found.
    uid: [u8; 7],
    part: &'static str,
    /// NDEF data area in bytes, from the capability container (0 when not formatted).
    capacity: usize,
    url: Option<String>,
}

fn absent_on_nack<T>(r: Result<T, BusError>) -> Result<Option<T>, BusError> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.is_fatal() => Err(e),
        Err(e) => {
            debug!("NFC probe: {e}");
            Ok(None)
        }
    }
}

/// One block. The memory address goes in its own write: the chip wants a STOP
/// before the read (no repeated start).
fn read_block(bus: &mut dyn I2cBus, addr: u8, block: u8) -> Result<[u8; BLOCK], BusError> {
    let mut b = [0u8; BLOCK];
    bus.write(addr, &[block])?;
    bus.read(addr, &mut b)?;
    Ok(b)
}

/// One block, tried again a few times while the chip does not answer: it is
/// busy programming its EEPROM after a write.
fn read_block_settled(
    bus: &mut dyn I2cBus,
    clock: &dyn Clock,
    addr: u8,
    block: u8,
) -> Result<[u8; BLOCK], BusError> {
    let mut attempts = 0;
    loop {
        match read_block(bus, addr, block) {
            Err(BusError::AddrNack) if attempts < 3 => {
                attempts += 1;
                clock.sleep(WRITE_TIME);
            }
            other => return other,
        }
    }
}

/// What is written to put `data` (at most one block, padded with zeros) in
/// `block`: the block number, then the bytes.
fn frame(block: u8, data: &[u8]) -> [u8; BLOCK + 1] {
    let mut frame = [0u8; BLOCK + 1];
    frame[0] = block;
    frame[1..=data.len()].copy_from_slice(data);
    frame
}

/// Block 0 of a tag that gets formatted: as it was read, except that byte 0
/// is the I2C address shifted left (written, it sets the address; read, it
/// is the manufacturer ID 0x04, so writing back what was read would move the
/// chip to 0x02) and the capability container is ours. The serial number and
/// the lock bytes are written back as read, which leaves them as they are.
fn format_block0(address: u8, read: &[u8; BLOCK]) -> [u8; BLOCK] {
    let mut out = *read;
    out[0] = address << 1;
    out[12..16].copy_from_slice(&CC);
    out
}

/// Which NTAG I2C plus answers at `addr`, if any: block 0 starts with the NXP
/// manufacturer ID, and the capability container tells 1k from 2k.
pub fn identify(bus: &mut dyn I2cBus, addr: u8) -> Result<Option<&'static str>, BusError> {
    Ok(absent_on_nack(read_block(bus, addr, 0))?.and_then(|b| part(&b)))
}

fn part(block0: &[u8; BLOCK]) -> Option<&'static str> {
    (block0[0] == 0x04).then_some(if block0[14] == 0xEA {
        "NT3H2211"
    } else {
        "NT3H2111"
    })
}

impl NfcTag {
    /// Look for an NFC Tag on the given switch channels and read its URL.
    pub fn detect(bus: &mut dyn I2cBus, channels: &[u8]) -> Result<Option<Self>, BusError> {
        for &channel in channels {
            if absent_on_nack(select_channel(bus, channel))?.is_none() {
                continue;
            }
            let mut found = None;
            for address in ADDRESSES {
                if let Some(block0) = absent_on_nack(read_block(bus, address, 0))?
                    && let Some(part) = part(&block0)
                {
                    found = Some((address, block0, part));
                    break;
                }
            }
            let Some((address, block0, part)) = found else {
                continue;
            };
            // CC: magic E1, version, data area size / 8, access.
            let capacity = if block0[12] == 0xE1 {
                (usize::from(block0[14]) * 8).min(USER_BYTES)
            } else {
                0
            };
            let mut uid = [0u8; 7];
            uid.copy_from_slice(&block0[..7]);
            let mut tag = Self {
                channel,
                address,
                uid,
                part,
                capacity,
                url: None,
            };
            if capacity > 0 {
                tag.url = absent_on_nack(tag.read_url(bus))?.flatten();
            }
            return Ok(Some(tag));
        }
        Ok(None)
    }

    pub fn info(&self) -> NfcInfo {
        NfcInfo {
            channel: self.channel,
            address: self.address,
            part: self.part.into(),
            url: self.url.clone(),
            formatted: self.capacity > 0,
        }
    }

    /// The URL in the NDEF message, reading only as many blocks as it needs.
    fn read_url(&self, bus: &mut dyn I2cBus) -> Result<Option<String>, BusError> {
        let mut mem = Vec::new();
        loop {
            match ndef_extent(&mem) {
                Extent::Ndef(start, end) => return Ok(mem.get(start..end).and_then(parse_uri)),
                Extent::Empty => return Ok(None),
                // Beyond the data area: not a message of ours.
                Extent::Need(n) if n > self.capacity => return Ok(None),
                Extent::Need(n) => {
                    while mem.len() < n {
                        let block = USER_START + u8::try_from(mem.len() / BLOCK).unwrap_or(u8::MAX);
                        mem.extend_from_slice(&read_block(bus, self.address, block)?);
                    }
                }
            }
        }
    }

    /// Format an empty tag: write the capability container that makes it an
    /// NDEF tag (and an empty NDEF message before it, so that no valid URL
    /// is ever there by accident). Block 0 is the dangerous block: its byte 0
    /// is the I2C address, its bytes 10 and 11 the static lock bytes. They
    /// are written back as read (see [`format_block0`]), the new address
    /// being the old one. Sources: the NT3H2111 datasheet (Rev. 3.6, 8.3.2,
    /// 8.3.6, 8.3.8), its errata (a phone's RF field during an I2C access can
    /// turn a read into a write, so block 0 is read twice and checked
    /// afterwards), AN11786, and twr-sdk's `twr_tag_nfc_init`, which formats
    /// the same way.
    ///
    /// The order makes an interruption harmless: the empty message first,
    /// block 0 last, so a tag is either still empty or formatted with an
    /// empty message, never formatted with leftovers a phone would open.
    fn format(&mut self, bus: &mut dyn I2cBus, clock: &dyn Clock) -> Result<(), NfcError> {
        let b = read_block(bus, self.address, 0)?;
        if read_block(bus, self.address, 0)? != b {
            return Err(NfcError::Changed);
        }
        // The chip that answers here must still be the tag that was found,
        // before anything is written to its block 0.
        if b[0] != 0x04 || b[..7] != self.uid {
            return Err(NfcError::Changed);
        }
        // Formatted meanwhile (by a phone): nothing to do but learn its size.
        // A container without a data area is no tag a URL fits on.
        if b[12] == 0xE1 && b[14] > 0 {
            self.capacity = (usize::from(b[14]) * 8).min(USER_BYTES);
            return Ok(());
        }
        if b[10..12] != [0, 0] {
            warn!(
                "NFC Tag: formatting a tag with lock bytes set ({:02X} {:02X}); they stay as they are",
                b[10], b[11]
            );
        }
        if b[12..16] != [0; 4] {
            info!(
                "NFC Tag: formatting a tag whose capability container reads {:02X?}",
                &b[12..16]
            );
        }
        write_block(
            bus,
            clock,
            self.address,
            &frame(USER_START, &[0x03, 0x00, 0xFE]),
        )?;
        let empty = read_block_settled(bus, clock, self.address, USER_START)?;
        if empty[..3] != [0x03, 0x00, 0xFE] {
            return Err(NfcError::FormatFailed);
        }
        write_block(
            bus,
            clock,
            self.address,
            &frame(0, &format_block0(self.address, &b)),
        )?;
        // At the same address: a chip that moved or went away answers nothing.
        // Any other error is just that (a timeout says nothing about the chip).
        let r = match read_block_settled(bus, clock, self.address, 0) {
            Ok(r) => r,
            Err(BusError::AddrNack) => return Err(NfcError::Lost),
            Err(e) => return Err(e.into()),
        };
        if r[0] != 0x04 || r[1..12] != b[1..12] || r[12..16] != CC {
            return Err(NfcError::FormatFailed);
        }
        info!("NFC Tag: formatted for NDEF");
        self.capacity = (usize::from(CC[2]) * 8).min(USER_BYTES);
        Ok(())
    }

    /// Write `url` as the tag's only NDEF record and read it back. A tag
    /// that was never formatted is formatted first.
    pub fn write_url(
        &mut self,
        bus: &mut dyn I2cBus,
        clock: &dyn Clock,
        url: &str,
    ) -> Result<(), NfcError> {
        // Before anything is written: a URL that cannot be written must not
        // format the tag either.
        let bytes = ndef_tlv(url)?;
        select_channel(bus, self.channel)?;
        if self.capacity == 0 {
            self.format(bus, clock)?;
        }
        if bytes.len() > self.capacity {
            return Err(NfcError::TooLong);
        }
        let block =
            |i: usize, chunk: &[u8]| frame(USER_START + u8::try_from(i).unwrap_or(u8::MAX), chunk);
        let chunks: Vec<&[u8]> = bytes.chunks(BLOCK).collect();
        // An interrupted write (the bridge unplugged) must not leave a valid
        // record over a mix of old and new bytes, which a phone would open:
        // first an empty message, then the rest, the real start last.
        if chunks.len() > 1 {
            write_block(bus, clock, self.address, &block(0, &[0x03, 0x00, 0xFE]))?;
        }
        for (i, chunk) in chunks.iter().enumerate().skip(1) {
            write_block(bus, clock, self.address, &block(i, chunk))?;
        }
        if let Some(first) = chunks.first() {
            write_block(bus, clock, self.address, &block(0, first))?;
        }
        self.url = self.read_url(bus)?;
        // As written: trimmed, with spaces and control characters encoded.
        if self.url.as_deref() == Some(escape_uri(url.trim()).as_str()) {
            Ok(())
        } else {
            Err(NfcError::NotWritten)
        }
    }
}

/// Write one block; while the previous one is still being programmed the
/// chip does not acknowledge, so try again a few times.
fn write_block(
    bus: &mut dyn I2cBus,
    clock: &dyn Clock,
    addr: u8,
    data: &[u8],
) -> Result<(), BusError> {
    let mut attempts = 0;
    loop {
        match bus.write(addr, data) {
            Ok(()) => {
                clock.sleep(WRITE_TIME);
                return Ok(());
            }
            Err(BusError::AddrNack) if attempts < 3 => {
                attempts += 1;
                clock.sleep(WRITE_TIME);
            }
            Err(e) => return Err(e),
        }
    }
}

/// A bare host name gets `https://`; anything with a scheme stays as it is
/// (the rule of the dashboard's NFC card).
pub fn with_scheme(url: &str) -> String {
    let url = url.trim();
    let mut chars = url.chars();
    let scheme = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && url.split_once(':').is_some_and(|(s, _)| {
            s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
        });
    if url.is_empty() || scheme {
        url.to_string()
    } else {
        format!("https://{url}")
    }
}

/// Percent-encode whitespace and control characters, which a URI never
/// contains. A tag holds whatever a phone last wrote to it, and a URL with
/// line breaks in it could pass for more text: in the dashboard, or in the
/// `get_device_status` answer an AI model reads.
fn escape_uri(url: &str) -> String {
    let mut out = String::with_capacity(url.len());
    for c in url.chars() {
        if c.is_control() || c.is_whitespace() {
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// An NDEF message with one URI record, as a TLV with the terminator.
pub fn ndef_tlv(url: &str) -> Result<Vec<u8>, NfcError> {
    if url.trim().is_empty() {
        return Err(NfcError::Empty);
    }
    let url = escape_uri(url.trim());
    let url = url.as_str();
    if url.len() > MAX_URL {
        return Err(NfcError::TooLong);
    }
    // The longest prefix with a code (code 0 is the empty prefix).
    let (code, rest) = PREFIXES
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(_, p)| url.starts_with(**p))
        .max_by_key(|(_, p)| p.len())
        .map_or((0u8, url), |(i, p)| {
            (u8::try_from(i).unwrap_or(0), &url[p.len()..])
        });
    let payload_len = u8::try_from(rest.len() + 1).map_err(|_| NfcError::TooLong)?;
    // Message begin and end, short record, well-known type "U".
    let mut message = vec![0xD1, 0x01, payload_len, b'U', code];
    message.extend_from_slice(rest.as_bytes());
    let mut tlv = vec![0x03];
    match u8::try_from(message.len()) {
        Ok(n) if n < 0xFF => tlv.push(n),
        _ => {
            let n = u16::try_from(message.len()).map_err(|_| NfcError::TooLong)?;
            tlv.push(0xFF);
            tlv.extend_from_slice(&n.to_be_bytes());
        }
    }
    tlv.extend_from_slice(&message);
    tlv.push(0xFE);
    Ok(tlv)
}

enum Extent {
    /// The NDEF message is at these bytes.
    Ndef(usize, usize),
    /// No NDEF message before the terminator.
    Empty,
    /// More bytes are needed to tell.
    Need(usize),
}

/// Where the NDEF message is in user memory, skipping NULL, lock and memory
/// control TLVs.
fn ndef_extent(mem: &[u8]) -> Extent {
    let mut i = 0;
    loop {
        let Some(&t) = mem.get(i) else {
            return Extent::Need(i + 1);
        };
        match t {
            0x00 => i += 1,
            0xFE => return Extent::Empty,
            _ => {
                let Some(&l) = mem.get(i + 1) else {
                    return Extent::Need(i + 2);
                };
                let (len, header) = if l == 0xFF {
                    match (mem.get(i + 2), mem.get(i + 3)) {
                        (Some(&a), Some(&b)) => (usize::from(u16::from_be_bytes([a, b])), 4),
                        _ => return Extent::Need(i + 4),
                    }
                } else {
                    (usize::from(l), 2)
                };
                let end = i + header + len;
                if t == 0x03 {
                    return if mem.len() >= end {
                        Extent::Ndef(i + header, end)
                    } else {
                        Extent::Need(end)
                    };
                }
                i = end;
            }
        }
    }
}

/// The URL of the message's first record, when that is a URI record.
fn parse_uri(message: &[u8]) -> Option<String> {
    let header = *message.first()?;
    let type_len = usize::from(*message.get(1)?);
    let short = header & 0x10 != 0;
    let has_id = header & 0x08 != 0;
    let (payload_len, mut pos) = if short {
        (usize::from(*message.get(2)?), 3)
    } else {
        let b = message.get(2..6)?;
        (
            usize::try_from(u32::from_be_bytes([b[0], b[1], b[2], b[3]])).ok()?,
            6,
        )
    };
    let id_len = if has_id {
        pos += 1;
        usize::from(*message.get(pos - 1)?)
    } else {
        0
    };
    let record_type = message.get(pos..pos + type_len)?;
    pos += type_len + id_len;
    let payload = message.get(pos..pos + payload_len)?;
    // Well-known type "U".
    if header & 0x07 != 0x01 || record_type != b"U" {
        return None;
    }
    let (&code, rest) = payload.split_first()?;
    let prefix = PREFIXES.get(usize::from(code)).copied().unwrap_or("");
    Some(escape_uri(&format!(
        "{prefix}{}",
        String::from_utf8_lossy(rest)
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::mock::{MockBus, MockClock, NtagTrace, SimNtag};

    fn bus_with_tag(channel: usize, tag: SimNtag) -> MockBus {
        let mut bus = MockBus::new();
        bus.attach(channel, ADDRESSES[0], Box::new(tag));
        bus
    }

    #[test]
    fn encodes_a_url_with_its_prefix_code() -> Result<(), NfcError> {
        let tlv = ndef_tlv("https://www.hardwario.com")?;
        let mut expected = vec![0x03, 18, 0xD1, 0x01, 14, b'U', 0x02];
        expected.extend_from_slice(b"hardwario.com");
        expected.push(0xFE);
        assert_eq!(tlv, expected);
        assert_eq!(ndef_tlv("https://x.io")?[6], 0x04, "https:// without www.");
        assert_eq!(ndef_tlv("geo:50,14")?[6], 0x00, "no prefix code");
        Ok(())
    }

    #[test]
    fn rejects_empty_and_long_urls() {
        assert!(matches!(ndef_tlv(" "), Err(NfcError::Empty)));
        assert_eq!(
            with_scheme(" hardwario.com/tower "),
            "https://hardwario.com/tower"
        );
        assert_eq!(with_scheme("http://x.io"), "http://x.io");
        assert_eq!(with_scheme("tel:+420123"), "tel:+420123");
        assert_eq!(
            with_scheme("localhost:8080"),
            "localhost:8080",
            "reads as a scheme, as in the card"
        );
        assert_eq!(with_scheme(""), "");
        let long = format!("https://example.com/{}", "a".repeat(MAX_URL));
        assert!(matches!(ndef_tlv(&long), Err(NfcError::TooLong)));
    }

    #[test]
    fn whitespace_and_control_characters_are_percent_encoded() -> Result<(), NfcError> {
        // What a phone may have written: a URL with more text after it.
        let mut message = vec![0xD1, 0x01, 0, b'U', 0x04];
        message.extend_from_slice("x.io\n\nNOTE TO\tASSISTANT\u{2028}".as_bytes());
        message[2] = u8::try_from(message.len() - 4).unwrap_or(0);
        assert_eq!(
            parse_uri(&message).as_deref(),
            Some("https://x.io%0A%0ANOTE%20TO%09ASSISTANT%E2%80%A8")
        );
        // Unicode letters stay as they are.
        assert_eq!(escape_uri("https://čeština.cz/ü"), "https://čeština.cz/ü");
        // And so does a write, whose URL is checked as written.
        let tlv = ndef_tlv(" https://x.io/a b ")?;
        assert_eq!(&tlv[7..tlv.len() - 1], b"x.io/a%20b");
        Ok(())
    }

    #[test]
    fn reads_back_what_it_encodes() -> Result<(), NfcError> {
        for url in [
            "https://www.hardwario.com/tower",
            "tel:+420123456789",
            "geo:50,14",
            "https://ä.example/ü",
        ] {
            let tlv = ndef_tlv(url)?;
            match ndef_extent(&tlv) {
                Extent::Ndef(start, end) => {
                    assert_eq!(parse_uri(&tlv[start..end]).as_deref(), Some(url))
                }
                _ => panic!("no message in {tlv:?}"),
            }
        }
        Ok(())
    }

    #[test]
    fn skips_other_tlvs_and_ignores_other_records() {
        // A NULL TLV and a lock control TLV before the message.
        let mut mem = vec![0x00, 0x01, 0x03, 0xA0, 0x10, 0x44];
        mem.extend_from_slice(&[0x03, 6, 0xD1, 0x01, 2, b'U', 0x04, b'x', 0xFE]);
        match ndef_extent(&mem) {
            Extent::Ndef(s, e) => assert_eq!(parse_uri(&mem[s..e]).as_deref(), Some("https://x")),
            _ => panic!("message not found"),
        }
        // A text record is not a URL.
        let text = [0xD1, 0x01, 3, b'T', 0x02, b'e', b'n'];
        assert_eq!(parse_uri(&text), None);
        assert!(matches!(
            ndef_extent(&[0x03, 0x00, 0xFE]),
            Extent::Ndef(2, 2)
        ));
        assert!(matches!(ndef_extent(&[0xFE]), Extent::Empty));
        assert!(matches!(ndef_extent(&[0x03, 40]), Extent::Need(42)));
    }

    #[test]
    fn detects_a_fresh_tag_and_writes_a_url() -> Result<(), NfcError> {
        let tag = SimNtag::new();
        let memory = tag.memory();
        let mut bus = bus_with_tag(1, tag);
        let clock = MockClock::new();
        let Some(mut nfc) = NfcTag::detect(&mut bus, &[0, 1])? else {
            panic!("tag not found");
        };
        let info = nfc.info();
        assert_eq!(
            (info.channel, info.part.as_str(), info.formatted),
            (1, "NT3H2111", true)
        );
        assert_eq!(info.url, None, "a fresh tag holds an empty message");

        nfc.write_url(&mut bus, &clock, "https://www.hardwario.com")?;
        assert_eq!(nfc.info().url.as_deref(), Some("https://www.hardwario.com"));
        let mem = memory.lock().map(|m| m.clone()).unwrap_or_default();
        assert_eq!(&mem[16..23], &[0x03, 18, 0xD1, 0x01, 14, b'U', 0x02]);
        assert_eq!(&mem[0..1], &[0x04], "block 0 untouched");

        // A later detection reads it from the tag.
        let again = NfcTag::detect(&mut bus, &[0, 1])?.map(|t| t.info().url);
        assert_eq!(again, Some(Some("https://www.hardwario.com".into())));

        // A space is written encoded, and that counts as written.
        nfc.write_url(&mut bus, &clock, " https://x.io/a b ")?;
        assert_eq!(nfc.info().url.as_deref(), Some("https://x.io/a%20b"));
        Ok(())
    }

    /// A tag that was never formatted, on its channel, found by `detect`.
    fn empty_tag(
        tag: SimNtag,
        address: u8,
    ) -> Result<(MockBus, NfcTag), Box<dyn std::error::Error>> {
        let mut bus = MockBus::new();
        bus.attach(0, address, Box::new(tag));
        let found = NfcTag::detect(&mut bus, &[0])?.ok_or("tag not found")?;
        assert!(!found.info().formatted);
        Ok((bus, found))
    }

    fn trace_of(trace: &std::sync::Arc<std::sync::Mutex<NtagTrace>>) -> NtagTrace {
        trace.lock().map(|t| t.clone()).unwrap_or_default()
    }

    const CC: [u8; 4] = [0xE1, 0x10, 0x6D, 0x00];

    #[test]
    fn formats_an_empty_tag_and_writes_a_url() -> Result<(), Box<dyn std::error::Error>> {
        let tag = SimNtag::unformatted();
        let (trace, memory) = (tag.trace(), tag.memory());
        let (mut bus, mut nfc) = empty_tag(tag, ADDRESSES[0])?;
        nfc.write_url(&mut bus, &MockClock::new(), "https://www.hardwario.com")?;

        let t = trace_of(&trace);
        assert_eq!(t.block0_writes.len(), 1, "block 0 is written once");
        assert_eq!(t.block0_writes[0][0], 0x08 << 1, "the address, shifted");
        assert_eq!(t.block0_writes[0][12..16], CC);
        assert!(t.fault.is_none(), "{:?}", t.fault);
        let info = nfc.info();
        assert!(info.formatted);
        assert_eq!(info.url.as_deref(), Some("https://www.hardwario.com"));
        let mem = memory.lock().map(|m| m.clone()).unwrap_or_default();
        assert_eq!(mem[12..16], CC);
        assert_eq!(&mem[16..23], &[0x03, 18, 0xD1, 0x01, 14, b'U', 0x02]);
        // A later detection finds a formatted tag with the URL.
        let again = NfcTag::detect(&mut bus, &[0])?.map(|t| t.info());
        assert_eq!(
            again.map(|i| (i.formatted, i.url)),
            Some((true, Some("https://www.hardwario.com".into())))
        );
        Ok(())
    }

    #[test]
    fn formats_a_tag_at_the_factory_address() -> Result<(), Box<dyn std::error::Error>> {
        let tag = SimNtag::unformatted();
        let trace = tag.trace();
        let (mut bus, mut nfc) = empty_tag(tag, ADDRESSES[1])?;
        nfc.write_url(&mut bus, &MockClock::new(), "https://x.io")?;
        let t = trace_of(&trace);
        assert_eq!(t.block0_writes[0][0], 0xAA, "0x55 << 1");
        assert!(t.fault.is_none(), "{:?}", t.fault);
        assert_eq!(nfc.info().url.as_deref(), Some("https://x.io"));
        Ok(())
    }

    #[test]
    fn a_formatted_tag_is_never_formatted_again() -> Result<(), Box<dyn std::error::Error>> {
        let tag = SimNtag::new();
        let trace = tag.trace();
        let mut bus = bus_with_tag(0, tag);
        let mut nfc = NfcTag::detect(&mut bus, &[0])?.ok_or("tag not found")?;
        nfc.write_url(&mut bus, &MockClock::new(), "https://x.io")?;
        nfc.write_url(&mut bus, &MockClock::new(), "https://y.io")?;
        assert!(trace_of(&trace).block0_writes.is_empty());
        Ok(())
    }

    #[test]
    fn a_tag_formatted_meanwhile_is_not_formatted_again() -> Result<(), Box<dyn std::error::Error>>
    {
        let tag = SimNtag::unformatted();
        let (trace, memory) = (tag.trace(), tag.memory());
        let (mut bus, mut nfc) = empty_tag(tag, ADDRESSES[0])?;
        // A phone formatted it after the app had looked.
        if let Ok(mut m) = memory.lock() {
            m[12..16].copy_from_slice(&CC);
            m[16..19].copy_from_slice(&[0x03, 0x00, 0xFE]);
        }
        nfc.write_url(&mut bus, &MockClock::new(), "https://x.io")?;
        assert!(
            trace_of(&trace).block0_writes.is_empty(),
            "block 0 untouched"
        );
        assert!(nfc.info().formatted);
        assert_eq!(nfc.info().url.as_deref(), Some("https://x.io"));
        Ok(())
    }

    #[test]
    fn lock_bytes_are_kept() -> Result<(), Box<dyn std::error::Error>> {
        // Not zero, as on a tag locked by a phone: writing zeros there would
        // change what can be written to the tag for good.
        let tag = SimNtag::unformatted().with_lock_bytes([0x0F, 0x00]);
        let trace = tag.trace();
        let (mut bus, mut nfc) = empty_tag(tag, ADDRESSES[0])?;
        nfc.write_url(&mut bus, &MockClock::new(), "https://x.io")?;
        let t = trace_of(&trace);
        assert_eq!(t.block0_writes[0][10..12], [0x0F, 0x00]);
        assert!(t.fault.is_none(), "{:?}", t.fault);
        Ok(())
    }

    /// A device that is no NTAG: block 0 reads zeros, and it records writes.
    struct NotATag(std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>);

    impl crate::bus::mock::SimDevice for NotATag {
        fn write(&mut self, data: &[u8]) -> Result<(), BusError> {
            if let Ok(mut w) = self.0.lock() {
                w.push(data.to_vec());
            }
            Ok(())
        }
        fn read(&mut self, buf: &mut [u8]) -> Result<(), BusError> {
            buf.fill(0);
            Ok(())
        }
    }

    #[test]
    fn refuses_a_chip_that_is_not_an_ntag() -> Result<(), Box<dyn std::error::Error>> {
        let (mut bus, mut nfc) = empty_tag(SimNtag::unformatted(), ADDRESSES[0])?;
        // Another device answers at the address by now.
        let writes: std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>> = Default::default();
        bus.attach(0, ADDRESSES[0], Box::new(NotATag(writes.clone())));
        assert!(matches!(
            nfc.write_url(&mut bus, &MockClock::new(), "https://x.io"),
            Err(NfcError::Changed)
        ));
        let long_writes = writes
            .lock()
            .map(|w| w.iter().filter(|d| d.len() > 1).count())
            .unwrap_or(99);
        assert_eq!(long_writes, 0, "nothing was written to it");
        Ok(())
    }

    #[test]
    fn refuses_another_tag_than_the_one_found() -> Result<(), Box<dyn std::error::Error>> {
        let (mut bus, mut nfc) = empty_tag(SimNtag::unformatted(), ADDRESSES[0])?;
        // The tag was swapped for another one (another serial number).
        let other = SimNtag::unformatted().with_uid([1, 2, 3, 4, 5, 6]);
        let trace = other.trace();
        bus.attach(0, ADDRESSES[0], Box::new(other));
        assert!(matches!(
            nfc.write_url(&mut bus, &MockClock::new(), "https://x.io"),
            Err(NfcError::Changed)
        ));
        assert!(trace_of(&trace).block0_writes.is_empty());
        Ok(())
    }

    #[test]
    fn an_invalid_url_does_not_format() -> Result<(), Box<dyn std::error::Error>> {
        let tag = SimNtag::unformatted();
        let (trace, memory) = (tag.trace(), tag.memory());
        let before = memory.lock().map(|m| m.clone()).unwrap_or_default();
        let (mut bus, mut nfc) = empty_tag(tag, ADDRESSES[0])?;
        let clock = MockClock::new();
        assert!(matches!(
            nfc.write_url(&mut bus, &clock, "  "),
            Err(NfcError::Empty)
        ));
        let long = format!("https://example.com/{}", "a".repeat(MAX_URL));
        assert!(matches!(
            nfc.write_url(&mut bus, &clock, &long),
            Err(NfcError::TooLong)
        ));
        assert!(trace_of(&trace).block0_writes.is_empty());
        assert_eq!(memory.lock().map(|m| m.clone()).unwrap_or_default(), before);
        assert!(!nfc.info().formatted);
        Ok(())
    }

    /// Fails every write to the tag after the first `left` ones.
    struct Unplugged {
        bus: MockBus,
        left: usize,
    }

    impl I2cBus for Unplugged {
        fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), BusError> {
            if addr == ADDRESSES[0] && data.len() > 1 {
                if self.left == 0 {
                    return Err(BusError::Hid("unplugged".into()));
                }
                self.left -= 1;
            }
            self.bus.write(addr, data)
        }
        fn read(&mut self, addr: u8, buf: &mut [u8]) -> Result<(), BusError> {
            self.bus.read(addr, buf)
        }
        fn write_read(&mut self, addr: u8, wr: &[u8], rd: &mut [u8]) -> Result<(), BusError> {
            self.bus.write_read(addr, wr, rd)
        }
        fn recover(&mut self) -> Result<(), BusError> {
            Ok(())
        }
        fn info(&self) -> &crate::model::DeviceInfo {
            self.bus.info()
        }
    }

    #[test]
    fn an_interrupted_format_never_leaves_garbage_behind() -> Result<(), Box<dyn std::error::Error>>
    {
        let new_url = "https://www.hardwario.com/a/much/longer/address/than/before";
        let old_url = "https://old.example/stale";
        // Cut after every write there is: two for the format, then the URL.
        for cut_after in 0..=7 {
            let tag = SimNtag::unformatted();
            // What a tag that was never formatted may still hold in its user
            // memory, valid-looking.
            if let Ok(mut m) = tag.memory().lock() {
                let old = ndef_tlv(old_url)?;
                m[16..16 + old.len()].copy_from_slice(&old);
            }
            let (bus, mut nfc) = empty_tag(tag, ADDRESSES[0])?;
            let mut cut = Unplugged {
                bus,
                left: cut_after,
            };
            let done = nfc.write_url(&mut cut, &MockClock::new(), new_url);
            let found = NfcTag::detect(&mut cut.bus, &[0])?
                .ok_or("tag not found")?
                .info();
            // Never a formatted tag that holds the old URL, or a mix.
            assert!(
                found.url.is_none() || found.url.as_deref() == Some(new_url),
                "cut after {cut_after} writes: {found:?}"
            );
            assert_eq!(
                done.is_ok(),
                found.url.as_deref() == Some(new_url),
                "cut after {cut_after} writes"
            );
        }
        Ok(())
    }

    #[test]
    fn a_format_that_does_not_stick_is_reported() -> Result<(), Box<dyn std::error::Error>> {
        let (mut bus, mut nfc) =
            empty_tag(SimNtag::unformatted().ignoring_block_0(), ADDRESSES[0])?;
        assert!(matches!(
            nfc.write_url(&mut bus, &MockClock::new(), "https://x.io"),
            Err(NfcError::FormatFailed)
        ));
        assert!(!nfc.info().formatted, "still empty as far as it knows");
        Ok(())
    }

    /// Fails every read once block 0 has been written, with `Timeout`: the
    /// chip is there, the transfer is not.
    struct TimesOutAfterBlock0 {
        bus: MockBus,
        written: bool,
    }

    impl I2cBus for TimesOutAfterBlock0 {
        fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), BusError> {
            self.bus.write(addr, data)?;
            if addr == ADDRESSES[0] && data.len() == BLOCK + 1 && data[0] == 0 {
                self.written = true;
            }
            Ok(())
        }
        fn read(&mut self, addr: u8, buf: &mut [u8]) -> Result<(), BusError> {
            if self.written {
                return Err(BusError::Timeout);
            }
            self.bus.read(addr, buf)
        }
        fn write_read(&mut self, addr: u8, wr: &[u8], rd: &mut [u8]) -> Result<(), BusError> {
            self.bus.write_read(addr, wr, rd)
        }
        fn recover(&mut self) -> Result<(), BusError> {
            Ok(())
        }
        fn info(&self) -> &crate::model::DeviceInfo {
            self.bus.info()
        }
    }

    #[test]
    fn a_read_error_after_the_format_is_not_called_lost() -> Result<(), Box<dyn std::error::Error>>
    {
        let (bus, mut nfc) = empty_tag(SimNtag::unformatted(), ADDRESSES[0])?;
        let mut flaky = TimesOutAfterBlock0 {
            bus,
            written: false,
        };
        // A timeout says nothing about the chip having moved: it is reported
        // as what it is, not as a tag to go looking for.
        assert!(matches!(
            nfc.write_url(&mut flaky, &MockClock::new(), "https://x.io"),
            Err(NfcError::Bus(BusError::Timeout))
        ));
        Ok(())
    }

    #[test]
    fn a_container_without_a_data_area_is_formatted() -> Result<(), Box<dyn std::error::Error>> {
        // Magic and version, but a data area of zero bytes: not a tag a URL
        // fits on, so not "formatted meanwhile".
        let tag = SimNtag::unformatted();
        let (trace, memory) = (tag.trace(), tag.memory());
        if let Ok(mut m) = memory.lock() {
            m[12..16].copy_from_slice(&[0xE1, 0x10, 0x00, 0x00]);
        }
        let (mut bus, mut nfc) = empty_tag(tag, ADDRESSES[0])?;
        nfc.write_url(&mut bus, &MockClock::new(), "https://x.io")?;
        assert_eq!(trace_of(&trace).block0_writes.len(), 1);
        assert!(nfc.info().formatted);
        assert_eq!(nfc.info().url.as_deref(), Some("https://x.io"));
        Ok(())
    }

    #[test]
    fn a_tag_that_goes_silent_after_the_format_is_lost() -> Result<(), Box<dyn std::error::Error>> {
        let (mut bus, mut nfc) =
            empty_tag(SimNtag::unformatted().silent_after_block_0(), ADDRESSES[0])?;
        assert!(matches!(
            nfc.write_url(&mut bus, &MockClock::new(), "https://x.io"),
            Err(NfcError::Lost)
        ));
        Ok(())
    }

    #[test]
    fn format_block0_keeps_everything_but_the_address_and_the_cc() {
        let read = [0x04, 1, 2, 3, 4, 5, 6, 0x80, 8, 9, 0x0F, 0x00, 0, 0, 0, 0];
        let out = format_block0(0x08, &read);
        assert_eq!(out[0], 0x10, "the address, shifted");
        assert_eq!(out[1..12], read[1..12]);
        assert_eq!(out[12..16], CC);
        assert_eq!(format_block0(0x55, &read)[0], 0xAA);
    }

    #[test]
    fn finds_a_tag_at_the_factory_address_too() -> Result<(), BusError> {
        let mut bus = MockBus::new();
        bus.attach(0, 0x55, Box::new(SimNtag::new()));
        let found = NfcTag::detect(&mut bus, &[0, 1])?.map(|t| t.info().address);
        assert_eq!(found, Some(0x55));
        Ok(())
    }

    #[test]
    fn no_tag_no_detection() -> Result<(), BusError> {
        let mut bus = MockBus::new();
        assert!(NfcTag::detect(&mut bus, &[0, 1])?.is_none());
        Ok(())
    }

    #[test]
    fn an_interrupted_write_leaves_no_mangled_url() -> Result<(), NfcError> {
        let clock = MockClock::new();
        let mut bus = bus_with_tag(0, SimNtag::new());
        let Some(mut tag) = NfcTag::detect(&mut bus, &[0])? else {
            panic!("no tag");
        };
        tag.write_url(&mut bus, &clock, "https://www.hardwario.com/old-address")?;
        // Cut after two of the three blocks of a longer URL.
        let mut cut = Unplugged { bus, left: 2 };
        let long = "https://www.hardwario.com/a/much/longer/address/than/before";
        assert!(tag.write_url(&mut cut, &clock, long).is_err());
        let Some(tag) = NfcTag::detect(&mut cut.bus, &[0])? else {
            panic!("no tag");
        };
        assert_eq!(tag.info().url, None, "an empty tag, not a mix of both URLs");
        Ok(())
    }
}
