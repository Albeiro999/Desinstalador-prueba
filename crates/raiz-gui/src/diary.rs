//! Lo que va haciendo Raíz, para el registro. Si algo sale mal en el equipo de alguien es lo único
//! que hay para saber qué pasó, y con la hora de cada línea se ve también cuánto tardó.

use raiz_core::cleanup::CleanOutcome;
use raiz_core::quarantine::{Record, RestoreReport};

use crate::crash::log;
use crate::i18n::{Lang, fmt_size, personal_things};
use crate::worker::{BatchMsg, BatchStatus, QOp, WizMsg, WizNote};

/// Cuántos fallos se cuentan uno a uno.
const FEW: usize = 5;

/// `who`: el programa que se está quitando.
pub fn wizard(who: &str, m: &WizMsg) {
    if let Some(what) = wizard_line(m) {
        log(&format!("{who}: {what}"));
    }
}

/// `who`: cómo se llama el programa que hace ese número.
pub fn batch(m: &BatchMsg, who: impl Fn(usize) -> Option<String>) {
    match m {
        BatchMsg::RestorePoint => log("Varios programas: creando un punto de restauración."),
        BatchMsg::RestorePointFailed(e) => log(&format!("Varios programas: sin punto de restauración: {e}.")),
        BatchMsg::Item(i, s) => {
            if let (Some(who), Some(what)) = (who(*i), status_line(s)) {
                log(&format!("{who}: {what}"));
            }
        }
        BatchMsg::Finished => log("Varios programas: terminado."),
        BatchMsg::Rest(i, res) => {
            if let Some(who) = who(*i) {
                log(&format!("{who}: de lo que se había quedado, {}", removed(res)));
            }
        }
        BatchMsg::RestDone => {}
    }
}

pub fn quarantine(op: &QOp) {
    match op {
        QOp::Restored { name, result, .. } => log(&format!("{name}: {}", restored(result))),
        QOp::Deleted { name, result, .. } => log(&format!("{name}: {}", emptied(result))),
        QOp::AllDeleted(result) => log(&format!("Historial: {}", emptied(result))),
    }
}

/// Lo que hizo la página de limpieza con las sobras de otros programas.
pub fn orphans(res: &Result<Record, String>) {
    log(&format!("Limpieza: {}", removed(res)));
}

pub fn junk(res: &Result<CleanOutcome, String>) {
    log(&match res {
        Ok(o) => format!("Limpieza: {} archivos temporales borrados ({}); {} en uso o sin permiso.", o.removed, size(o.freed), o.skipped),
        Err(e) => format!("Limpieza: no se pudo borrar lo temporal: {e}."),
    });
}

pub fn startup(name: &str, on: bool, res: &Result<(), String>) {
    let what = if on { "encender" } else { "apagar" };
    log(&match res {
        Ok(()) => format!("Arranque: {what} {name}."),
        Err(e) => format!("Arranque: no se pudo {what} {name}: {e}."),
    });
}

fn wizard_line(m: &WizMsg) -> Option<String> {
    Some(match m {
        WizMsg::RestorePoint => "creando un punto de restauración.".into(),
        WizMsg::RestorePointFailed(e) => format!("sin punto de restauración: {e}."),
        WizMsg::Uninstalling => "en marcha su desinstalador.".into(),
        WizMsg::NeedsAdmin { .. } => "su desinstalador pide permisos de administrador.".into(),
        WizMsg::Note(WizNote::NoUninstaller) => "no tiene desinstalador.".into(),
        WizMsg::Note(WizNote::UninstallFailed(e)) => format!("su desinstalador ha fallado: {e}."),
        WizMsg::Note(WizNote::ScanFailed(e)) => format!("ha fallado la búsqueda de restos: {e}."),
        WizMsg::Scanning => "buscando sus restos.".into(),
        WizMsg::Report(r) => {
            let still = if r.still_installed { ", y sigue instalado" } else { "" };
            format!("{} restos en {:.1} s, {} que se dejan{still}.", r.items.len(), r.duration_ms as f64 / 1000.0, r.excluded.len())
        }
        WizMsg::Executed(res) => removed(res),
        WizMsg::Restored(res) => restored(res),
        WizMsg::Emptied(res) => emptied(res),
        WizMsg::Prepared { .. } | WizMsg::Blockers { .. } | WizMsg::Stage(_) | WizMsg::Found { .. } | WizMsg::WindowNotFound => return None,
    })
}

