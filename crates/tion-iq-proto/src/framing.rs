use thiserror::Error;

use crate::crc::{crc16_ccitt_false, verify_frame_crc};

pub const FRAME_MAGIC: u8 = 0x3A;
pub const MAX_BLE_CHUNK_PAYLOAD: usize = 19;
pub const MAX_RX_BUFFER: usize = 512;

pub const PKT_FIRST: u8 = 0x00;
pub const PKT_MIDDLE: u8 = 0x40;
pub const PKT_SINGLE: u8 = 0x80;
pub const PKT_LAST: u8 = 0xC0;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ProtoError {
    #[error("frame too short: {0} bytes")]
    FrameTooShort(usize),
    #[error("invalid frame magic: expected 0x3A, got 0x{0:02X}")]
    InvalidMagic(u8),
    #[error("frame length mismatch: header={declared}, actual={actual}")]
    LengthMismatch { declared: usize, actual: usize },
    #[error("CRC-16/CCITT-FALSE check failed")]
    InvalidCrc,
    #[error("unexpected command type 0x{0:04X}")]
    UnexpectedCommandType(u16),
    #[error("invalid payload length: expected at least {expected}, got {actual}")]
    InvalidPayloadLength { expected: usize, actual: usize },
    #[error("invalid fan speed {0} (must be 1..=6)")]
    InvalidFanSpeed(u8),
    #[error("invalid timer hours {0} (must be 0..=24)")]
    InvalidTimerHours(u8),
    #[error("BLE packet buffer overflow (> {MAX_RX_BUFFER} bytes)")]
    BufferOverflow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedFrame {
    pub random: u8,
    pub cmd_type: u16,
    pub ble_request_id: u32,
    pub cmd_id: Option<u32>,
    pub payload: Vec<u8>,
    pub raw_inner: Vec<u8>,
}

/// Returns whether `cmd_type` includes the 4-byte `cmd_id` field after `ble_request_id`.
/// Device info frames (`0x3332`/`0x3331`) omit `cmd_id`; state/control frames include it.
pub fn has_cmd_id(cmd_type: u16) -> bool {
    !matches!(cmd_type, 0x3331 | 0x3332)
}

/// Encodes an inner frame (without the 1-byte BLE chunking header).
pub fn encode_inner_frame(
    cmd_type: u16,
    ble_request_id: u32,
    cmd_id: Option<u32>,
    payload: &[u8],
    random: u8,
) -> Vec<u8> {
    let include_cmd_id = has_cmd_id(cmd_type);
    let total_len = 2 + 1 + 1 + 2 + 4 + if include_cmd_id { 4 } else { 0 } + payload.len() + 2;
    let mut frame = Vec::with_capacity(total_len);
    frame.extend_from_slice(&(total_len as u16).to_le_bytes());
    frame.push(FRAME_MAGIC);
    frame.push(random);
    frame.extend_from_slice(&cmd_type.to_le_bytes());
    frame.extend_from_slice(&ble_request_id.to_le_bytes());
    if include_cmd_id {
        frame.extend_from_slice(&cmd_id.unwrap_or(1).to_le_bytes());
    }
    frame.extend_from_slice(payload);
    let crc = crc16_ccitt_false(&frame);
    frame.extend_from_slice(&crc.to_be_bytes());
    frame
}

/// Decodes and CRC-checks an inner frame (after stripping the 1-byte BLE chunk header).
pub fn decode_inner_frame(inner: &[u8]) -> Result<DecodedFrame, ProtoError> {
    if inner.len() < 12 {
        return Err(ProtoError::FrameTooShort(inner.len()));
    }
    let declared = u16::from_le_bytes([inner[0], inner[1]]) as usize;
    if declared != inner.len() {
        return Err(ProtoError::LengthMismatch {
            declared,
            actual: inner.len(),
        });
    }
    if inner[2] != FRAME_MAGIC {
        return Err(ProtoError::InvalidMagic(inner[2]));
    }
    if !verify_frame_crc(inner) {
        return Err(ProtoError::InvalidCrc);
    }
    let random = inner[3];
    let cmd_type = u16::from_le_bytes([inner[4], inner[5]]);
    let ble_request_id = u32::from_le_bytes([inner[6], inner[7], inner[8], inner[9]]);
    let (cmd_id, payload_start) = if has_cmd_id(cmd_type) {
        if inner.len() < 16 {
            return Err(ProtoError::FrameTooShort(inner.len()));
        }
        (
            Some(u32::from_le_bytes([
                inner[10], inner[11], inner[12], inner[13],
            ])),
            14,
        )
    } else {
        (None, 10)
    };
    let payload = inner[payload_start..inner.len() - 2].to_vec();
    Ok(DecodedFrame {
        random,
        cmd_type,
        ble_request_id,
        cmd_id,
        payload,
        raw_inner: inner.to_vec(),
    })
}

/// Splits an inner frame into BLE GATT packets (`<= 20` bytes each) with framing headers:
/// `(packet_bytes, write_with_response)`.
/// Single-packet frames (`inner.len() <= 19`) use `0x80` + `WithResponse`;
/// multi-packet frames use `0x00` / `0x40` / `0xC0` + `WithoutResponse`.
pub fn encode_ble_packets(inner_frame: &[u8]) -> Vec<(Vec<u8>, bool)> {
    if inner_frame.len() <= MAX_BLE_CHUNK_PAYLOAD {
        let mut pkt = Vec::with_capacity(1 + inner_frame.len());
        pkt.push(PKT_SINGLE);
        pkt.extend_from_slice(inner_frame);
        return vec![(pkt, true)];
    }

    let chunks: Vec<&[u8]> = inner_frame.chunks(MAX_BLE_CHUNK_PAYLOAD).collect();
    let total = chunks.len();
    chunks
        .into_iter()
        .enumerate()
        .map(|(idx, chunk)| {
            let hdr = if idx == 0 {
                PKT_FIRST
            } else if idx + 1 == total {
                PKT_LAST
            } else {
                PKT_MIDDLE
            };
            let mut pkt = Vec::with_capacity(1 + chunk.len());
            pkt.push(hdr);
            pkt.extend_from_slice(chunk);
            (pkt, false)
        })
        .collect()
}

/// Reassembles incoming BLE GATT notifications (`98f00003`) into complete inner frames.
#[derive(Debug, Default)]
pub struct BlePacketAssembler {
    buf: Vec<u8>,
    active: bool,
}

impl BlePacketAssembler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.buf.clear();
        self.active = false;
    }

    /// Feeds one raw notification chunk. Returns `Ok(Some(inner_frame))` when a complete
    /// frame has been assembled (note: `decode_inner_frame` should be called on the result).
    pub fn push(&mut self, data: &[u8]) -> Result<Option<Vec<u8>>, ProtoError> {
        if data.is_empty() {
            return Ok(None);
        }
        let header = data[0];
        let body = &data[1..];
        match header {
            PKT_SINGLE => {
                self.reset();
                Ok(Some(body.to_vec()))
            }
            PKT_FIRST => {
                self.buf.clear();
                if body.len() > MAX_RX_BUFFER {
                    self.reset();
                    return Err(ProtoError::BufferOverflow);
                }
                self.buf.extend_from_slice(body);
                self.active = true;
                Ok(None)
            }
            PKT_MIDDLE => {
                if !self.active {
                    return Ok(None);
                }
                if self.buf.len() + body.len() > MAX_RX_BUFFER {
                    self.reset();
                    return Err(ProtoError::BufferOverflow);
                }
                self.buf.extend_from_slice(body);
                Ok(None)
            }
            PKT_LAST => {
                if !self.active {
                    return Ok(None);
                }
                if self.buf.len() + body.len() > MAX_RX_BUFFER {
                    self.reset();
                    return Err(ProtoError::BufferOverflow);
                }
                self.buf.extend_from_slice(body);
                let out = std::mem::take(&mut self.buf);
                self.active = false;
                Ok(Some(out))
            }
            _ => {
                self.reset();
                Ok(None)
            }
        }
    }
}
