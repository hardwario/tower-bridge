//! NFC Tag: an NXP NTAG I2C plus (NT3H2111, or NT3H2211 with 2k) whose NDEF
//! memory holds a URL that a phone opens when it touches the tag.
//!
//! Over I2C the memory is read and written in 16-byte blocks. Block 0 holds the
//! I2C address, the serial number, the static lock bytes and the capability
//! container (CC); it is written only to format an empty tag, after the URL,
//! since a wrong byte there moves the chip to another address or locks it for
//! good. The NDEF message lives in user memory from block 1 on, wrapped in a
//! TLV: `03 <length> <message> FE`.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use tracing::debug;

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
/// Capability container written to an empty tag: NDEF magic, version 1.0,
/// data area 0x6D * 8 = 872 bytes (NT3H2111), read and write access.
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
    /// NDEF formatted.
    pub formatted: bool,
}

pub struct NfcTag {
    channel: u8,
    address: u8,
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
/// before the read (no repeated start). The bus does not repeat a failed plain
/// read, so a transient failure repeats both, the address first.
fn read_block(bus: &mut dyn I2cBus, addr: u8, block: u8) -> Result<[u8; BLOCK], BusError> {
    fn once(bus: &mut dyn I2cBus, addr: u8, block: u8) -> Result<[u8; BLOCK], BusError> {
        let mut b = [0u8; BLOCK];
        bus.write(addr, &[block])?;
        bus.read(addr, &mut b)?;
        Ok(b)
    }
    match once(bus, addr, block) {
        Err(e) if e.is_transient() => once(bus, addr, block),
        r => r,
    }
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

fn data_area(cc: &[u8]) -> usize {
    (usize::from(cc[2]) * 8).min(USER_BYTES)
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
                data_area(&block0[12..])
            } else {
                0
            };
            let mut tag = Self {
                channel,
                address,
                part,
                capacity,
                url: None,
            };
            if capacity > 0 {
                tag.url = absent_on_nack(tag.read_url(bus, capacity))?.flatten();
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
    fn read_url(&self, bus: &mut dyn I2cBus, capacity: usize) -> Result<Option<String>, BusError> {
        let mut mem = Vec::new();
        loop {
            match ndef_extent(&mem) {
                Extent::Ndef(start, end) => return Ok(mem.get(start..end).and_then(parse_uri)),
                Extent::Empty => return Ok(None),
                // Beyond the data area: not a message of ours.
                Extent::Need(n) if n > capacity => return Ok(None),
                Extent::Need(n) => {
                    while mem.len() < n {
                        let block = USER_START + u8::try_from(mem.len() / BLOCK).unwrap_or(u8::MAX);
                        mem.extend_from_slice(&read_block(bus, self.address, block)?);
                    }
                }
            }
        }
    }

    /// Write `url` as the only NDEF record, read it back, and format an empty tag.
    pub fn write_url(
        &mut self,
        bus: &mut dyn I2cBus,
        clock: &dyn Clock,
        url: &str,
    ) -> Result<(), NfcError> {
        let capacity = if self.capacity == 0 {
            data_area(&CC)
        } else {
            self.capacity
        };
        let bytes = ndef_tlv(url)?;
        if bytes.len() > capacity {
            return Err(NfcError::TooLong);
        }
        select_channel(bus, self.channel)?;
        let block = |i: usize, chunk: &[u8]| {
            let mut data = [0u8; BLOCK + 1];
            data[0] = USER_START + u8::try_from(i).unwrap_or(u8::MAX);
            data[1..=chunk.len()].copy_from_slice(chunk);
            data
        };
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
        self.url = self.read_url(bus, capacity)?;
        // As written: trimmed, with spaces and control characters encoded.
        if self.url.as_deref() != Some(escape_uri(url.trim()).as_str()) {
            return Err(NfcError::NotWritten);
        }
        if self.capacity == 0 {
            let mut data = [0u8; BLOCK + 1];
            data[1..].copy_from_slice(&read_block(bus, self.address, 0)?);
            // Byte 0 reads as the manufacturer ID, but a write sets the I²C address.
            data[1] = self.address << 1;
            data[13..].copy_from_slice(&CC);
            write_block(bus, clock, self.address, &data)?;
            if read_block(bus, self.address, 0)?[12..] != CC {
                return Err(NfcError::NotWritten);
            }
            self.capacity = capacity;
        }
        Ok(())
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
    use crate::bus::mock::{MockBus, MockClock, SimNtag};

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

    #[test]
    fn writing_a_url_formats_an_empty_tag() -> Result<(), NfcError> {
        let tag = SimNtag::unformatted();
        let memory = tag.memory();
        let before = memory.lock().map(|m| m.clone()).unwrap_or_default();
        let mut bus = bus_with_tag(0, tag);
        let Some(mut nfc) = NfcTag::detect(&mut bus, &[0])? else {
            panic!("tag not found");
        };
        assert!(!nfc.info().formatted);
        nfc.write_url(&mut bus, &MockClock::new(), "https://x.io")?;
        let mem = memory.lock().map(|m| m.clone()).unwrap_or_default();
        assert_eq!(mem[0], 0x10, "the address 0x08, not the manufacturer ID");
        assert_eq!(&mem[1..12], &before[1..12]);
        assert_eq!(&mem[12..16], &CC);
        let again = NfcTag::detect(&mut bus, &[0])?.map(|t| t.info());
        assert_eq!(
            again.map(|i| (i.formatted, i.url)),
            Some((true, Some("https://x.io".into())))
        );
        Ok(())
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

    #[test]
    fn a_failed_block_read_is_repeated_with_its_address() -> Result<(), NfcError> {
        /// Fails the first plain read as the FT260 does after a timeout.
        struct OneTimeout {
            bus: MockBus,
            failed: bool,
            writes: Vec<Vec<u8>>,
        }
        impl I2cBus for OneTimeout {
            fn write(&mut self, addr: u8, data: &[u8]) -> Result<(), BusError> {
                self.writes.push(data.to_vec());
                self.bus.write(addr, data)
            }
            fn read(&mut self, addr: u8, buf: &mut [u8]) -> Result<(), BusError> {
                if !self.failed {
                    self.failed = true;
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
        let mut bus = OneTimeout {
            bus: bus_with_tag(0, SimNtag::new()),
            failed: false,
            writes: Vec::new(),
        };
        select_channel(&mut bus, 0)?;
        bus.writes.clear();
        assert_eq!(identify(&mut bus, ADDRESSES[0])?, Some("NT3H2111"));
        assert_eq!(
            bus.writes,
            [vec![0u8], vec![0u8]],
            "block 0's address, twice"
        );
        Ok(())
    }
}
