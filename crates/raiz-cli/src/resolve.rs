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

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i];
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur.push((prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost));
        }
        prev = cur;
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
            for w in name.split_whitespace() {
                best = best.min(levenshtein(&q, w));
            }
            // Un prefijo común cuenta como muy parecido.
            if name.starts_with(&q) || q.starts_with(&name) {
                best = 0;
            }
            (best, i)
        })
        .collect();
    scored.sort();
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
    }
}
