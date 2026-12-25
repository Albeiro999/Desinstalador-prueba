//! Aviso de versión nueva: pregunta a GitHub cuál es la última publicada. Solo avisa: no
//! descarga ni ejecuta nada, y no manda ningún dato del equipo.

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use crate::platform::Platform;

pub const REPO: &str = "Albeiro999/Desinstalador-prueba";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Página del proyecto.
pub fn repo_url() -> String {
    format!("https://github.com/{REPO}")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// Sin la «v»: `1.1.0`.
    pub version: String,
    pub url: String,
}

/// La última versión publicada, si es más nueva que esta.
pub fn check(p: &Platform) -> Result<Option<Release>> {
    let bytes = p.sys.https_get("api.github.com", &format!("/repos/{REPO}/releases/latest"), 256 << 10).context("no se pudo consultar la última versión")?;
    parse_release(&bytes, VERSION)
}

#[derive(Deserialize)]
struct Latest {
    tag_name: Option<String>,
    html_url: Option<String>,
    draft: Option<bool>,
    prerelease: Option<bool>,
}

/// Números de una versión como `v1.2.3`. Todo lo que no sea números separados por puntos
/// (`1.2.3-beta`, `nightly`) no es una versión.
fn numbers(tag: &str) -> Option<Vec<u64>> {
    let t = tag.trim();
    let t = t.strip_prefix(['v', 'V']).unwrap_or(t);
    if t.len() > 64 {
        return None;
    }
    let mut n: Vec<u64> = t.split('.').map(|s| if s.bytes().all(|b| b.is_ascii_digit()) { s.parse().ok() } else { None }).collect::<Option<_>>()?;
    // `1.0` y `1.0.0` son lo mismo.
    while n.len() > 1 && n.last() == Some(&0) {
        n.pop();
    }
    Some(n)
}

/// Lo que dice GitHub como `latest`: solo cuenta una versión publicada y más nueva que `current`.
/// Una respuesta que no es lo que se espera es un error; una etiqueta rara, ningún aviso.
pub fn parse_release(body: &[u8], current: &str) -> Result<Option<Release>> {
    let Ok(r) = serde_json::from_slice::<Latest>(body) else { bail!("GitHub respondió algo que no se entiende") };
    let Some(tag) = r.tag_name else { bail!("GitHub no dio ninguna versión") };
    if r.draft.unwrap_or(false) || r.prerelease.unwrap_or(false) {
        return Ok(None);
    }
    let (Some(new), Some(old)) = (numbers(&tag), numbers(current)) else { return Ok(None) };
    if new <= old {
        return Ok(None);
    }
    let prefix = format!("https://github.com/{REPO}/");
    let url = match r.html_url {
        Some(u) if u.starts_with(&prefix) && !u.chars().any(|c| c.is_whitespace() || c.is_control()) => u,
        _ => format!("{}/releases", repo_url()),
    };
    Ok(Some(Release { version: tag.trim().trim_start_matches(['v', 'V']).to_string(), url }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Engine;

    fn reply(tag: &str, extra: &str) -> Vec<u8> {
        format!(r#"{{"tag_name":{tag:?},"html_url":"https://github.com/{REPO}/releases/tag/{tag}"{extra}}}"#).into_bytes()
    }

    fn new_in(body: &[u8], current: &str) -> Option<String> {
        parse_release(body, current).unwrap().map(|r| r.version)
    }

    #[test]
    fn compara_por_numeros_y_no_por_texto() {
        assert_eq!(new_in(&reply("v1.10.0", ""), "1.9.0").as_deref(), Some("1.10.0"));
        assert_eq!(new_in(&reply("v1.9.0", ""), "1.10.0"), None);
        assert_eq!(new_in(&reply("v1.0.0", ""), "1.0.0"), None);
        assert_eq!(new_in(&reply("1.0", ""), "v1.0.0"), None);
        assert_eq!(new_in(&reply("v1.0.1", ""), "1.0"), Some("1.0.1".into()));
        assert_eq!(new_in(&reply("2", ""), "1.99.99").as_deref(), Some("2"));
        assert_eq!(new_in(&reply("V2.0.0", ""), "1.2.3").as_deref(), Some("2.0.0"));
    }

    #[test]
    fn etiquetas_raras_no_avisan_ni_fallan() {
        for tag in ["", "v", "nightly", "v1.2.3-beta", "1..2", "v1.2.x", "1.2.3+build", " ", "v-1.0", "99999999999999999999999.0", "𝟙.0", &"9.".repeat(100)] {
            assert_eq!(new_in(&reply(tag, ""), "1.0.0"), None, "{tag}");
        }
        // Que la versión de este programa fuera rara tampoco avisa.
        assert_eq!(new_in(&reply("v9.0.0", ""), "1.0-dev"), None);
    }

    #[test]
    fn borradores_y_pruebas_no_cuentan() {
        assert_eq!(new_in(&reply("v9.0.0", r#","draft":true"#), "1.0.0"), None);
        assert_eq!(new_in(&reply("v9.0.0", r#","prerelease":true"#), "1.0.0"), None);
        assert_eq!(new_in(&reply("v9.0.0", r#","draft":null,"prerelease":false"#), "1.0.0").as_deref(), Some("9.0.0"));
    }

    #[test]
    fn respuestas_que_no_son_una_version_son_error() {
        for body in [&b""[..], b"<html>502 Bad Gateway</html>", b"\xff\xfe", b"[]", b"null", br#"{"message":"Not Found"}"#, br#"{"tag_name":5}"#, br#"{"tag_name":"v2"#] {
            assert!(parse_release(body, "1.0.0").is_err(), "{}", String::from_utf8_lossy(body));
        }
    }

    #[test]
    fn solo_se_enseñan_direcciones_del_proyecto() {
        let pagina = format!("{}/releases", repo_url());
        for url in [
            "https://evil.example/Albeiro999/Desinstalador-prueba/releases/tag/v2",
            "http://github.com/Albeiro999/Desinstalador-prueba/releases",
            "https://github.com/otro/repo/releases/tag/v2",
            "https://github.com/Albeiro999/Desinstalador-prueba.evil/x",
            "https://github.com.evil.example/Albeiro999/Desinstalador-prueba/x",
            "javascript:alert(1)",
            "https://github.com/Albeiro999/Desinstalador-prueba/ x",
            "",
        ] {
            let body = serde_json::json!({ "tag_name": "v2.0.0", "html_url": url }).to_string();
            assert_eq!(parse_release(body.as_bytes(), "1.0.0").unwrap().unwrap().url, pagina, "{url}");
        }
        let r = parse_release(&reply("v2.0.0", ""), "1.0.0").unwrap().unwrap();
        assert_eq!(r.url, format!("https://github.com/{REPO}/releases/tag/v2.0.0"));
        let sin = parse_release(br#"{"tag_name":"v2.0.0"}"#, "1.0.0").unwrap().unwrap();
        assert_eq!(sin.url, pagina);
    }

    #[test]
    fn sin_red_es_un_error_con_texto() {
        let e = Engine::demo();
        let err = check(&e.p).unwrap_err();
        assert!(format!("{err:#}").contains("última versión"));
        // En la demo nunca se pregunta.
        assert_eq!(e.check_update().unwrap(), None);
    }
}
