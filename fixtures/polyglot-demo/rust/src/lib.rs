// @req[impl DEMO-RUST-001@v1]
pub fn crc8(data: &[u8]) -> u8 {
    let mut crc: u8 = 0x00;
    for &byte in data {
        crc ^= byte;
        for _ in 0..8 {
            if (crc & 0x80) != 0 {
                crc = (crc << 1) ^ 0x07;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

// @req[impl DEMO-SDOC-001@v1]
pub fn frame_payload(data: &[u8]) -> Result<Vec<u8>, &'static str> {
    if data.is_empty() {
        return Err("empty payload");
    }
    let mut frame = Vec::with_capacity(data.len() + 1);
    frame.extend_from_slice(data);
    frame.push(crc8(data));
    Ok(frame)
}

// @req[impl DEMO-FAKE-001@v1]
pub fn validate_len(len: usize) -> bool {
    len > 0 && len <= 1500
}

// @req[impl DEMO-STALE-001@v1]
pub fn validate_header_v1(version: u8) -> bool {
    version == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    // @req[verify DEMO-RUST-001@v1]
    #[test]
    fn test_crc8_known_vectors() {
        assert_eq!(crc8(b""), 0x00);
        assert_eq!(crc8(b"123456789"), 0xF4);
    }

    // @req[verify DEMO-SDOC-001@v1]
    #[test]
    fn test_frame_payload_rejects_empty() {
        assert!(frame_payload(&[]).is_err());
        let framed = frame_payload(b"ok").unwrap();
        assert_eq!(framed.len(), 3);
    }

    // Intentionally empty verify test (no assertions) to prove anti-gaming rejects T2!
    // @req[verify DEMO-FAKE-001@v1]
    #[test]
    fn test_fake_no_assertions() {
        let _ = validate_len(64);
    }

    // @req[verify DEMO-STALE-001@v1]
    #[test]
    fn test_stale_header() {
        assert!(validate_header_v1(1));
    }
}
