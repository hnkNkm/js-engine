use js_common::AtomId;

use crate::arena::{ObjectId, RealmId};
use crate::builtins::define_method;
use crate::embedder::VmError;
use crate::heap::{ExoticData, ObjectRecord};
use crate::shape::PropertyFlags;
use crate::value::JsValue;
use crate::vm::Runtime;

const MS_PER_DAY: i64 = 86_400_000;
const MAX_TIME_MS: f64 = 8.64e15;

pub fn install(rt: &mut Runtime, realm: RealmId) {
    let (obj_proto, date_proto) = {
        let r = &rt.realms[realm.0 as usize];
        (r.object_proto, r.date_proto)
    };

    define_method(rt, date_proto, "getTime", proto_get_time);
    define_method(rt, date_proto, "valueOf", proto_get_time);
    define_method(rt, date_proto, "setTime", proto_set_time);
    define_method(rt, date_proto, "toISOString", proto_to_iso_string);
    define_method(rt, date_proto, "toJSON", proto_to_json);
    define_method(rt, date_proto, "toString", proto_to_string);
    define_method(rt, date_proto, "toUTCString", proto_to_utc_string);
    define_method(rt, date_proto, "toGMTString", proto_to_utc_string);
    define_method(rt, date_proto, "toDateString", proto_to_date_string);
    define_method(rt, date_proto, "toTimeString", proto_to_time_string);
    define_method(rt, date_proto, "toLocaleDateString", proto_to_date_string);
    define_method(rt, date_proto, "toLocaleTimeString", proto_to_time_string);
    define_method(
        rt,
        date_proto,
        "getTimezoneOffset",
        proto_get_timezone_offset,
    );
    define_method(rt, date_proto, "getUTCFullYear", proto_get_year);
    define_method(rt, date_proto, "getFullYear", proto_get_year);
    define_method(rt, date_proto, "getUTCMonth", proto_get_month);
    define_method(rt, date_proto, "getMonth", proto_get_month);
    define_method(rt, date_proto, "getUTCDate", proto_get_date);
    define_method(rt, date_proto, "getDate", proto_get_date);
    define_method(rt, date_proto, "getUTCDay", proto_get_day);
    define_method(rt, date_proto, "getDay", proto_get_day);
    define_method(rt, date_proto, "getUTCHours", proto_get_hours);
    define_method(rt, date_proto, "getHours", proto_get_hours);
    define_method(rt, date_proto, "getUTCMinutes", proto_get_minutes);
    define_method(rt, date_proto, "getMinutes", proto_get_minutes);
    define_method(rt, date_proto, "getUTCSeconds", proto_get_seconds);
    define_method(rt, date_proto, "getSeconds", proto_get_seconds);
    define_method(rt, date_proto, "getUTCMilliseconds", proto_get_ms);
    define_method(rt, date_proto, "getMilliseconds", proto_get_ms);
    define_method(rt, date_proto, "setUTCFullYear", proto_set_full_year);
    define_method(rt, date_proto, "setUTCMonth", proto_set_month);
    define_method(rt, date_proto, "setUTCDate", proto_set_date);
    define_method(rt, date_proto, "setUTCHours", proto_set_hours);
    define_method(rt, date_proto, "setUTCMinutes", proto_set_minutes);
    define_method(rt, date_proto, "setUTCSeconds", proto_set_seconds);
    define_method(rt, date_proto, "setUTCMilliseconds", proto_set_ms);
    // Local time is UTC in this engine, so the local setters share the UTC
    // implementations (and getTimezoneOffset is always 0 for valid dates).
    define_method(rt, date_proto, "setFullYear", proto_set_full_year);
    define_method(rt, date_proto, "setMonth", proto_set_month);
    define_method(rt, date_proto, "setDate", proto_set_date);
    define_method(rt, date_proto, "setHours", proto_set_hours);
    define_method(rt, date_proto, "setMinutes", proto_set_minutes);
    define_method(rt, date_proto, "setSeconds", proto_set_seconds);
    define_method(rt, date_proto, "setMilliseconds", proto_set_ms);
    define_method(rt, date_proto, "setYear", proto_set_year);

    let ctor_id = rt.heap.register_native_ctor(AtomId::DATE, ctor_date);
    let ctor_val = JsValue::from_native_fn(ctor_id);
    let backing = rt.heap.ensure_native_backing_object(ctor_id, obj_proto);
    rt.heap.set_own_property_with_flags(
        backing,
        AtomId::PROTOTYPE.into(),
        JsValue::from_object(date_proto),
        PropertyFlags::NON_ENUM_CONST,
    );
    rt.heap.set_own_property_with_flags(
        date_proto,
        AtomId::CONSTRUCTOR.into(),
        ctor_val,
        PropertyFlags::BUILTIN_METHOD,
    );
    define_method(rt, backing, "now", static_now);
    define_method(rt, backing, "UTC", static_utc);
    define_method(rt, backing, "parse", static_parse);

    rt.set_global(realm, AtomId::DATE, ctor_val);
}

