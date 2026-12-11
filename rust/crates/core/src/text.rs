//! Text formatting helpers that reproduce the .NET format strings the C# app used, so that user-visible
//! strings stay identical (invariant culture: `.` as the decimal separator).

use std::fmt::Write as _;

/// Bytes as upper-case hex pairs separated by single spaces (`"01 A0 FF"`), empty for no bytes.
pub fn hex_bytes(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 3);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        let _ = write!(s, "{b:02X}");
    }
    s
}

/// .NET `{n:+0;-0;0}`: `+5`, `-5`, `0`.
pub fn signed(n: i64) -> String {
    match n {
        0 => "0".to_owned(),
        n if n > 0 => format!("+{n}"),
        n => n.to_string(),
    }
}

/// .NET `{n:+0;-0}` (no zero section, so zero uses the positive one): `+5`, `-5`, `+0`.
pub fn signed_no_zero(n: i64) -> String {
    if n >= 0 { format!("+{n}") } else { n.to_string() }
}

/// .NET custom format `0.##…` with `max_decimals` optional decimals, e.g. `fixed(2.5, 2) == "2.5"`,
/// `fixed(3.0, 2) == "3"`, `fixed(0.125, 2) == "0.13"`.
///
/// Like .NET Core 3.0+, the value is first rounded to 15 significant digits, then rounded half away from
/// zero to `max_decimals` decimals; trailing zeros are dropped. A negative value that rounds to zero keeps
/// its sign (`"-0"`), as .NET does.
pub fn fixed(x: f64, max_decimals: usize) -> String {
    if x.is_nan() {
        return "NaN".to_owned();
    }
    if x.is_infinite() {
        return if x > 0.0 { "∞".to_owned() } else { "-∞".to_owned() };
    }
    let negative = x.is_sign_negative() && x != 0.0;
    let a = x.abs();
    if a == 0.0 {
        return "0".to_owned();
    }
    // 15 significant digits: d.dddddddddddddde<exp>
    let sci = format!("{a:.14e}");
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let mut digits: Vec<u8> = mantissa.bytes().filter(u8::is_ascii_digit).map(|b| b - b'0').collect();
    // Number = 0.d1d2d3... × 10^(exp+1); `point` = digits before the decimal point (can be <= 0).
    let mut point = exp + 1;
    // Keep `point + max_decimals` digits, rounding half away from zero on the decimal digit string.
    let keep = point + max_decimals as i32;
    if keep < 0 {
        digits.clear();
    } else if (keep as usize) < digits.len() {
        let round_up = digits[keep as usize] >= 5;
        digits.truncate(keep as usize);
        if round_up {
            let mut i = digits.len();
            loop {
                if i == 0 {
                    digits.insert(0, 1);
                    point += 1;
                    break;
                }
                i -= 1;
                if digits[i] == 9 {
                    digits[i] = 0;
                } else {
                    digits[i] += 1;
                    break;
                }
            }
        }
    }
    // Integer part.
    let mut int_part = String::new();
    for i in 0..point.max(0) {
        let d = digits.get(i as usize).copied().unwrap_or(0);
        int_part.push((b'0' + d) as char);
    }
    let int_part = int_part.trim_start_matches('0');
    let int_part = if int_part.is_empty() { "0" } else { int_part };
    // Fraction part.
    let mut frac = String::new();
    for k in 0..max_decimals as i32 {
        let idx = point + k;
        let d = if idx < 0 {
            0
        } else {
            digits.get(idx as usize).copied().unwrap_or(0)
        };
        frac.push((b'0' + d) as char);
    }
    let frac = frac.trim_end_matches('0');
    let mut s = String::new();
    if negative {
        s.push('-');
    }
    s.push_str(int_part);
    if !frac.is_empty() {
        s.push('.');
        s.push_str(frac);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_format() {
        assert_eq!(hex_bytes(&[]), "");
        assert_eq!(hex_bytes(&[0x01]), "01");
        assert_eq!(hex_bytes(&[0x01, 0xA0, 0xFF, 0x0c]), "01 A0 FF 0C");
    }

    #[test]
    fn signed_formats() {
        assert_eq!(signed(5), "+5");
        assert_eq!(signed(-5), "-5");
        assert_eq!(signed(0), "0");
        assert_eq!(signed_no_zero(0), "+0");
        assert_eq!(signed_no_zero(120), "+120");
        assert_eq!(signed_no_zero(-240), "-240");
    }

    #[test]
    fn fixed_formats() {
        assert_eq!(fixed(3.0, 2), "3");
        assert_eq!(fixed(2.5, 2), "2.5");
        assert_eq!(fixed(1.0, 2), "1");
        assert_eq!(fixed(0.125, 2), "0.13");
        assert_eq!(fixed(2.675, 2), "2.68");
        assert_eq!(fixed(1.0 / 3.0, 2), "0.33");
        assert_eq!(fixed(2.0 / 3.0, 2), "0.67");
        assert_eq!(fixed(0.999, 2), "1");
        assert_eq!(fixed(99.999, 2), "100");
        assert_eq!(fixed(0.001, 2), "0");
        assert_eq!(fixed(-0.001, 2), "-0");
        assert_eq!(fixed(-1.5, 2), "-1.5");
        assert_eq!(fixed(0.0, 2), "0");
        assert_eq!(fixed(123456.0, 2), "123456");
        assert_eq!(fixed(0.05, 2), "0.05");
        assert_eq!(fixed(0.005, 2), "0.01");
        assert_eq!(fixed(1e-7, 2), "0");
        assert_eq!(fixed(1e20, 2), "100000000000000000000");
        assert_eq!(fixed(120.0 / 120.0, 2), "1");
        assert_eq!(fixed(60.0 / 120.0, 2), "0.5");
    }
}
