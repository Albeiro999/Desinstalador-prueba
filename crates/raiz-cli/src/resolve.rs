//! Resolución del argumento «programa» a un programa concreto.

use raiz_core::model::Program;

#[derive(Debug, PartialEq)]
pub enum Resolution {
    /// Índice del programa elegido.
    One(usize),
    /// Varias coincidencias (índices).
    Many(Vec<usize>),
    /// Ninguna: nombres parecidos (índices).
    None(Vec<usize>),
}

/// Máximo de caracteres que se comparan: acota el coste con nombres enormes.
const MAX_CMP_CHARS: usize = 40;

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().take(MAX_CMP_CHARS).collect();
    let b: Vec<char> = b.chars().take(MAX_CMP_CHARS).collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur: Vec<usize> = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Los nombres más parecidos a `query` (hasta `n`).
pub fn suggestions(programs: &[Program], query: &str, n: usize) -> Vec<usize> {
    let q = query.to_lowercase();
    let mut scored: Vec<(usize, usize)> = programs
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let name = p.name.to_lowercase();
            let mut best = levenshtein(&q, &name);
            for w in name.split_whitespace().take(8) {
                best = best.min(levenshtein(&q, w));
            }
            // Un prefijo común cuenta como muy parecido.
            if name.starts_with(&q) || q.starts_with(&name) {
                best = 0;
            }
            (best, i)
        })
        .collect();
    scored.sort_unstable();
    scored.into_iter().take(n).map(|(_, i)| i).collect()
}

/// `id` exacto primero; si no, subcadena del nombre sin distinguir mayúsculas.
/// Si hay una coincidencia exacta de nombre entre varias subcadenas, gana esa.
pub fn resolve(programs: &[Program], query: &str) -> Resolution {
    if let Some(i) = programs.iter().position(|p| p.id == query) {
        return Resolution::One(i);
    }
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Resolution::None(suggestions(programs, query, 5));
    }
    let hits: Vec<usize> =
        programs.iter().enumerate().filter(|(_, p)| p.name.to_lowercase().contains(&q)).map(|(i, _)| i).collect();
    match hits.len() {
        0 => Resolution::None(suggestions(programs, query, 5)),
        1 => Resolution::One(hits[0]),
        _ => {
            let exact: Vec<usize> = hits.iter().copied().filter(|&i| programs[i].name.to_lowercase() == q).collect();
            if exact.len() == 1 { Resolution::One(exact[0]) } else { Resolution::Many(hits) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use raiz_core::engine::Engine;

    fn demo() -> Vec<Program> {
        Engine::demo().programs()
    }

    #[test]
    fn by_substring() {
        let progs = demo();
        let Resolution::One(i) = resolve(&progs, "FIREFOX") else { panic!("esperaba una coincidencia") };
        assert!(progs[i].name.to_lowercase().contains("firefox"));
    }

    #[test]
    fn by_exact_id() {
        let progs = demo();
        let id = progs[2].id.clone();
        assert_eq!(resolve(&progs, &id), Resolution::One(2));
    }

    #[test]
    fn none_gives_suggestions() {
        let progs = demo();
        let Resolution::None(s) = resolve(&progs, "firefax") else { panic!("esperaba ninguna") };
        assert!(!s.is_empty());
        assert!(progs[s[0]].name.to_lowercase().contains("firefox"));
    }

    #[test]
    fn ambiguous() {
        let progs = demo();
        // Una sola letra común coincide con muchos.
        assert!(matches!(resolve(&progs, "e"), Resolution::Many(v) if v.len() > 1));
    }

    #[test]
    fn levenshtein_basic() {
        assert_eq!(levenshtein("kitten", "sitting"), 3);
        assert_eq!(levenshtein("", "abc"), 3);
        assert_eq!(levenshtein("", ""), 0);
        assert_eq!(levenshtein("测试", "测试程序"), 2);
    }

    fn prog_named(name: &str) -> Program {
        thread_local!(static BASE: Program = Engine::demo().programs().remove(0));
        let mut p = BASE.with(Clone::clone);
        p.id = format!("test:{name}");
        p.name = name.to_string();
        p
    }

    #[test]
    fn odd_names_never_panic() {
        let long = "ñ".repeat(200_000);
        let progs = vec![prog_named(""), prog_named("   "), prog_named("Configuración 测试程序 🎮"), prog_named(&long)];
        for q in ["", " ", "\t", "测试", "🎮", "İ", "configuración", &long, "zzz"] {
            let _ = resolve(&progs, q);
            let _ = suggestions(&progs, q, 5);
            let _ = suggestions(&progs, q, 0);
        }
        assert_eq!(resolve(&progs, "测试"), Resolution::One(2));
        assert!(matches!(resolve(&progs, ""), Resolution::None(_)));
    }

    #[test]
    fn thousands_of_programs_is_fast() {
        let progs: Vec<Program> = (0..3000).map(|i| prog_named(&format!("Programa número {i} editor"))).collect();
        let t = std::time::Instant::now();
        let s = suggestions(&progs, "programa numero 77", 5);
        assert_eq!(s.len(), 5);
        assert!(t.elapsed() < std::time::Duration::from_secs(5));
    }
}