#[inline]
fn time_clip(ms: f64) -> f64 {
    if !ms.is_finite() || ms.abs() > MAX_TIME_MS {
        f64::NAN
    } else if ms == 0.0 {
        0.0
    } else {
        ms.trunc()
    }
}

/// Howard Hinnant's Gregorian calendar algorithm: civil date -> days since 1970-01-01.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400; // [0, 399]
    let m_adj = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * m_adj + 2) / 5 + day - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era * 146_097 + doe - 719_468
}

/// Howard Hinnant's inverse: days since 1970-01-01 -> (year, month 1..=12, day 1..=31).
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

#[derive(Clone, Copy, Debug)]
struct DateParts {
    year: i64,
    month: i64,   // 0..=11
    day: i64,     // 1..=31
    weekday: i64, // 0 = Sun .. 6 = Sat
    hour: i64,
    minute: i64,
    second: i64,
    ms: i64,
}

fn decompose_ms(ms_f: f64) -> Option<DateParts> {
    if !ms_f.is_finite() || ms_f.abs() > MAX_TIME_MS {
        return None;
    }
    let total = ms_f.trunc() as i64;
    let days = total.div_euclid(MS_PER_DAY);
    let rem = total.rem_euclid(MS_PER_DAY);
    let (year, month_1, day) = civil_from_days(days);
    // 1970-01-01 was Thursday (4).
    let weekday = (days + 4).rem_euclid(7);
    let hour = rem / 3_600_000;
    let minute = (rem % 3_600_000) / 60_000;
    let second = (rem % 60_000) / 1_000;
    let ms = rem % 1_000;
    Some(DateParts {
        year,
        month: month_1 - 1,
        day,
        weekday,
        hour,
        minute,
        second,
        ms,
    })
}

pub fn format_iso(ms: f64) -> Option<String> {
    let p = decompose_ms(ms)?;
    let year_str = if (0..=9999).contains(&p.year) {
        format!("{:04}", p.year)
    } else if p.year < 0 {
        format!("-{:06}", p.year.unsigned_abs())
    } else {
        format!("+{:06}", p.year)
    };
    Some(format!(
        "{year_str}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        p.month + 1,
        p.day,
        p.hour,
        p.minute,
        p.second,
        p.ms
    ))
}

pub fn format_date_string(ms: f64) -> String {
    format_iso(ms).unwrap_or_else(|| "Invalid Date".to_string())
}

const WEEKDAY_NAMES: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTH_NAMES: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn format_year(year: i64) -> String {
    if (0..=9999).contains(&year) {
        format!("{:04}", year)
    } else if year < 0 {
        format!("-{:06}", year.unsigned_abs())
    } else {
        format!("+{:06}", year)
    }
}

fn format_utc_string(ms: f64) -> String {
    let Some(p) = decompose_ms(ms) else {
        return "Invalid Date".to_string();
    };
    format!(
        "{}, {:02} {} {} {:02}:{:02}:{:02} GMT",
        WEEKDAY_NAMES[p.weekday as usize],
        p.day,
        MONTH_NAMES[p.month as usize],
        format_year(p.year),
        p.hour,
        p.minute,
        p.second
    )
}

fn format_date_only_string(ms: f64) -> String {
    let Some(p) = decompose_ms(ms) else {
        return "Invalid Date".to_string();
    };
    format!(
        "{} {} {:02} {}",
        WEEKDAY_NAMES[p.weekday as usize],
        MONTH_NAMES[p.month as usize],
        p.day,
        format_year(p.year)
    )
}

fn format_time_only_string(ms: f64) -> String {
    let Some(p) = decompose_ms(ms) else {
        return "Invalid Date".to_string();
    };
    format!(
        "{:02}:{:02}:{:02} GMT+0000 (Coordinated Universal Time)",
        p.hour, p.minute, p.second
    )
}

