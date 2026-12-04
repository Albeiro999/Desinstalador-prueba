//! Formato de tamaños y fechas relativas, en español.

use chrono::{DateTime, Utc};

/// Tamaño legible: «1.2 GB», «340 KB», «12 B».
pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if v >= 100.0 { format!("{:.0} {}", v, UNITS[i]) } else { format!("{:.1} {}", v, UNITS[i]) }
}

fn plural(n: i64, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

/// Fecha relativa a `now`: «hace 3 meses», «nunca».
pub fn relative_time(t: Option<DateTime<Utc>>, now: DateTime<Utc>) -> String {
    let Some(t) = t else { return "nunca".into() };
    let secs = (now - t).num_seconds();
    if secs < 60 {
        return "ahora mismo".into();
    }
    let mins = secs / 60;
    if mins < 60 {
        return format!("hace {}", plural(mins, "minuto", "minutos"));
    }
    let hours = mins / 60;
    if hours < 24 {
        return format!("hace {}", plural(hours, "hora", "horas"));
    }
    let days = hours / 24;
    if days < 30 {
        return format!("hace {}", plural(days, "día", "días"));
    }
    let months = days / 30;
    if months < 12 {
        return format!("hace {}", plural(months, "mes", "meses"));
    }
    let years = days / 365;
    format!("hace {}", plural(years.max(1), "año", "años"))
}

/// Recorta a `max` caracteres añadiendo «…».
pub fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// Rellena a la derecha hasta `width` columnas (por caracteres).
pub fn pad(s: &str, width: usize) -> String {
    let n = s.chars().count();
    if n >= width { s.to_string() } else { format!("{s}{}", " ".repeat(width - n)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn sizes() {
        assert_eq!(human_size(0), "0 B");
        assert_eq!(human_size(1023), "1023 B");
        assert_eq!(human_size(1024), "1.0 KB");
        assert_eq!(human_size(1_288_490_189), "1.2 GB");
        assert_eq!(human_size(350 * 1024 * 1024), "350 MB");
    }

    #[test]
    fn relative() {
        let now = Utc::now();
        assert_eq!(relative_time(None, now), "nunca");
        assert_eq!(relative_time(Some(now - Duration::seconds(5)), now), "ahora mismo");
        assert_eq!(relative_time(Some(now - Duration::minutes(1)), now), "hace 1 minuto");
        assert_eq!(relative_time(Some(now - Duration::hours(5)), now), "hace 5 horas");
        assert_eq!(relative_time(Some(now - Duration::days(3)), now), "hace 3 días");
        assert_eq!(relative_time(Some(now - Duration::days(95)), now), "hace 3 meses");
        assert_eq!(relative_time(Some(now - Duration::days(400)), now), "hace 1 año");
        assert_eq!(relative_time(Some(now - Duration::days(800)), now), "hace 2 años");
    }

    #[test]
    fn text_helpers() {
        assert_eq!(truncate("abcdef", 4), "abc…");
        assert_eq!(truncate("abc", 4), "abc");
        assert_eq!(pad("ñu", 4), "ñu  ");
    }
}
