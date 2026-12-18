// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! The value of a column: typed, and as text in the form that tmctl prints.

use std::fmt::Write as _;

use crate::{Cell, Column, ColumnType};

/// An unsigned little-endian integer of 1, 2, 4 or 8 bytes.
pub(crate) fn unsigned(bytes: &[u8]) -> Option<u64> {
    matches!(bytes.len(), 1 | 2 | 4 | 8).then(|| {
        let mut wide = [0u8; 8];
        wide[..bytes.len()].copy_from_slice(bytes);
        u64::from_le_bytes(wide)
    })
}

/// A signed little-endian integer of 1, 2, 4 or 8 bytes.
pub(crate) fn signed(bytes: &[u8]) -> Option<i64> {
    let negative = bytes.last().is_some_and(|byte| byte & 0x80 != 0);
    matches!(bytes.len(), 1 | 2 | 4 | 8).then(|| {
        let mut wide = [if negative { 0xff } else { 0 }; 8];
        wide[..bytes.len()].copy_from_slice(bytes);
        i64::from_le_bytes(wide)
    })
}

/// Seconds in the bytes before the last 4, and microseconds in the last 4.
fn timeval(bytes: &[u8]) -> Option<(u64, u32)> {
    let split = bytes.len().checked_sub(4)?;
    let microseconds = u32::from_le_bytes(bytes[split..].try_into().ok()?);
    Some((unsigned(&bytes[..split]).unwrap_or(0), microseconds))
}

pub(crate) fn decode(column: &Column, bytes: &[u8]) -> Cell {
    match column.kind {
        ColumnType::Signed => signed(bytes).map_or(Cell::None, Cell::Signed),
        kind if kind.is_unsigned() => unsigned(bytes).map_or(Cell::None, Cell::Unsigned),
        ColumnType::Text => Cell::Text(crate::segment::text(bytes)),
        ColumnType::Bin | ColumnType::Dec | ColumnType::Hex => Cell::Bytes(bytes.to_vec()),
        ColumnType::Timeval => {
            timeval(bytes).map_or(Cell::None, |(seconds, microseconds)| Cell::Timeval {
                seconds,
                microseconds,
            })
        }
        ColumnType::Double => bytes
            .get(..8)
            .and_then(|b| b.try_into().ok())
            .map_or(Cell::None, |b| Cell::Double(f64::from_le_bytes(b))),
        _ => Cell::None,
    }
}

pub(crate) fn text(column: &Column, bytes: &[u8]) -> String {
    match column.kind {
        ColumnType::Signed => signed(bytes).unwrap_or(0).to_string(),
        ColumnType::UnsignedHex => format!("{:X}", unsigned(bytes).unwrap_or(0)),
        kind if kind.is_unsigned() => unsigned(bytes).unwrap_or(0).to_string(),
        ColumnType::Text => crate::segment::text(bytes),
        ColumnType::Bin => bytes
            .iter()
            .map(|byte| format!("{:04b}:{:04b}", byte >> 4, byte & 0xf))
            .collect::<Vec<_>>()
            .join(" "),
        ColumnType::Dec => bytes
            .iter()
            .map(u8::to_string)
            .collect::<Vec<_>>()
            .join("."),
        ColumnType::Hex => bytes
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<Vec<_>>()
            .join(":"),
        ColumnType::Timeval => timeval(bytes).map_or_else(String::new, |(seconds, micro)| {
            format!("{seconds}.{micro:06}")
        }),
        ColumnType::Double => bytes
            .get(..8)
            .and_then(|b| b.try_into().ok())
            .map_or_else(String::new, |b| general(f64::from_le_bytes(b))),
        _ => String::new(),
    }
}

/// A double as C prints it with `%g`: six significant digits, without
/// trailing zeros, and an exponent when it is below -4 or from 6.
#[must_use]
pub fn general(value: f64) -> String {
    let sign = if value.is_sign_negative() { "-" } else { "" };
    if value.is_nan() {
        return format!("{sign}nan");
    }
    if value.is_infinite() {
        return format!("{sign}inf");
    }
    if value == 0.0 {
        return format!("{sign}0");
    }
    let scientific = format!("{:.5e}", value.abs());
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let mut out = String::from(sign);
    if (-4..6).contains(&exponent) {
        let decimals = usize::try_from(5 - exponent).unwrap_or(0);
        out.push_str(trim(&format!("{:.*}", decimals, value.abs())));
    } else {
        out.push_str(trim(mantissa));
        let _ = write!(
            out,
            "e{}{:02}",
            if exponent < 0 { '-' } else { '+' },
            exponent.unsigned_abs()
        );
    }
    out
}

fn trim(number: &str) -> &str {
    if number.contains('.') {
        number.trim_end_matches('0').trim_end_matches('.')
    } else {
        number
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_double_prints_as_c_prints_it() {
        for (value, text) in [
            (0.0, "0"),
            (1.0, "1"),
            (0.5, "0.5"),
            (123_456.0, "123456"),
            (1_234_567.0, "1.23457e+06"),
            (0.000_1, "0.0001"),
            (0.000_012_5, "1.25e-05"),
            (-2.5, "-2.5"),
            (1e100, "1e+100"),
            (f64::INFINITY, "inf"),
        ] {
            assert_eq!(general(value), text, "{value}");
        }
    }

    #[test]
    fn integers_of_other_sizes_are_not_values() {
        assert_eq!(unsigned(&[1, 0, 0]), None);
        assert_eq!(signed(&[0xff, 0xff]), Some(-1));
        assert_eq!(unsigned(&[0x50, 0]), Some(80));
    }
}
