//! Utilidades para rutas de Windows que funcionan igual en cualquier sistema
//! (las rutas se manejan como texto, así el motor se puede probar en Linux).

/// Normaliza una ruta para compararla: quita comillas y espacios, el prefijo `\\?\`,
/// convierte `/` en `\`, junta barras repetidas, quita la barra final (salvo en `c:\`)
/// y pasa a minúsculas.
pub fn norm(p: &str) -> String {
    clean(p).to_lowercase()
}

/// Igual que [`norm`] pero conserva mayúsculas y minúsculas (para mostrar o para usar).
pub fn clean(p: &str) -> String {
    let mut s = p.trim().trim_matches('"').trim();
    for prefix in ["\\\\?\\", "\\??\\", "//?/"] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest;
        }
    }
    let replaced = s.replace('/', "\\");
    let unc = replaced.starts_with("\\\\");
    let mut out = String::with_capacity(replaced.len());
    let mut prev_slash = false;
    for c in replaced.chars() {
        if c == '\\' {
            if prev_slash {
                continue;
            }
            prev_slash = true;
        } else {
            prev_slash = false;
        }
        out.push(c);
    }
    if unc {
        out.insert(0, '\\');
    }
    let mut out = resolve_segments(&out);
    while out.ends_with('\\') && !is_drive_root(&out) && out.len() > 2 {
        out.pop();
    }
    // "c:" a secas significa la raíz de la unidad.
    if out.len() == 2 && out.as_bytes()[1] == b':' {
        out.push('\\');
    }
    out
}

/// Resuelve `.` y `..` y quita los puntos y espacios finales de cada nombre, como hace
/// Windows (`C:\Windows.` es `C:\Windows`; `C:\A\..\Windows` también). Nunca sube por
/// encima de la unidad o del recurso compartido.
fn resolve_segments(s: &str) -> String {
    let parts: Vec<&str> = s.split('\\').collect();
    // Piezas fijas: «C:», «\\servidor\recurso» o la barra inicial.
    let fixed = if s.starts_with("\\\\") {
        4.min(parts.len())
    } else if parts.first().is_some_and(|p| p.len() == 2 && p.as_bytes()[1] == b':') || s.starts_with('\\') {
        1
    } else {
        0
    };
    let trailing = s.ends_with('\\') && parts.len() > fixed + 1;
    let mut out: Vec<String> = parts[..fixed].iter().map(|p| p.to_string()).collect();
    let mut depth = 0usize;
    for seg in &parts[fixed..] {
        match *seg {
            "" | "." => {}
            ".." => {
                if depth > 0 {
                    out.pop();
                    depth -= 1;
                }
            }
            other => {
                let t = other.trim_end_matches(['.', ' ']);
                if !t.is_empty() {
                    out.push(t.to_string());
                    depth += 1;
                }
            }
        }
    }
    let mut r = out.join("\\");
    if (fixed == 1 && out.len() == 1) || trailing {
        r.push('\\');
    }
    r
}

/// ¿Algún nombre parece corto de MS-DOS (`PROGRA~1`)? Solo se puede saber a qué apunta
/// preguntando al sistema de archivos.
pub fn has_short_name(p: &str) -> bool {
    p.split('\\').any(|seg| seg.as_bytes().windows(2).any(|w| w[0] == b'~' && w[1].is_ascii_digit()))
}

fn is_drive_root(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\'
}

/// ¿Es la raíz de una unidad (`C:\`)?
pub fn is_root(p: &str) -> bool {
    is_drive_root(&clean(p))
}

/// Compara dos rutas sin distinguir mayúsculas.
pub fn eq(a: &str, b: &str) -> bool {
    norm(a) == norm(b)
}

/// ¿`child` es `parent` o está dentro de `parent`?
pub fn is_within(child: &str, parent: &str) -> bool {
    within_norm(&norm(child), &norm(parent))
}

/// ¿`child` está dentro de `parent` (sin ser la misma)?
pub fn is_strictly_within(child: &str, parent: &str) -> bool {
    let (c, p) = (norm(child), norm(parent));
    c != p && within_norm(&c, &p)
}

/// Versión de [`is_within`] para rutas ya normalizadas.
pub fn within_norm(child: &str, parent: &str) -> bool {
    if parent.is_empty() {
        return false;
    }
    if child == parent {
        return true;
    }
    if !child.starts_with(parent) {
        return false;
    }
    parent.ends_with('\\') || child.as_bytes().get(parent.len()) == Some(&b'\\')
}

/// Carpeta que contiene a `p`. `None` para la raíz.
pub fn parent(p: &str) -> Option<String> {
    let c = clean(p);
    if is_drive_root(&c) {
        return None;
    }
    let idx = c.rfind('\\')?;
    let parent = &c[..idx];
    if parent.is_empty() || parent == "\\" {
        return None;
    }
    Some(clean(parent))
}

/// Último componente de la ruta.
pub fn file_name(p: &str) -> String {
    let c = clean(p);
    if is_drive_root(&c) {
        return c;
    }
    match c.rfind('\\') {
        Some(i) => c[i + 1..].to_string(),
        None => c,
    }
}

/// Une una carpeta y un nombre.
pub fn join(base: &str, name: &str) -> String {
    let b = clean(base);
    let n = name.trim_start_matches(['\\', '/']);
    if b.ends_with('\\') {
        format!("{b}{n}")
    } else {
        format!("{b}\\{n}")
    }
}

