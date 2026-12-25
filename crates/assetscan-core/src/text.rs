//! Decoding of hand-written settings files.

use encoding_rs::{Encoding, SHIFT_JIS};

/// Decodes by byte order mark, then as UTF-8, then as Shift-JIS, which is what
/// existing installations use.
pub fn decode(bytes: &[u8]) -> String {
    if let Some((encoding, bom_len)) = Encoding::for_bom(bytes) {
        let (text, _) = encoding.decode_without_bom_handling(&bytes[bom_len..]);
        return text.into_owned();
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => SHIFT_JIS.decode_without_bom_handling(bytes).0.into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_the_encodings_in_use() {
        assert_eq!(decode("設定".as_bytes()), "設定");
        assert_eq!(decode("\u{feff}設定".as_bytes()), "設定");
        assert_eq!(decode(&SHIFT_JIS.encode("設定").0), "設定");
        assert_eq!(decode(&[0xff, 0xfe, 0x41, 0x00]), "A");
    }
}