fn status_line(s: &BatchStatus) -> Option<String> {
    Some(match s {
        BatchStatus::Pending => return None,
        BatchStatus::Uninstalling => "en marcha su desinstalador.".into(),
        BatchStatus::Launcher(l) => format!("se le pide a {l}."),
        BatchStatus::Scanning => "buscando sus restos.".into(),
        BatchStatus::Removing => "quitando sus restos.".into(),
        BatchStatus::Done { count, later, failed, bytes, rest, .. } => format!("ya no está; se quedan {}; {}", rest.len(), gone(*count, *later, *bytes, &failed.iter().map(|(p, e)| (p.as_str(), e.as_str())).collect::<Vec<_>>())),
        BatchStatus::StillInstalled => "sigue instalado.".into(),
        BatchStatus::NoUninstaller => "no tiene desinstalador.".into(),
        BatchStatus::NeedsAdmin => "su desinstalador pide permisos de administrador.".into(),
        BatchStatus::Yours(k) => format!("no se toca: con él se irían cosas del usuario ({}).", personal_things(Lang::Es, *k)),
        BatchStatus::Error(e) => format!("ha fallado: {e}."),
        BatchStatus::Skipped => "se lo ha saltado.".into(),
        BatchStatus::Cancelled => "no se ha llegado a hacer.".into(),
    })
}

fn removed(res: &Result<Record, String>) -> String {
    let rec = match res {
        Ok(rec) => rec,
        Err(e) => return format!("no se pudo quitar lo que dejó: {e}."),
    };
    let failed = rec.failed();
    gone(rec.items.len() - failed.len(), rec.at_restart(), rec.bytes, &failed)
}

fn gone(count: usize, later: usize, bytes: u64, failed: &[(&str, &str)]) -> String {
    let mut out = format!("{count} restos quitados ({})", size(bytes));
    if later > 0 {
        out += &format!(", {later} al reiniciar");
    }
    out + &failures(failed)
}

fn restored(res: &Result<RestoreReport, String>) -> String {
    match res {
        Ok(r) => format!("{} cosas devueltas{}", r.restored, failures(&r.failed.iter().map(|(p, e)| (p.as_str(), e.as_str())).collect::<Vec<_>>())),
        Err(e) => format!("no se pudo devolver: {e}."),
    }
}

fn emptied(res: &Result<u64, String>) -> String {
    match res {
        Ok(b) => format!("borrado lo guardado ({}).", size(*b)),
        Err(e) => format!("no se pudo borrar lo guardado: {e}."),
    }
}

fn failures(list: &[(&str, &str)]) -> String {
    if list.is_empty() {
        return ".".into();
    }
    let mut out = format!("; {} que no:", list.len());
    for (place, why) in list.iter().take(FEW) {
        out += &format!("\n    {place}: {why}");
    }
    if list.len() > FEW {
        out += &format!("\n    y {} más", list.len() - FEW);
    }
    out
}

fn size(bytes: u64) -> String {
    fmt_size(Lang::Es, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use raiz_core::model::{LeftoverKind, ScanReport};
    use raiz_core::quarantine::{ItemStatus, RecordItem};

    fn item(location: &str, status: ItemStatus) -> RecordItem {
        RecordItem { kind: LeftoverKind::File, location: location.into(), size: 1, status }
    }

    #[test]
    fn cuenta_lo_que_no_se_pudo_quitar() {
        let mut items = vec![item(r"C:\a", ItemStatus::Done), item(r"C:\b", ItemStatus::PendingReboot)];
        let rec = |items: &[RecordItem]| Ok(Record { items: items.to_vec(), bytes: 3 << 20, ..Record::default() });
        assert_eq!(removed(&rec(&items)), "2 restos quitados (3,0 MB), 1 al reiniciar.");
        items.extend((0..7).map(|n| item(&format!(r"C:\c{n}"), ItemStatus::Failed("acceso denegado".into()))));
        let text = removed(&rec(&items));
        assert!(text.starts_with("2 restos quitados (3,0 MB), 1 al reiniciar; 7 que no:\n    C:\\c0: acceso denegado\n"), "{text}");
        assert!(text.ends_with("C:\\c4: acceso denegado\n    y 2 más"), "{text}");
        assert_eq!(removed(&Err("disco lleno".into())), "no se pudo quitar lo que dejó: disco lleno.");
    }

    /// Los pasos que se ven en pantalla quedan apuntados; los que pasan volando, no.
    #[test]
    fn los_pasos_de_un_programa() {
        let report = ScanReport { still_installed: true, duration_ms: 1500, ..ScanReport::default() };
        assert_eq!(wizard_line(&WizMsg::Report(Box::new(report))).unwrap(), "0 restos en 1.5 s, 0 que se dejan, y sigue instalado.");
        assert_eq!(wizard_line(&WizMsg::RestorePointFailed("no hay sitio".into())).unwrap(), "sin punto de restauración: no hay sitio.");
        assert_eq!(wizard_line(&WizMsg::Found { kind: LeftoverKind::File, location: r"C:\a".into() }), None);
        assert_eq!(status_line(&BatchStatus::Launcher("Steam".into())).unwrap(), "se le pide a Steam.");
        assert_eq!(status_line(&BatchStatus::Pending), None);
        let done = BatchStatus::Done { count: 3, later: 1, failed: vec![(r"C:\a".into(), "acceso denegado".into())], bytes: 0, mine: 0, freed: 0, rest: Vec::new(), stays: raiz_core::model::Stays::Nothing, records: Vec::new() };
        assert_eq!(status_line(&done).unwrap(), "ya no está; se quedan 0; 3 restos quitados (0 B), 1 al reiniciar; 1 que no:\n    C:\\a: acceso denegado");
    }
}
