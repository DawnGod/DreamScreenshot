//! Safe conversion between UTF-8 byte offsets and platform UTF-16 text ranges.

pub(crate) fn utf16_to_utf8_offset(text: &str, offset: usize) -> usize {
    let mut units = 0usize;
    for (byte_index, ch) in text.char_indices() {
        if units >= offset {
            return byte_index;
        }
        let next = units + ch.len_utf16();
        if offset < next {
            return byte_index + ch.len_utf8();
        }
        units = next;
    }
    text.len()
}

pub(crate) fn utf8_to_utf16_offset(text: &str, byte_offset: usize) -> usize {
    let boundary = byte_offset.min(text.len());
    let boundary = (0..=boundary)
        .rev()
        .find(|index| text.is_char_boundary(*index))
        .unwrap_or(0);
    text[..boundary].encode_utf16().count()
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_and_utf8_offsets_handle_cjk_and_supplementary_characters() {
        let text = "A中😊B";
        assert_eq!(utf8_to_utf16_offset(text, 0), 0);
        assert_eq!(utf8_to_utf16_offset(text, 1), 1);
        assert_eq!(utf8_to_utf16_offset(text, 4), 2);
        assert_eq!(utf8_to_utf16_offset(text, 8), 4);

        assert_eq!(utf16_to_utf8_offset(text, 0), 0);
        assert_eq!(utf16_to_utf8_offset(text, 1), 1);
        assert_eq!(utf16_to_utf8_offset(text, 2), 4);
        // An offset inside a surrogate pair is normalized to the next UTF-8 boundary.
        assert_eq!(utf16_to_utf8_offset(text, 3), 8);
        assert_eq!(utf16_to_utf8_offset(text, 4), 8);
    }
}