fn compose_utc_parts(
    year: f64,
    month0: f64,
    day: f64,
    hour: f64,
    minute: f64,
    second: f64,
    ms: f64,
) -> f64 {
    if ![year, month0, day, hour, minute, second, ms]
        .iter()
        .all(|v| v.is_finite())
    {
        return f64::NAN;
    }
    let mut y = year.trunc() as i64;
    let m0 = month0.trunc() as i64;
    y += m0.div_euclid(12);
    let m = m0.rem_euclid(12) + 1;
    let d = day.trunc() as i64;
    let days = days_from_civil(y, m, d);
    let total = (days as f64) * (MS_PER_DAY as f64)
        + hour.trunc() * 3_600_000.0
        + minute.trunc() * 60_000.0
        + second.trunc() * 1_000.0
        + ms.trunc();
    time_clip(total)
}

fn arg_or(args: &[JsValue], idx: usize, default: f64) -> f64 {
    match args.get(idx) {
        Some(v) if !v.is_undefined() => v.to_number_lossy(),
        _ => default,
    }
}

fn make_utc_ms(args: &[JsValue]) -> f64 {
    if args.is_empty() {
        return f64::NAN;
    }
    let y_raw = args[0].to_number_lossy();
    let m_raw = args.get(1).map(|v| v.to_number_lossy()).unwrap_or(0.0);
    let d_raw = args.get(2).map(|v| v.to_number_lossy()).unwrap_or(1.0);
    let h_raw = args.get(3).map(|v| v.to_number_lossy()).unwrap_or(0.0);
    let min_raw = args.get(4).map(|v| v.to_number_lossy()).unwrap_or(0.0);
    let s_raw = args.get(5).map(|v| v.to_number_lossy()).unwrap_or(0.0);
    let ms_raw = args.get(6).map(|v| v.to_number_lossy()).unwrap_or(0.0);

    if ![y_raw, m_raw, d_raw, h_raw, min_raw, s_raw, ms_raw]
        .iter()
        .all(|v| v.is_finite())
    {
        return f64::NAN;
    }

    let mut y = y_raw.trunc() as i64;
    if (0..=99).contains(&y) {
        y += 1900;
    }
    let m0 = m_raw.trunc() as i64;
    y += m0.div_euclid(12);
    let m = m0.rem_euclid(12) + 1;
    let d = d_raw.trunc() as i64;
    let days = days_from_civil(y, m, d);
    let total_ms = (days as f64) * (MS_PER_DAY as f64)
        + h_raw.trunc() * 3_600_000.0
        + min_raw.trunc() * 60_000.0
        + s_raw.trunc() * 1_000.0
        + ms_raw.trunc();
    time_clip(total_ms)
}

