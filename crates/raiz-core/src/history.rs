//! Historial: qué se quitó, cuándo y cuánto espacio liberó. Sobrevive a vaciar la cuarentena.

use std::io;
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::platform::Platform;
use crate::{quarantine, winpath};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventKind {
    /// Desinstalado con su desinstalador.
    Uninstall,
    /// Quitado sin su desinstalador.
    Forced,
    /// Sobras de programas que ya no estaban.
    Orphans,
    /// Archivos temporales.
    Junk,
}

/// Qué fue de los restos que quitó Raíz.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fate {
    /// Guardados por si acaso: aún ocupan sitio y se pueden devolver.
    Kept,
    /// Borrados del todo.
    #[default]
    Freed,
    /// Devueltos a su sitio.
    Restored,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HistoryEvent {
    pub id: String,
    pub when: DateTime<Utc>,
    pub kind: EventKind,
    pub name: String,
    #[serde(default)]
    pub version: Option<String>,
    /// Restos que quitó Raíz.
    #[serde(default)]
    pub items: usize,
    /// Bytes que liberó el desinstalador del programa.
    #[serde(default)]
    pub uninstaller_bytes: u64,
    /// Bytes de lo que quitó Raíz.
    #[serde(default)]
    pub leftover_bytes: u64,
    /// Entrada de la cuarentena donde están los restos.
    #[serde(default)]
    pub record: Option<String>,
    /// Se calcula al leer, mirando la cuarentena.
    #[serde(default)]
    pub fate: Fate,
}

impl HistoryEvent {
    /// Bytes que de verdad han quedado libres.
    pub fn freed(&self) -> u64 {
        self.uninstaller_bytes.saturating_add(if self.fate == Fate::Freed { self.leftover_bytes } else { 0 })
    }

    /// ¿Sigue quitado? Un programa que quitó su desinstalador no vuelve por devolver sus restos.
    pub fn stays(&self) -> bool {
        self.fate != Fate::Restored || self.kind == EventKind::Uninstall
    }
}

pub(crate) const FILE: &str = "history.json";
const BROKEN: &str = "history.dañado.json";
/// Las entradas más viejas se van al pasar de aquí.
const MAX_EVENTS: usize = 2000;
const MAX_BYTES: usize = 16 << 20;

/// Que dos hilos no se pisen al leer, añadir y escribir.
static LOCK: Mutex<()> = Mutex::new(());

/// Junto a la carpeta de la cuarentena, no dentro: vaciarla no se lleva el historial.
fn dir(p: &Platform) -> Option<String> {
    if p.dirs.quarantine.is_empty() { None } else { winpath::parent(&p.dirs.quarantine) }
}

