//! Legacy Japanese (Shift-JIS / CP932) filename detection and decoding for ZIP archives.

use encoding_rs::{Encoding, SHIFT_JIS};

/// Returns `true` when `text` contains Hiragana, Katakana, CJK ideographs, CJK punctuation,
/// halfwidth Katakana, or fullwidth forms.
pub fn contains_japanese(text: &str) -> bool {
    text.chars().any(|ch| {
        matches!(
            ch,
            '\u{3000}'..='\u{303F}'
                | '\u{3040}'..='\u{309F}'
                | '\u{30A0}'..='\u{30FF}'
                | '\u{4E00}'..='\u{9FFF}'
                | '\u{FF01}'..='\u{FF60}'
                | '\u{FF61}'..='\u{FF9F}'
        )
    })
}

/// Detects whether non-UTF-8 raw ZIP entry names are encoded in Shift-JIS (CP932).
///
/// Entries that are pure ASCII, valid UTF-8, or already decoded as Japanese by `zip` (for example
/// via an Info-ZIP Unicode Path extra field) are skipped during detection.
pub fn detect_zip_encoding(raw_names: &[(&[u8], Option<&str>)]) -> Option<&'static Encoding> {
    let mut saw_candidate = false;
    let mut saw_japanese = false;

    for &(raw, zip_decoded) in raw_names {
        if raw.is_ascii() || std::str::from_utf8(raw).is_ok() {
            continue;
        }
        if zip_decoded.is_some_and(contains_japanese) {
            continue;
        }
        saw_candidate = true;
        let decoded = SHIFT_JIS.decode_without_bom_handling_and_without_replacement(raw)?;
        if contains_japanese(&decoded) {
            saw_japanese = true;
        }
    }

    (saw_candidate && saw_japanese).then_some(SHIFT_JIS)
}

/// Decodes a single ZIP entry name using `legacy_encoding` when the raw bytes are neither ASCII
/// nor valid UTF-8 and the `zip` crate did not already produce Japanese text.
///
/// Must be called on the raw bytes before splitting on `/` or `\`, so Shift-JIS trail bytes of
/// value `0x5C` (e.g. `表` = `0x95 0x5C`) are never mistaken for path separators.
pub fn decode_zip_name(
    raw: &[u8],
    zip_name: &str,
    legacy_encoding: Option<&'static Encoding>,
) -> String {
    if let Ok(utf8) = std::str::from_utf8(raw) {
        return utf8.to_owned();
    }
    if contains_japanese(zip_name) {
        return zip_name.to_owned();
    }
    if let Some(encoding) = legacy_encoding {
        let (decoded, _) = encoding.decode_without_bom_handling(raw);
        return decoded.into_owned();
    }
    zip_name.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_shift_jis_including_0x5c_trail_bytes() {
        // "音声/表現テスト.txt" in Shift-JIS (`表` contains 0x5C as its trail byte).
        let (encoded, _, had_errors) = SHIFT_JIS.encode("音声/表現テスト.txt");
        assert!(!had_errors);
        let raw = encoded.into_owned();

        let detected = detect_zip_encoding(&[(&raw, Some("garbled"))]);
        assert_eq!(detected, Some(SHIFT_JIS));

        let decoded = decode_zip_name(&raw, "garbled", detected);
        assert_eq!(decoded, "音声/表現テスト.txt");
    }

    #[test]
    fn leaves_utf8_and_unicode_extra_fields_untouched() {
        let utf8 = "音声/テスト.txt".as_bytes();
        assert_eq!(
            detect_zip_encoding(&[(utf8, Some("音声/テスト.txt"))]),
            None
        );
        assert_eq!(
            decode_zip_name(utf8, "音声/テスト.txt", Some(SHIFT_JIS)),
            "音声/テスト.txt"
        );

        // Simulated Info-ZIP Unicode Path extra field where zip_name is already Japanese.
        let (encoded, _, _) = SHIFT_JIS.encode("曲.mp3");
        let raw = encoded.into_owned();
        assert_eq!(detect_zip_encoding(&[(&raw, Some("曲.mp3"))]), None);
        assert_eq!(decode_zip_name(&raw, "曲.mp3", Some(SHIFT_JIS)), "曲.mp3");
    }
}