fn parse_iso_date(input: &str) -> f64 {
    let s = input.trim();
    if s.is_empty() {
        return f64::NAN;
    }
    let (sign, rest) = if let Some(r) = s.strip_prefix('+') {
        (1i64, r)
    } else if let Some(r) = s.strip_prefix('-') {
        (-1i64, r)
    } else {
        (1i64, s)
    };
    let (date_part, time_and_tz) = match rest.find('T') {
        Some(idx) => (&rest[..idx], Some(&rest[idx + 1..])),
        None => (rest, None),
    };
    let d_parts: Vec<&str> = date_part.split('-').collect();
    if d_parts.is_empty() || d_parts.len() > 3 {
        return f64::NAN;
    }
    let Ok(year_abs) = d_parts[0].parse::<i64>() else {
        return f64::NAN;
    };
    if year_abs == 0 && sign < 0 {
        return f64::NAN;
    }
    let year = sign * year_abs;
    let month: i64 = match d_parts.get(1) {
        Some(m) => match m.parse::<i64>() {
            Ok(v) if (1..=12).contains(&v) => v,
            _ => return f64::NAN,
        },
        None => 1,
    };
    let day: i64 = match d_parts.get(2) {
        Some(d) => match d.parse::<i64>() {
            Ok(v) if (1..=31).contains(&v) => v,
            _ => return f64::NAN,
        },
        None => 1,
    };

    let mut hour = 0i64;
    let mut minute = 0i64;
    let mut second = 0i64;
    let mut millis = 0i64;
    let mut tz_offset_ms = 0i64;

    if let Some(tt) = time_and_tz {
        let (time_part, tz_part) = if let Some(stripped) = tt.strip_suffix('Z') {
            (stripped, None)
        } else if let Some(idx) = tt.rfind(['+', '-']) {
            (&tt[..idx], Some(&tt[idx..]))
        } else {
            (tt, None)
        };
        let t_parts: Vec<&str> = time_part.split(':').collect();
        if t_parts.len() < 2 || t_parts.len() > 3 {
            return f64::NAN;
        }
        hour = match t_parts[0].parse::<i64>() {
            Ok(v) if (0..=24).contains(&v) => v,
            _ => return f64::NAN,
        };
        minute = match t_parts[1].parse::<i64>() {
            Ok(v) if (0..=59).contains(&v) => v,
            _ => return f64::NAN,
        };
        if let Some(sec_str) = t_parts.get(2) {
            let (s_int, s_frac) = match sec_str.split_once('.') {
                Some((a, b)) => (a, Some(b)),
                None => (*sec_str, None),
            };
            second = match s_int.parse::<i64>() {
                Ok(v) if (0..=59).contains(&v) => v,
                _ => return f64::NAN,
            };
            if let Some(frac) = s_frac {
                let mut digits = String::new();
                for ch in frac.chars().take(3) {
                    if !ch.is_ascii_digit() {
                        return f64::NAN;
                    }
                    digits.push(ch);
                }
                while digits.len() < 3 {
                    digits.push('0');
                }
                millis = digits.parse::<i64>().unwrap_or(0);
            }
        }
        if let Some(tz) = tz_part {
            let tz_sign = if tz.starts_with('-') { -1i64 } else { 1i64 };
            let rest_tz = &tz[1..];
            let (th, tm) = match rest_tz.split_once(':') {
                Some((h, m)) => (h, m),
                None if rest_tz.len() == 4 => (&rest_tz[..2], &rest_tz[2..]),
                None => return f64::NAN,
            };
            let (Ok(tz_h), Ok(tz_m)) = (th.parse::<i64>(), tm.parse::<i64>()) else {
                return f64::NAN;
            };
            tz_offset_ms = tz_sign * (tz_h * 3_600_000 + tz_m * 60_000);
        }
    }

    let days = days_from_civil(year, month, day);
    let total = days * MS_PER_DAY + hour * 3_600_000 + minute * 60_000 + second * 1_000 + millis
        - tz_offset_ms;
    time_clip(total as f64)
}

fn alloc_date(rt: &mut Runtime, realm: RealmId, ms: f64) -> ObjectId {
    let proto = rt.realms[realm.0 as usize].date_proto;
    rt.heap
        .alloc_object_with_exotic(Some(proto), ExoticData::Date(time_clip(ms)))
}

fn get_date_ms(rt: &Runtime, this: JsValue) -> Result<(u32, f64), VmError> {
    let Some(obj_id) = this.as_object() else {
        return Err(VmError::TypeError("Date method called on non-Date".into()));
    };
    let ex = rt.heap.objects.get(obj_id.0).exotic;
    if ex == ObjectRecord::NO_EXOTIC {
        return Err(VmError::TypeError("Date method called on non-Date".into()));
    }
    match *rt.heap.exotics.get(ex) {
        ExoticData::Date(ms) => Ok((ex, ms)),
        _ => Err(VmError::TypeError("Date method called on non-Date".into())),
    }
}

fn ctor_date(
    rt: &mut Runtime,
    realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let ms = if args.is_empty() {
        time_clip(rt.hooks.now_millis())
    } else if args.len() == 1 {
        let v = args[0];
        if v.is_string() {
            let s = rt.format_value(v);
            parse_iso_date(&s)
        } else if let Ok((_, dms)) = get_date_ms(rt, v) {
            dms
        } else {
            time_clip(v.to_number_lossy())
        }
    } else {
        make_utc_ms(args)
    };
    Ok(JsValue::from_object(alloc_date(rt, realm, ms)))
}

fn static_now(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(rt.hooks.now_millis().floor()))
}

fn static_utc(
    _rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    Ok(JsValue::from_number(make_utc_ms(args)))
}

fn static_parse(
    rt: &mut Runtime,
    _realm: RealmId,
    _this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let s = args
        .first()
        .map(|&v| rt.format_value(v))
        .unwrap_or_default();
    Ok(JsValue::from_number(parse_iso_date(&s)))
}

fn proto_get_timezone_offset(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (_, ms) = get_date_ms(rt, this)?;
    if ms.is_finite() {
        Ok(JsValue::from_int32(0))
    } else {
        Ok(JsValue::NAN)
    }
}