/// `InvalidData` = el archivo está, pero no se entiende.
fn read(p: &Platform, path: &str) -> io::Result<Vec<HistoryEvent>> {
    match p.fs.read_file(path, MAX_BYTES) {
        Some(bytes) => serde_json::from_slice(&bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
        None if p.fs.stat(path).is_some_and(|s| s.is_dir) => Err(io::Error::new(io::ErrorKind::InvalidData, "el historial es una carpeta")),
        None if p.fs.exists(path) => Err(io::Error::other("no se pudo leer el historial")),
        None => Ok(Vec::new()),
    }
}

fn fate_of(e: &HistoryEvent, records: &[quarantine::Record], dirs: &[String]) -> Fate {
    if e.fate == Fate::Restored {
        return Fate::Restored;
    }
    let Some(id) = &e.record else { return Fate::Freed };
    match records.iter().find(|r| &r.id == id) {
        Some(r) if r.restored => Fate::Restored,
        Some(r) if r.permanent => Fate::Freed,
        Some(_) => Fate::Kept,
        // Su carpeta sigue aunque no se lea el manifiesto: lo guardado aún ocupa.
        None if dirs.contains(&id.to_lowercase()) => Fate::Kept,
        None => Fate::Freed,
    }
}

/// Junta el historial con la cuarentena (de más viejo a más nuevo, con el tope puesto).
fn merged(p: &Platform, mut events: Vec<HistoryEvent>) -> Vec<HistoryEvent> {
    let records = quarantine::list(p);
    for r in &records {
        if events.iter().any(|e| e.id == r.id || e.record.as_deref() == Some(&r.id)) {
            continue;
        }
        let done = |s: &quarantine::ItemStatus| matches!(s, quarantine::ItemStatus::Done | quarantine::ItemStatus::PendingReboot);
        events.push(HistoryEvent {
            id: r.id.clone(),
            when: r.created,
            kind: EventKind::Uninstall,
            name: r.program_name.clone(),
            version: None,
            items: r.items.iter().filter(|i| done(&i.status)).count(),
            uninstaller_bytes: 0,
            leftover_bytes: r.bytes,
            record: Some(r.id.clone()),
            fate: Fate::Kept,
        });
    }
    let dirs: Vec<String> = p.fs.list_dir(&p.dirs.quarantine).into_iter().filter(|d| d.is_dir).map(|d| d.name.to_lowercase()).collect();
    for e in &mut events {
        e.fate = fate_of(e, &records, &dirs);
    }
    events.sort_by(|a, b| a.when.cmp(&b.when).then_with(|| a.id.cmp(&b.id)));
    events.drain(..events.len().saturating_sub(MAX_EVENTS));
    events
}

/// Todo lo que se quitó, lo último primero, con su estado al día. No escribe nada.
pub fn load(p: &Platform) -> Vec<HistoryEvent> {
    let Some(dir) = dir(p) else { return Vec::new() };
    let mut events = merged(p, read(p, &winpath::join(&dir, FILE)).unwrap_or_default());
    events.reverse();
    events
}

/// Guarda el estado de cada cosa mientras su entrada aún se puede leer.
pub(crate) fn persist(p: &Platform) -> io::Result<()> {
    let dir = dir(p).ok_or(io::ErrorKind::NotFound)?;
    let path = winpath::join(&dir, FILE);
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let data = serde_json::to_vec_pretty(&merged(p, read(p, &path)?)).map_err(io::Error::other)?;
    p.fs.write_atomic(&path, &data)
}

/// Apunta algo que se acaba de quitar. Un archivo ilegible se aparta y se empieza de nuevo.
pub fn add(p: &Platform, event: HistoryEvent) -> io::Result<()> {
    let dir = dir(p).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, crate::quarantine::NO_STORE))?;
    let path = winpath::join(&dir, FILE);
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut events = match read(p, &path) {
        Ok(v) => v,
        Err(e) if e.kind() == io::ErrorKind::InvalidData => {
            let aside = winpath::join(&dir, BROKEN);
            let _ = p.fs.remove_file(&aside);
            // Si no se puede apartar, se sobrescribe: el historial nunca impide quitar nada.
            let _ = p.fs.rename(&path, &aside);
            Vec::new()
        }
        Err(e) => return Err(e),
    };
    events.retain(|e| e.id != event.id);
    events.push(event);
    let data = serde_json::to_vec_pretty(&merged(p, events)).map_err(io::Error::other)?;
    p.fs.create_dir_all(&dir)?;
    p.fs.write_atomic(&path, &data)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use chrono::Duration;

    use super::*;
    use crate::engine::{Engine, ExecuteOptions};
    use crate::model::*;

    fn event(id: &str, ago_days: i64, leftover_bytes: u64) -> HistoryEvent {
        HistoryEvent {
            id: id.into(),
            when: Utc::now() - Duration::days(ago_days),
            kind: EventKind::Junk,
            name: format!("Programa {id} 测试 🎮"),
            version: Some("1.0".into()),
            items: 3,
            uninstaller_bytes: 10,
            leftover_bytes,
            record: None,
            fate: Fate::Freed,
        }
    }

    /// La demo sin lo que ya trae en su historial.
    fn demo() -> Engine {
        let e = Engine::demo();
        e.p.fs.remove_file(&file(&e.p)).unwrap();
        e
    }

    fn file(p: &Platform) -> String {
        winpath::join(&winpath::parent(&p.dirs.quarantine).unwrap(), FILE)
    }

    /// Desinstala Firefox en la demo, tal como lo haría la CLI.
    fn quitar_firefox(e: &Engine) -> (HistoryEvent, u64) {
        let prog = e.programs().into_iter().find(|p| p.name.starts_with("Mozilla Firefox")).unwrap();
        let anchors = e.prepare(&prog);
        e.run_uninstaller(&prog, false, false, &AtomicBool::new(false)).unwrap();
        let mut report = e.scan(&prog, &anchors, ScanMode::AfterUninstall, &|_| {});
        report.uninstaller_bytes = 5000;
        let rec = e.execute(&prog, &report, &ExecuteOptions::default()).unwrap();
        assert!(rec.bytes > 0 && !rec.id.is_empty());
        (e.history().remove(0), rec.bytes)
    }

    #[test]
    fn ida_y_vuelta_del_historial() {
        let p = demo().p;
        assert!(load(&p).is_empty());
        add(&p, event("a", 5, 100)).unwrap();
        add(&p, event("c", 1, 300)).unwrap();
        add(&p, event("b", 3, 200)).unwrap();
        let ids: Vec<_> = load(&p).into_iter().map(|e| e.id).collect();
        assert_eq!(ids, ["c", "b", "a"]);
        // Mismo id: se sustituye, no se duplica.
        add(&p, event("b", 3, 999)).unwrap();
        let all = load(&p);
        assert_eq!(all.len(), 3);
        assert_eq!(all[1].leftover_bytes, 999);
        assert_eq!(all[1].name, "Programa b 测试 🎮");
        assert_eq!(all[1].freed(), 1009);
        assert!(!p.fs.exists(&winpath::join(&winpath::parent(&p.dirs.quarantine).unwrap(), "history.nuevo.json")));
    }

    #[test]
    fn archivo_roto_se_aparta_y_se_crea_uno_nuevo() {
        let p = demo().p;
        add(&p, event("a", 2, 1)).unwrap();
        let path = file(&p);
        p.fs.write_file(&path, b"{ esto no es un historial \xff\xfe").unwrap();
        // Leer no escribe nada: el archivo roto sigue donde estaba.
        assert!(load(&p).is_empty());
        assert!(p.fs.read_file(&path, 1000).unwrap().starts_with(b"{ esto"));
        add(&p, event("b", 1, 2)).unwrap();
        let aside = winpath::join(&winpath::parent(&path).unwrap(), BROKEN);
        assert!(p.fs.read_file(&aside, 1000).unwrap().starts_with(b"{ esto"));
        assert_eq!(load(&p).into_iter().map(|e| e.id).collect::<Vec<_>>(), ["b"]);
        // Un segundo archivo roto sustituye al apartado, sin fallar.
        p.fs.write_file(&path, b"[1,2,3]").unwrap();
        add(&p, event("c", 1, 2)).unwrap();
        assert_eq!(p.fs.read_file(&aside, 1000).unwrap(), b"[1,2,3]");
        assert_eq!(load(&p).len(), 1);
    }

    #[test]
    fn tope_de_2000_entradas_se_van_las_mas_viejas() {
        let p = demo().p;
        let old: Vec<_> = (0..MAX_EVENTS as i64).map(|i| event(&format!("e{i}"), 4000 - i, 1)).collect();
        p.fs.create_dir_all(&winpath::parent(&file(&p)).unwrap()).unwrap();
        p.fs.write_file(&file(&p), &serde_json::to_vec(&old).unwrap()).unwrap();
        assert_eq!(load(&p).len(), MAX_EVENTS);
        for i in 0..3 {
            add(&p, event(&format!("nuevo{i}"), 10 - i, 1)).unwrap();
        }
        let all = load(&p);
        assert_eq!(all.len(), MAX_EVENTS);
        assert_eq!(all[0].id, "nuevo2");
        assert!(all.iter().all(|e| e.id != "e0" && e.id != "e1" && e.id != "e2"));
        assert!(all.iter().any(|e| e.id == "e3"));
    }

    #[test]
    fn importa_lo_que_solo_estaba_en_la_cuarentena() {
        let p = demo().p;
        let dir = winpath::join(&p.dirs.app_data, "Viejo");
        p.fs.create_dir_all(&dir).unwrap();
        p.fs.write_file(&winpath::join(&dir, "a.dat"), &[1; 50]).unwrap();
        let item = Leftover {
            id: 0,
            kind: LeftoverKind::Folder,
            target: Target::Path { path: dir.clone(), is_dir: true },
            confidence: Confidence::High,
            evidence: vec![Evidence::IsInstallDir],
            size: 50,
            user_data: false,
            personal: None,
            owner: None,
            selected: true,
        };
        let rec = quarantine::execute(&p, "Programa viejo", &[item], &[], false).unwrap();
        let all = load(&p);
        assert_eq!(all.len(), 1);
        let e = &all[0];
        assert_eq!((e.id.as_str(), e.name.as_str(), e.fate, e.kind), (rec.id.as_str(), "Programa viejo", Fate::Kept, EventKind::Uninstall));
        assert_eq!((e.items, e.leftover_bytes, e.record.as_deref()), (1, rec.bytes, Some(rec.id.as_str())));
        // Al añadir otra cosa queda apuntado y no se repite.
        add(&p, event("x", 0, 1)).unwrap();
        quarantine::delete(&p, &rec.id).unwrap();
        let all = load(&p);
        assert_eq!(all.len(), 2);
        assert_eq!(all.iter().find(|e| e.id == rec.id).unwrap().fate, Fate::Freed);
    }

    #[test]
    fn desinstalar_vaciar_y_restaurar_dan_kept_freed_y_restored() {
        let e = demo();
        let (ev, bytes) = quitar_firefox(&e);
        assert_eq!((ev.fate, ev.kind), (Fate::Kept, EventKind::Uninstall));
        assert_eq!(ev.leftover_bytes, bytes);
        // Guardado por si acaso: aún ocupa, solo cuenta lo que liberó el desinstalador.
        assert_eq!(ev.freed(), 5000);
        let id = ev.record.clone().unwrap();
        e.delete_record(&id).unwrap();
        let ev = e.history().remove(0);
        assert_eq!((ev.fate, ev.freed()), (Fate::Freed, 5000 + bytes));

        let e = demo();
        let (ev, bytes) = quitar_firefox(&e);
        e.restore(ev.record.as_deref().unwrap()).unwrap();
        let ev = e.history().remove(0);
        assert_eq!((ev.fate, ev.freed()), (Fate::Restored, 5000));
        assert!(ev.stays() && !HistoryEvent { kind: EventKind::Forced, ..ev.clone() }.stays());
        // Aunque luego se vacíe la cuarentena, lo devuelto sigue contando como devuelto.
        add(&e.p, event("otro", 0, 1)).unwrap();
        quarantine::delete(&e.p, ev.record.as_deref().unwrap()).unwrap();
        assert_eq!(e.history().into_iter().find(|h| h.id == ev.id).unwrap().fate, Fate::Restored);
        assert!(bytes > 0);
    }

    #[test]
    fn borrado_definitivo_y_ids_raros_son_freed() {
        let e = demo();
        let prog = e.programs().into_iter().find(|p| p.name.starts_with("Mozilla Firefox")).unwrap();
        let anchors = e.prepare(&prog);
        e.run_uninstaller(&prog, false, false, &AtomicBool::new(false)).unwrap();
        let report = e.scan(&prog, &anchors, ScanMode::AfterUninstall, &|_| {});
        e.execute(&prog, &report, &ExecuteOptions { permanent: true, forced: false }).unwrap();
        assert_eq!(e.history()[0].fate, Fate::Freed);
        for id in ["", "..\\..", "x/y", "ñandú"] {
            add(&e.p, HistoryEvent { record: Some(id.into()), fate: Fate::Kept, ..event(&format!("r{}", id.len()), 0, 1) }).unwrap();
        }
        assert!(e.history().iter().all(|h| h.fate == Fate::Freed));
    }

    #[test]
    fn sin_carpeta_de_cuarentena_no_falla() {
        let mut p = demo().p;
        p.dirs.quarantine = String::new();
        assert!(load(&p).is_empty());
        assert!(add(&p, event("a", 0, 1)).is_err());
    }

    #[test]
    fn archivo_raro_nunca_impide_apuntar() {
        let p = demo().p;
        let path = file(&p);
        let dir = winpath::parent(&path).unwrap();
        p.fs.create_dir_all(&dir).unwrap();
        let ev = serde_json::to_string(&event("z", 1, 5)).unwrap();
        let fecha = ev.replace(&Utc::now().format("%Y").to_string(), "99999999");
        let rotos = [vec![], b" \n".to_vec(), ev.as_bytes()[..ev.len() / 2].to_vec(), br#"[{"id":"q"}]"#.to_vec(), format!("[{fecha}]").into_bytes(), b"null".to_vec()];
        for data in rotos {
            let _ = p.fs.remove_file(&winpath::join(&dir, BROKEN));
            p.fs.write_file(&path, &data).unwrap();
            assert!(load(&p).is_empty());
            add(&p, event("nuevo", 0, 1)).unwrap();
            assert_eq!(load(&p).len(), 1);
            assert_eq!(p.fs.read_file(&winpath::join(&dir, BROKEN), 10_000).unwrap(), data);
        }
        // Que sea una carpeta tampoco lo bloquea.
        let _ = p.fs.remove_file(&winpath::join(&dir, BROKEN));
        p.fs.remove_file(&path).unwrap();
        p.fs.create_dir_all(&path).unwrap();
        add(&p, event("otro", 0, 1)).unwrap();
        assert_eq!(load(&p).len(), 1);
    }

    #[test]
    fn campos_de_mas_se_ignoran_y_cifras_enormes_no_desbordan() {
        let p = demo().p;
        let ev = serde_json::to_string(&event("z", 1, 5)).unwrap().replacen('{', r#"{"nuevo":[1,2],"#, 1).replace(r#""leftover_bytes":5"#, r#""leftover_bytes":18446744073709551615"#);
        p.fs.create_dir_all(&winpath::parent(&file(&p)).unwrap()).unwrap();
        p.fs.write_file(&file(&p), format!("[{ev}]").as_bytes()).unwrap();
        let all = load(&p);
        assert_eq!(all.len(), 1);
        assert!(all[0].freed() > 0);
    }

    #[test]
    fn dos_hilos_no_se_pisan() {
        let p = std::sync::Arc::new(demo().p);
        let hilos: Vec<_> = (0..8).map(|t| {
            let p = p.clone();
            std::thread::spawn(move || (0..15).for_each(|i| add(&p, event(&format!("h{t}-{i}"), 1, 1)).unwrap()))
        }).collect();
        hilos.into_iter().for_each(|h| h.join().unwrap());
        assert_eq!(load(&p).len(), 120);
    }
}
