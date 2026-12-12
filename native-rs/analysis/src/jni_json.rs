//! Port of analysis_jni.cpp's JSON serialization. The C++ used snprintf("%.6g");
//! this reproduces C's %g semantics exactly (6 significant digits, trailing
//! zeros stripped, scientific notation when the exponent is < -4 or >= 6).

pub(crate) fn format_g6(value: f64) -> String {
    if !value.is_finite() || value > 1e308 || value < -1e308 {
        return "null".to_string();
    }
    // Reproduce C's %.6g exactly:
    //  - round to 6 SIGNIFICANT digits (banker-free, round-half-away like glibc's printf)
    //  - style %e if exponent < -4 or >= 6, else %f with (6 - 1 - exp) decimals
    //  - strip trailing zeros / trailing '.'
    // The reliable way: format via Rust's {:.*} after computing the decimal
    // count from the first significant digit, then strip.
    let negative = value < 0.0 || (value == 0.0 && value.is_sign_negative());
    let abs = value.abs();
    let exp = if abs == 0.0 { 0 } else { abs.log10().floor() as i32 };
    if exp < -4 || exp >= 6 {
        // %e form: 6 sig digits => 5 after the point.
        let mut mantissa = format!("{:.5}", abs / 10f64.powi(exp));
        // format!("{:.5}") of abse1 is exact enough; simpler: use abs with exp:
        mantissa = format!("{:.5e}", abs);
        // Rust gives "6.12345e4"; extract mantissa/exponent.
        if let Some(pos) = mantissa.find('e') {
            let mut m: String = mantissa[..pos].to_string();
            let e: String = mantissa[pos + 1..].to_string();
            while m.ends_with('0') { m.pop(); }
            if m.ends_with('.') { m.pop(); }
            let sign = if e.starts_with('-') { "-" } else { "+" };
            let digits = e.trim_start_matches('-').trim_start_matches('+');
            let digits = if digits.len() < 2 { format!("0{digits}") } else { digits.to_string() };
            return format!("{}{m}e{sign}{digits}", if negative { "-" } else { "" });
        }
        mantissa
    } else {
        // %f form: decimals = precision(6) - 1 - exp, but never below 0.
        let decimals = (6 - 1 - exp).max(0) as usize;
        let mut s = format!("{:.*}", decimals, abs);
        if s.contains('.') {
            while s.ends_with('0') { s.pop(); }
            if s.ends_with('.') { s.pop(); }
        }
        if s == "0" && negative { return "-0".to_string(); }
        format!("{}{s}", if negative { "-" } else { "" })
    }
}

pub(crate) fn append_string(out: &mut String, value: &str) {
    out.push('"');
    for ch in value.chars() {
        if (ch as u32) >= 32 && (ch as u32) < 127 && ch != '"' && ch != '\\' {
            out.push(ch);
        }
    }
    out.push('"');
}

pub(crate) fn append_number(out: &mut String, value: f64) {
    if !value.is_finite() || value > 1e308 || value < -1e308 {
        out.push_str("null");
        return;
    }
    out.push_str(&format_g6(value));
}

pub(crate) fn append_doubles(out: &mut String, values: &[f64]) {
    out.push('[');
    for (index, v) in values.iter().enumerate() {
        if index > 0 { out.push(','); }
        append_number(out, *v);
    }
    out.push(']');
}

use crate::{EnergyPoint, MixCuePoint};

pub(crate) fn append_energy_curve(out: &mut String, points: &[EnergyPoint]) {
    out.push('[');
    for (index, p) in points.iter().enumerate() {
        if index > 0 { out.push(','); }
        out.push_str("{\"t\":");
        append_number(out, p.time);
        out.push_str(",\"e\":");
        append_number(out, p.energy);
        out.push('}');
    }
    out.push(']');
}

pub(crate) fn append_cue_points(out: &mut String, points: &[MixCuePoint]) {
    out.push('[');
    for (index, p) in points.iter().enumerate() {
        if index > 0 { out.push(','); }
        out.push_str("{\"t\":");
        append_number(out, p.time);
        out.push_str(",\"s\":");
        append_number(out, p.score);
        out.push_str(",\"y\":");
        append_string(out, &p.r#type);
        out.push('}');
    }
    out.push(']');
}

pub(crate) fn append_field(out: &mut String, name: &str, value: f64, first: bool) {
    if !first { out.push(','); }
    out.push('"');
    out.push_str(name);
    out.push_str("\":");
    append_number(out, value);
}

/// Convenience for the C++ default `first = false`.
#[allow(unused)]
pub(crate) fn field(out: &mut String, name: &str, value: f64) {
    append_field(out, name, value, false);
}