fn proto_get_time(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (_, ms) = get_date_ms(rt, this)?;
    Ok(JsValue::from_number(ms))
}

fn proto_set_time(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (ex, _) = get_date_ms(rt, this)?;
    let ms = time_clip(
        args.first()
            .map(|v| v.to_number_lossy())
            .unwrap_or(f64::NAN),
    );
    *rt.heap.exotics.get_mut(ex) = ExoticData::Date(ms);
    Ok(JsValue::from_number(ms))
}

fn proto_to_iso_string(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (_, ms) = get_date_ms(rt, this)?;
    let Some(s) = format_iso(ms) else {
        return Err(VmError::RangeError("Invalid time value".into()));
    };
    Ok(rt.alloc_string_value(&s))
}

fn proto_to_json(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (_, ms) = get_date_ms(rt, this)?;
    match format_iso(ms) {
        Some(s) => Ok(rt.alloc_string_value(&s)),
        None => Ok(JsValue::NULL),
    }
}

fn proto_to_string(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (_, ms) = get_date_ms(rt, this)?;
    Ok(rt.alloc_string_value(&format_date_string(ms)))
}

fn proto_to_utc_string(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (_, ms) = get_date_ms(rt, this)?;
    Ok(rt.alloc_string_value(&format_utc_string(ms)))
}

fn proto_to_date_string(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (_, ms) = get_date_ms(rt, this)?;
    Ok(rt.alloc_string_value(&format_date_only_string(ms)))
}

fn proto_to_time_string(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (_, ms) = get_date_ms(rt, this)?;
    Ok(rt.alloc_string_value(&format_time_only_string(ms)))
}

fn part_getter(
    rt: &Runtime,
    this: JsValue,
    f: impl FnOnce(DateParts) -> i64,
) -> Result<JsValue, VmError> {
    let (_, ms) = get_date_ms(rt, this)?;
    match decompose_ms(ms) {
        Some(p) => Ok(JsValue::from_number(f(p) as f64)),
        None => Ok(JsValue::NAN),
    }
}

fn proto_get_year(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _a: &[JsValue],
) -> Result<JsValue, VmError> {
    part_getter(rt, this, |p| p.year)
}
fn proto_get_month(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _a: &[JsValue],
) -> Result<JsValue, VmError> {
    part_getter(rt, this, |p| p.month)
}
fn proto_get_date(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _a: &[JsValue],
) -> Result<JsValue, VmError> {
    part_getter(rt, this, |p| p.day)
}
fn proto_get_day(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _a: &[JsValue],
) -> Result<JsValue, VmError> {
    part_getter(rt, this, |p| p.weekday)
}
fn proto_get_hours(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _a: &[JsValue],
) -> Result<JsValue, VmError> {
    part_getter(rt, this, |p| p.hour)
}
fn proto_get_minutes(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _a: &[JsValue],
) -> Result<JsValue, VmError> {
    part_getter(rt, this, |p| p.minute)
}
fn proto_get_seconds(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _a: &[JsValue],
) -> Result<JsValue, VmError> {
    part_getter(rt, this, |p| p.second)
}
fn proto_get_ms(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    _a: &[JsValue],
) -> Result<JsValue, VmError> {
    part_getter(rt, this, |p| p.ms)
}

fn set_date_ms(rt: &mut Runtime, ex: u32, ms: f64) -> JsValue {
    *rt.heap.exotics.get_mut(ex) = ExoticData::Date(ms);
    JsValue::from_number(ms)
}

fn proto_set_full_year(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (ex, ms) = get_date_ms(rt, this)?;
    let base = decompose_ms(ms)
        .or_else(|| decompose_ms(0.0))
        .ok_or_else(|| VmError::TypeError("Date method called on non-Date".into()))?;
    let year = arg_or(args, 0, f64::NAN);
    let month = arg_or(args, 1, base.month as f64);
    let day = arg_or(args, 2, base.day as f64);
    let new_ms = compose_utc_parts(
        year,
        month,
        day,
        base.hour as f64,
        base.minute as f64,
        base.second as f64,
        base.ms as f64,
    );
    Ok(set_date_ms(rt, ex, new_ms))
}