/// Número de componentes tras la unidad: `C:\` = 0, `C:\A` = 1, `C:\A\B` = 2.
pub fn depth(p: &str) -> usize {
    let c = clean(p);
    let rest = if c.len() >= 3 && c.as_bytes()[1] == b':' { &c[3..] } else { c.trim_start_matches('\\') };
    rest.split('\\').filter(|s| !s.is_empty()).count()
}

/// Extensión en minúsculas, sin el punto.
pub fn extension(p: &str) -> Option<String> {
    let name = file_name(p);
    let idx = name.rfind('.')?;
    if idx == 0 {
        return None;
    }
    Some(name[idx + 1..].to_lowercase())
}

/// Prepara texto libre (dato del registro, comando) para buscar rutas dentro:
/// minúsculas y `/` → `\`.
pub fn norm_text(text: &str) -> String {
    text.to_lowercase().replace('/', "\\")
}

/// ¿El texto (ya pasado por [`norm_text`]) menciona la carpeta `dir_norm` (ya normalizada)
/// como ruta? Exige un límite tras la coincidencia, para que `c:\x\foo` no coincida
/// con `c:\x\foobar` ni con `c:\x\foo.bak`.
pub fn text_references(text_norm: &str, dir_norm: &str) -> bool {
    if dir_norm.len() < 4 {
        return false;
    }
    let mut start = 0;
    while let Some(pos) = text_norm[start..].find(dir_norm) {
        let at = start + pos;
        let end = at + dir_norm.len();
        let before_ok = at == 0 || {
            let b = text_norm[..at].chars().next_back().unwrap_or(' ');
            !b.is_alphanumeric()
        };
        let after_ok = match text_norm[end..].chars().next() {
            None => true,
            Some(c) => matches!(c, '\\' | '"' | '\'' | ',' | ';' | ' ' | ')' | '|' | '\0' | '\t'),
        };
        if before_ok && after_ok {
            return true;
        }
        start = at + 1;
        while !text_norm.is_char_boundary(start) {
            start += 1;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_dots() {
        assert_eq!(clean(r"C:\Program Files\Foo\..\..\Windows"), r"C:\Windows");
        assert_eq!(clean(r"C:\Windows.\System32. "), r"C:\Windows\System32");
        assert_eq!(clean(r"C:\..\..\Windows"), r"C:\Windows");
        assert_eq!(clean(r"C:\a\.\b\"), r"C:\a\b");
        assert_eq!(clean(r"C:\a\.."), r"C:\");
        assert_eq!(clean(r"\\srv\share\..\..\x"), r"\\srv\share\x");
        assert_eq!(clean(r"..\x"), "x");
        assert!(has_short_name(r"C:\PROGRA~1\COMMON~1"));
        assert!(!has_short_name(r"C:\Program Files\a~b"));
    }

    #[test]
    fn normalizes() {
        assert_eq!(norm(r#""C:/Program Files//Foo\""#), r"c:\program files\foo");
        assert_eq!(norm(r"\\?\C:\Foo\"), r"c:\foo");
        assert_eq!(norm(r"C:\"), r"c:\");
        assert_eq!(norm(r"C:"), r"c:\");
        assert_eq!(clean(r"\\server\share\x\"), r"\\server\share\x");
    }

    #[test]
    fn within() {
        assert!(is_within(r"C:\Program Files\Foo\bin\a.exe", r"c:\program files\foo"));
        assert!(is_within(r"C:\Program Files\Foo", r"c:\program files\foo\"));
        assert!(!is_within(r"C:\Program Files\FooBar", r"c:\program files\foo"));
        assert!(is_within(r"C:\anything", r"C:\"));
        assert!(!is_strictly_within(r"C:\Foo", r"c:\foo"));
        assert!(is_strictly_within(r"C:\Foo\x", r"c:\foo"));
    }

    #[test]
    fn parents_and_names() {
        assert_eq!(parent(r"C:\A\B").as_deref(), Some(r"C:\A"));
        assert_eq!(parent(r"C:\A").as_deref(), Some(r"C:\"));
        assert_eq!(parent(r"C:\"), None);
        assert_eq!(file_name(r"C:\A\b.exe"), "b.exe");
        assert_eq!(join(r"C:\A\", "b"), r"C:\A\b");
        assert_eq!(join(r"C:\", "b"), r"C:\b");
        assert_eq!(depth(r"C:\"), 0);
        assert_eq!(depth(r"C:\A\B"), 2);
        assert_eq!(extension(r"C:\A\B.LNK").as_deref(), Some("lnk"));
    }

    #[test]
    fn references() {
        let dir = norm(r"C:\Program Files\Foo");
        assert!(text_references(&norm_text(r#""C:\Program Files\Foo\foo.exe" --x"#), &dir));
        assert!(text_references(&norm_text(r"C:\Program Files\Foo\foo.dll,0"), &dir));
        assert!(text_references(&norm_text(r"C:\Program Files\Foo"), &dir));
        assert!(text_references(&norm_text(r"\??\C:\Program Files\Foo\drv.sys"), &dir));
        assert!(!text_references(&norm_text(r"C:\Program Files\FooBar\x.exe"), &dir));
        assert!(!text_references(&norm_text(r"C:\Program Files\Foo.bak"), &dir));
        assert!(text_references(&norm_text(r"C:/Program Files/Foo/x.exe"), &dir));
    }
}
