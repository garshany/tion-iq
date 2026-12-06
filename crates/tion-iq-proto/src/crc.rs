/// Computes CRC-16/CCITT-FALSE (poly `0x1021`, init `0xFFFF`, non-reflected, xorout `0x0000`).
pub fn crc16_ccitt_false(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in data {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            if (crc & 0x8000) != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

/// Verifies a full inner frame ending with 2-byte big-endian CRC-16/CCITT-FALSE.
/// Running CRC-16/CCITT-FALSE across the entire frame including its trailing BE CRC yields `0`.
pub fn verify_frame_crc(inner_frame: &[u8]) -> bool {
    if inner_frame.len() < 2 {
        return false;
    }
    crc16_ccitt_false(inner_frame) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_check_vector() {
        assert_eq!(crc16_ccitt_false(b"123456789"), 0x29B1);
    }

    #[test]
    fn frame_residue_is_zero() {
        let body = [0x0c, 0x00, 0x3a, 0xad, 0x32, 0x33, 0x01, 0x00, 0x00, 0x00];
        let crc = crc16_ccitt_false(&body);
        let mut frame = body.to_vec();
        frame.extend_from_slice(&crc.to_be_bytes());
        assert!(verify_frame_crc(&frame));
    }
}
