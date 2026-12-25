//! Texto en columnas.

/// Recorta a `max` caracteres añadiendo «…».
pub fn truncate(s: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    if s.chars().nth(max).is_none() {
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

    #[test]
    fn text_helpers() {
        assert_eq!(truncate("abcdef", 4), "abc…");
        assert_eq!(truncate("abc", 4), "abc");
        assert_eq!(pad("ñu", 4), "ñu  ");
    }

    #[test]
    fn truncate_every_length_is_char_safe() {
        let s = "Configuración 测试程序 🎮";
        let total = s.chars().count();
        for max in 0..40 {
            let r = truncate(s, max);
            assert!(r.chars().count() <= max.max(if total <= max { total } else { 0 }), "max={max} -> {r}");
            if max >= total {
                assert_eq!(r, s);
            } else if max > 0 {
                assert!(r.ends_with('…'));
            }
        }
        assert_eq!(truncate("", 0), "");
        assert_eq!(truncate("🎮🎮🎮", 2), "🎮…");
    }

    #[test]
    fn pad_handles_wide_and_zero() {
        assert_eq!(pad("测试", 0), "测试");
        assert_eq!(pad("", 3), "   ");
        assert_eq!(pad("🎮", 3).chars().count(), 3);
    }
}