fn proto_set_month(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (ex, ms) = get_date_ms(rt, this)?;
    let Some(base) = decompose_ms(ms) else {
        return Ok(set_date_ms(rt, ex, f64::NAN));
    };
    let month = arg_or(args, 0, f64::NAN);
    let day = arg_or(args, 1, base.day as f64);
    let new_ms = compose_utc_parts(
        base.year as f64,
        month,
        day,
        base.hour as f64,
        base.minute as f64,
        base.second as f64,
        base.ms as f64,
    );
    Ok(set_date_ms(rt, ex, new_ms))
}

fn proto_set_date(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (ex, ms) = get_date_ms(rt, this)?;
    let Some(base) = decompose_ms(ms) else {
        return Ok(set_date_ms(rt, ex, f64::NAN));
    };
    let day = arg_or(args, 0, f64::NAN);
    let new_ms = compose_utc_parts(
        base.year as f64,
        base.month as f64,
        day,
        base.hour as f64,
        base.minute as f64,
        base.second as f64,
        base.ms as f64,
    );
    Ok(set_date_ms(rt, ex, new_ms))
}

fn proto_set_hours(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (ex, ms) = get_date_ms(rt, this)?;
    let Some(base) = decompose_ms(ms) else {
        return Ok(set_date_ms(rt, ex, f64::NAN));
    };
    let hour = arg_or(args, 0, f64::NAN);
    let minute = arg_or(args, 1, base.minute as f64);
    let second = arg_or(args, 2, base.second as f64);
    let millis = arg_or(args, 3, base.ms as f64);
    let new_ms = compose_utc_parts(
        base.year as f64,
        base.month as f64,
        base.day as f64,
        hour,
        minute,
        second,
        millis,
    );
    Ok(set_date_ms(rt, ex, new_ms))
}

fn proto_set_minutes(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (ex, ms) = get_date_ms(rt, this)?;
    let Some(base) = decompose_ms(ms) else {
        return Ok(set_date_ms(rt, ex, f64::NAN));
    };
    let minute = arg_or(args, 0, f64::NAN);
    let second = arg_or(args, 1, base.second as f64);
    let millis = arg_or(args, 2, base.ms as f64);
    let new_ms = compose_utc_parts(
        base.year as f64,
        base.month as f64,
        base.day as f64,
        base.hour as f64,
        minute,
        second,
        millis,
    );
    Ok(set_date_ms(rt, ex, new_ms))
}

fn proto_set_seconds(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (ex, ms) = get_date_ms(rt, this)?;
    let Some(base) = decompose_ms(ms) else {
        return Ok(set_date_ms(rt, ex, f64::NAN));
    };
    let second = arg_or(args, 0, f64::NAN);
    let millis = arg_or(args, 1, base.ms as f64);
    let new_ms = compose_utc_parts(
        base.year as f64,
        base.month as f64,
        base.day as f64,
        base.hour as f64,
        base.minute as f64,
        second,
        millis,
    );
    Ok(set_date_ms(rt, ex, new_ms))
}

fn proto_set_ms(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (ex, ms) = get_date_ms(rt, this)?;
    let Some(base) = decompose_ms(ms) else {
        return Ok(set_date_ms(rt, ex, f64::NAN));
    };
    let millis = arg_or(args, 0, f64::NAN);
    let new_ms = compose_utc_parts(
        base.year as f64,
        base.month as f64,
        base.day as f64,
        base.hour as f64,
        base.minute as f64,
        base.second as f64,
        millis,
    );
    Ok(set_date_ms(rt, ex, new_ms))
}

fn proto_set_year(
    rt: &mut Runtime,
    _r: RealmId,
    this: JsValue,
    args: &[JsValue],
) -> Result<JsValue, VmError> {
    let (ex, ms) = get_date_ms(rt, this)?;
    let base = decompose_ms(ms)
        .or_else(|| decompose_ms(0.0))
        .ok_or_else(|| VmError::TypeError("Date method called on non-Date".into()))?;
    let raw = args
        .first()
        .map(|v| v.to_number_lossy())
        .unwrap_or(f64::NAN);
    if raw.is_nan() {
        return Ok(set_date_ms(rt, ex, f64::NAN));
    }
    let truncated = raw.trunc();
    let year = if (0.0..=99.0).contains(&truncated) {
        truncated + 1900.0
    } else {
        raw
    };
    let new_ms = compose_utc_parts(
        year,
        base.month as f64,
        base.day as f64,
        base.hour as f64,
        base.minute as f64,
        base.second as f64,
        base.ms as f64,
    );
    Ok(set_date_ms(rt, ex, new_ms))
}
