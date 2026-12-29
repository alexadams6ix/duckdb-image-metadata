use std::cmp::Ordering;

/// Text from a file: UTF-8 where it is valid, Latin-1 otherwise, up to the first zero byte.
/// Blank text counts as missing.
pub(crate) fn decode(bytes: &[u8]) -> Option<String> {
    let end = bytes.iter().position(|byte| *byte == 0).unwrap_or(bytes.len());
    let bytes = &bytes[..end];
    clean(&match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|byte| char::from(*byte)).collect(),
    })
}

/// Text without the blanks around it, up to the first zero; `None` when nothing is left.
pub(crate) fn clean(text: &str) -> Option<String> {
    let text = text.trim_start_matches(|letter: char| letter.is_whitespace() || letter == '\0');
    let text = text.split('\0').next().unwrap_or_default().trim_end();
    (!text.is_empty()).then(|| text.to_owned())
}

/// UTF-16 without a byte order mark is read in the order that gives plain letters, and in that of
/// the file around it where there are none, as in Japanese.
pub(crate) fn decode_utf16(bytes: &[u8], little: bool) -> Option<String> {
    let zeros = |start: usize| bytes.iter().skip(start).step_by(2).filter(|byte| **byte == 0).count();
    let little = match bytes {
        [0xFF, 0xFE, ..] => true,
        [0xFE, 0xFF, ..] => false,
        _ => match zeros(1).cmp(&zeros(0)) {
            Ordering::Greater => true,
            Ordering::Less => false,
            Ordering::Equal => little,
        },
    };
    let units = bytes.as_chunks().0.iter().map(|pair| match little {
        true => u16::from_le_bytes(*pair),
        false => u16::from_be_bytes(*pair),
    });
    let text: String = char::decode_utf16(units).map(|letter| letter.unwrap_or(char::REPLACEMENT_CHARACTER)).collect();
    clean(text.trim_start_matches('\u{FEFF}'))
}

/// `YYYY:MM:DD HH:MM:SS`, or the same with the marks of ISO 8601, in microseconds since 1970.
/// The time is the one the clock of the camera showed: a time zone behind it is left out.
pub(crate) fn timestamp(text: &str) -> Option<i64> {
    let mut numbers = [0i64; 6];
    let mut rest = text.trim();
    for (index, width) in [4, 2, 2, 2, 2, 2].into_iter().enumerate() {
        // The hour may be missing altogether, the seconds may be missing after the minutes.
        if rest.is_empty() && (index == 3 || index == 5) {
            break;
        }
        if index > 0 {
            rest = rest.strip_prefix([':', '-', ' ', 'T', 't'])?;
        }
        let digits = rest.get(..width).filter(|digits| digits.bytes().all(|byte| byte.is_ascii_digit()))?;
        numbers[index] = digits.parse().ok()?;
        rest = &rest[width..];
        // Whatever follows the minutes other than seconds is a time zone.
        if index == 4 && !rest.starts_with(':') {
            break;
        }
    }
    let [year, month, day, hour, minute, second] = numbers;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 => 28 + i64::from(leap),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    if year == 0 || !(1..=days).contains(&day) || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    // Days since 1970, counted in years that start in March so the leap day comes last.
    let (year, month) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = year * 365 + year / 4 - year / 100 + year / 400 + (month * 153 + 2) / 5 + day - 719_469;
    Some(((days * 24 + hour) * 60 + minute) * 60_000_000 + second * 1_000_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_clock_of_the_camera() {
        assert_eq!(timestamp("1970:01:01 00:00:00"), Some(0));
        assert_eq!(timestamp("2026:12:25 18:50:25"), Some(1_798_224_625_000_000));
        assert_eq!(timestamp("2026-12-25T18:50:25.123-05:00"), Some(1_798_224_625_000_000));
        assert_eq!(timestamp("2026-12-25T18:50Z"), Some(1_798_224_600_000_000));
        assert_eq!(timestamp("2026-12-25"), Some(1_798_156_800_000_000));
        assert_eq!(timestamp("2000:02:29 12:00:00"), Some(951_825_600_000_000));
        assert_eq!(timestamp("1969:12:31 23:59:59"), Some(-1_000_000));
    }

    #[test]
    fn refuses_times_that_do_not_exist() {
        for text in [
            "",
            "0000:00:00 00:00:00",
            "    :  :     :  :  ",
            "2026:13:01 00:00:00",
            "2026:02:29 00:00:00",
            "2026:12:25 24:00:00",
            "2026:12",
            "2026",
            "20261225",
            "yesterday",
            "２０26:12:25 00:00:00",
        ] {
            assert_eq!(timestamp(text), None, "{text}");
        }
    }

    #[test]
    fn reads_both_orders_of_utf16() {
        let big: Vec<u8> = "Steps: 20, ü".encode_utf16().flat_map(u16::to_be_bytes).collect();
        let little: Vec<u8> = "Steps: 20, ü".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(decode_utf16(&big, true).as_deref(), Some("Steps: 20, ü"));
        assert_eq!(decode_utf16(&little, false).as_deref(), Some("Steps: 20, ü"));
        assert_eq!(decode_utf16(&[], false), None);
        assert_eq!(decode_utf16(b"\0A\0B\0\0\0C", true).as_deref(), Some("AB"));
        let japanese: Vec<u8> = "日本語".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(decode_utf16(&japanese, true).as_deref(), Some("日本語"));
    }

    #[test]
    fn reads_old_and_new_letters() {
        assert_eq!(decode("Café\0rest".as_bytes()).as_deref(), Some("Café"));
        assert_eq!(decode(b"Caf\xE9 ").as_deref(), Some("Café"));
        assert_eq!(decode(b"   \0"), None);
    }
}
