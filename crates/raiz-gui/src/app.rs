//! Estado de la aplicación, mensajes de los hilos de trabajo y armazón de la ventana: barra
//! lateral, páginas, diálogos y avisos.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use egui::accesskit::Live;
use egui::epaint::Mesh;
use egui::{Align, Align2, CentralPanel, Color32, Context, CursorIcon, Frame, Key, Layout, Margin, Modifiers, Panel, Pos2, RichText, Role, Sense, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, WidgetInfo, pos2, vec2};
use raiz_core::Engine;
use raiz_core::history::EventKind;
use raiz_core::model::*;
use raiz_core::quarantine::Record;
use raiz_core::update::Release;

use crate::garden::Vigor;
use crate::i18n::{self, Lang, fmt_size};
use crate::settings::{Motion, Settings, TextSize, ThemePref};
use crate::theme::{self, Palette, Soil};
use crate::views::batch::BatchState;
use crate::views::cleanup::CleanupState;
use crate::views::history::HistoryState;
use crate::views::home::HomeState;
use crate::views::programs::ListState;
use crate::views::startup::StartupState;
use crate::views::wizard::Wizard;
use crate::worker::{self, InvMsg, Msg, QOp, Tx};
use crate::{icons, kit};

/// Meses sin abrirse a partir de los que un programa «no se usa».
pub const IDLE_DAYS: i64 = 180;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Home,
    Programs,
    Cleanup,
    Startup,
    History,
    Settings,
}

impl Page {
    pub const ALL: [Page; 6] = [Page::Home, Page::Programs, Page::Cleanup, Page::Startup, Page::History, Page::Settings];

    fn icon(self) -> &'static str {
        match self {
            Page::Home => icons::PLANT,
            Page::Programs => icons::APP_WINDOW,
            Page::Cleanup => icons::BROOM,
            Page::Startup => icons::POWER,
            Page::History => icons::CLOCK_COUNTER_CLOCKWISE,
            Page::Settings => icons::GEAR_SIX,
        }
    }

    fn label(self, lang: Lang) -> &'static str {
        match self {
            Page::Home => lang.pick("Inicio", "Home"),
            Page::Programs => lang.pick("Programas", "Programs"),
            Page::Cleanup => lang.pick("Limpieza", "Clean-up"),
            Page::Startup => lang.pick("Arranque", "Startup"),
            Page::History => lang.pick("Historial", "History"),
            Page::Settings => lang.pick("Ajustes", "Settings"),
        }
    }
}

/// Lo que se sabe de los programas instalados. Al recargar se conserva lo anterior hasta que
/// llega lo nuevo: la lista no parpadea.
#[derive(Default)]
pub struct Inventory {
    /// Número de la carga en marcha: lo que llega de otra se ignora.
    pub load: u64,
    pub programs: Vec<Program>,
    pub stats: HashMap<String, ProgramStats>,
    pub icons: HashMap<String, TextureHandle>,
    /// Programas medidos en esta carga.
    pub measured: HashSet<String>,
    /// Los que se midieron alguna vez: su tamaño no es solo lo que declara su instalador.
    pub sized: HashSet<String>,
    /// En esta carga ya llegaron también las aplicaciones de la Store.
    pub complete: bool,
    /// Ya llegó la primera lista.
    pub loaded: bool,
    /// Aún se está midiendo.
    pub measuring: bool,
    /// Cambia cada vez que cambia algo que se ve.
    pub revision: u64,
}

impl Inventory {
    pub fn get(&self, id: &str) -> Option<&Program> {
        self.programs.iter().find(|p| p.id == id)
    }

    /// Programas de verdad: sin los componentes que usan otros.
    pub fn real(&self) -> impl Iterator<Item = &Program> {
        self.programs.iter().filter(|p| !p.is_runtime)
    }

    /// Tamaño medido o, mientras se mide, el que declara su instalador.
    pub fn size(&self, p: &Program) -> Option<u64> {
        self.stats.get(&p.id).map_or(p.estimated_size, |s| s.size_bytes)
    }

    pub fn days(&self, p: &Program) -> Option<i64> {
        self.stats.get(&p.id).and_then(|s| s.last_used).map(i18n::days_since)
    }

    /// Meses sin abrirse, y no es algo que trabaje solo por detrás.
    pub fn idle(&self, p: &Program) -> bool {
        !p.is_runtime && self.days(p).is_some_and(|d| d >= IDLE_DAYS) && self.stats.get(&p.id).is_some_and(|s| !s.autostart && s.running_processes == 0)
    }

    /// Ya se sabe cuándo se abrió cada programa, aunque aún se mida lo que ocupan.
    pub fn usage_known(&self) -> bool {
        self.loaded && (!self.measuring || (self.complete && self.programs.iter().all(|p| self.stats.contains_key(&p.id))))
    }

    pub fn vigor(&self, p: &Program) -> Vigor {
        if p.is_broken { Vigor::Stump } else { Vigor::Days(self.days(p)) }
    }

    /// (medidos, total) de la carga en marcha.
    pub fn progress(&self) -> (usize, usize) {
        (self.measured.len().min(self.programs.len()), self.programs.len())
    }
}

/// Huella del dibujo de un programa: siempre la misma planta.
pub fn plant_seed(p: &Program) -> u64 {
    theme::hash(&p.name)
}

pub struct Hunter {
    pub cancel: Arc<AtomicBool>,
    pub started: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    /// Algo que se hizo.
    Info,
    /// Algo que conviene saber.
    Note,
    Error,
}

pub struct Toast {
    text: String,
    kind: ToastKind,
    until: f64,
}

/// Preguntas antes de algo que no se puede dar por hecho.
#[derive(Clone, PartialEq, Eq)]
pub enum Confirm {
    BatchStart,
    EmptyAll,
    EmptyOne { id: String, name: String },
    /// Borrar ya lo que se acaba de guardar, al terminar con uno o con varios programas.
    EmptyNow { bytes: u64 },
    CleanJunk,
    PermanentOn,
    /// Apagar algo que conviene dejar encendido.
    StartupKeep { id: String, name: String },
    /// Desinstalar la propia Raíz.
    SelfUninstall { id: String },
    /// Su desinstalador pide permisos de administrador y el programa es de un solo usuario.
    NeedsAdmin { exe: String },
    Close,
}

pub struct RaizApp {
    pub engine: Engine,
    pub tx: Tx,
    rx: Receiver<Msg>,
    pub settings: Settings,
    saved: Settings,
    applied: Option<(ThemePref, TextSize, Motion)>,
    title_bar: Option<bool>,
    /// ¿Es la ventana en la que se está?
    front: bool,
    pub lang: Lang,
    pub page: Page,
    pub is_admin: bool,
    pub inv: Inventory,
    pub disk: Option<DiskSpace>,
    pub home: HomeState,
    pub list: ListState,
    pub cleanup: CleanupState,
    pub startup: StartupState,
    pub history: HistoryState,
    pub records: Vec<Record>,
    pub wizard: Option<Wizard>,
    pub batch: Option<BatchState>,
    counter: u64,
    pub confirm: Option<Confirm>,
    pub hunter: Option<Hunter>,
    toasts: Vec<Toast>,
    /// Lo guardado que está a punto de borrarse y ya se ha dicho desde que se abrió Raíz.
    told: HashSet<String>,
    pub update: Option<Release>,
    pub checking_update: bool,
    /// ¿Está «Desinstalar con Raíz» en el botón derecho?
    pub menu: bool,
    allow_close: bool,
    /// Archivo cuyo programa hay que enseñar en cuanto se conozca la lista.
    pending: Option<String>,
    /// Número de la última vez que se buscó de qué programa es un archivo.
    ask: u64,
    /// Vista que piden las capturas de pantalla (solo en la demo).
    pub shot: Option<String>,
}

impl RaizApp {
    pub fn new(cc: &eframe::CreationContext<'_>, engine: Engine, target: Option<String>) -> Self {
        let ctx = &cc.egui_ctx;
        let settings = Settings::load();
        ctx.set_fonts(theme::fonts());
        ctx.options_mut(|o| {
            o.zoom_with_keyboard = false;
            // Un pulso que tiembla también hace clic.
            o.input_options.max_click_dist = 12.0;
            o.input_options.max_double_click_delay = crate::sys::double_click_secs();
        });
        let (tx, rx) = mpsc::channel();
        let shot = std::env::var("RAIZ_SCREENSHOT_VIEW").ok().filter(|s| !s.is_empty() && engine.is_demo());
        let lang = i18n::resolve(settings.language);
        if let (false, Ok(exe)) = (engine.is_demo(), std::env::current_exe()) {
            let _ = raiz_core::menu::repair(&engine.p, &exe.to_string_lossy(), crate::views::settings::menu_text(lang));
        }
        let mut app = Self {
            tx: Tx::new(tx, ctx.clone()),
            rx,
            saved: settings.clone(),
            applied: None,
            title_bar: None,
            front: false,
            lang,
            settings,
            page: Page::Home,
            is_admin: engine.p.sys.is_elevated(),
            inv: Inventory::default(),
            disk: None,
            home: HomeState::default(),
            list: ListState::default(),
            cleanup: CleanupState::default(),
            startup: StartupState::default(),
            history: HistoryState::default(),
            records: Vec::new(),
            wizard: None,
            batch: None,
            counter: 0,
            confirm: None,
            hunter: None,
            toasts: Vec::new(),
            told: HashSet::new(),
            update: None,
            checking_update: false,
            menu: raiz_core::menu::is_on(&engine.p),
            allow_close: false,
            pending: target,
            ask: 0,
            shot,
            engine,
        };
        app.apply_look(ctx);
        app.reload_inventory();
        crate::instance::connect(&app.tx);
        if app.settings.update_due(Utc::now()) && !app.engine.is_demo() {
            app.check_update(false);
        }
        app
    }

    /// Número nuevo para una operación: sus mensajes lo llevan y los de otra se ignoran.
    pub fn next_id(&mut self) -> u64 {
        self.counter += 1;
        self.counter
    }

    pub fn toast(&mut self, ctx: &Context, kind: ToastKind, text: impl Into<String>) {
        let now = ctx.input(|i| i.time);
        // Uno largo taparía los botones de debajo.
        let text = raiz_core::text::brief(&text.into(), 240);
        self.toasts.push(Toast { text, kind, until: now + if kind == ToastKind::Info { 5.0 } else { 9.0 } });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
        ctx.request_repaint();
    }

    pub fn reload_inventory(&mut self) {
        self.inv.load = self.next_id();
        self.inv.measuring = true;
        self.inv.complete = false;
        self.inv.measured.clear();
        worker::load_inventory(self.engine.clone(), self.tx.clone(), self.inv.load, self.settings.quarantine_days);
    }

    pub fn check_update(&mut self, asked: bool) {
        self.checking_update = true;
        self.settings.last_update_check = Some(Utc::now());
        worker::check_update(self.engine.clone(), self.tx.clone(), asked);
    }

    /// Lo que hay guardado por si acaso: cuántas entradas y cuánto ocupan.
    pub fn kept(&self) -> (usize, u64) {
        let kept = || self.records.iter().filter(|r| !r.restored && !r.permanent);
        (kept().count(), worker::sum_bytes(kept().map(|r| r.bytes)))
    }

    /// Lo guardado que se va a borrar solo, por días («hoy», «mañana»): primero lo que corre más prisa.
    pub fn leaving(&self) -> Vec<(&'static str, Vec<&Record>)> {
        let now = Utc::now();
        let mut all: Vec<(DateTime<Utc>, &Record)> = self.records.iter().filter_map(|r| Some((r.leaves(self.settings.quarantine_days, now)?, r))).collect();
        all.sort_by_key(|(from, _)| *from);
        let mut days: Vec<(&'static str, Vec<&Record>)> = Vec::new();
        for (from, r) in all {
            let day = i18n::leaving_day(self.lang, from);
            match days.last_mut() {
                Some((d, list)) if *d == day => list.push(r),
                _ => days.push((day, vec![r])),
            }
        }
        days
    }

    /// Lo dice una vez cada vez que se abre Raíz: aún se está a tiempo de devolverlo.
    fn tell_leaving(&mut self, ctx: &Context) {
        let mut say: Vec<(String, Vec<String>)> = Vec::new();
        for (day, list) in self.leaving() {
            let new: Vec<&Record> = list.into_iter().filter(|r| !self.told.contains(&r.id)).collect();
            let mut names: Vec<&str> = Vec::new();
            for r in &new {
                if !names.contains(&r.program_name.as_str()) {
                    names.push(&r.program_name);
                }
            }
            if !names.is_empty() {
                say.push((i18n::leaving(self.lang, &names, day), new.iter().map(|r| r.id.clone()).collect()));
            }
        }
        for (text, ids) in say {
            self.told.extend(ids);
            self.toast(ctx, ToastKind::Note, text);
        }
    }

    /// ¿Hay algo a medias que no conviene cortar?
    fn busy(&self) -> bool {
        self.wizard.as_ref().is_some_and(Wizard::busy) || self.batch.as_ref().is_some_and(BatchState::busy) || self.cleanup.busy()
    }

    // ------------------------------------------------------------ mensajes

    fn poll(&mut self, ctx: &Context) {
        // Muchos iconos y tamaños a la vez se reparten en varios fotogramas.
        let start = Instant::now();
        while let Ok(msg) = self.rx.try_recv() {
            self.handle(ctx, msg);
            if start.elapsed() > Duration::from_millis(8) {
                ctx.request_repaint();
                break;
            }
        }
    }

    fn handle(&mut self, ctx: &Context, msg: Msg) {
        match msg {
            Msg::Inventory(load, m) if load == self.inv.load => self.on_inventory(ctx, m),
            Msg::Inventory(..) => {}
            Msg::Disk(d) => self.disk = Some(d),
            Msg::Records(r) => {
                self.records = r;
                self.tell_leaving(ctx);
            }
            Msg::History(h) => self.history.set_events(h),
            Msg::Picked { clicked, exe } => {
                self.hunter = None;
                match exe {
                    Some(exe) => self.look_for(exe),
                    None if clicked => self.nobody(ctx),
                    None => {}
                }
            }
            // Solo cuenta lo último que se pidió.
            Msg::Found { ask, .. } if ask != self.ask => {}
            Msg::Found { program: Some(id), .. } => {
                let name = self.inv.get(&id).map(|p| p.name.clone()).unwrap_or_default();
                crate::crash::log(&format!("Programa pedido: {name}."));
                self.focus_program(&id);
                if self.wizard.is_some() || self.batch.is_some() {
                    self.toast(ctx, ToastKind::Note, self.lang.fill("Cuando acabes aquí, verás {} en la lista.", "When you finish here, you will see {} in the list.", &[&name]));
                }
            }
            // Puede ser de una app de la Store, que llegan más tarde: se vuelve a mirar entonces.
            Msg::Found { path, complete: false, .. } => {
                self.pending = Some(path);
                if self.inv.complete {
                    self.look_pending();
                } else {
                    self.toast(ctx, ToastKind::Note, self.lang.pick("Mirando si es de una app de la Store…", "Checking whether it belongs to a Store app…"));
                }
            }
            Msg::Found { .. } | Msg::NotAProgram => self.nobody(ctx),
            Msg::Show(Some(path)) => self.look_for(path),
            Msg::Show(None) => {}
            Msg::Wiz(wid, m) => self.on_wiz_msg(ctx, wid, m),
            Msg::Batch(bid, m) => self.on_batch_msg(ctx, bid, m),
            Msg::Quarantine(op) => self.on_quarantine_op(ctx, op),
            Msg::Startup(changes, list) => {
                if !self.startup.take(changes, list) {
                    self.load_startup();
                }
            }
            Msg::StartupChanged { id, enabled, result } => self.on_startup_changed(ctx, &id, enabled, result),
            Msg::Orphans(id, m) => self.on_orphans(ctx, id, m),
            Msg::Junk(id, m) => self.on_junk(ctx, id, m),
            Msg::Update { asked, result } => self.on_update(ctx, asked, result),
        }
    }

    fn on_inventory(&mut self, ctx: &Context, msg: InvMsg) {
        self.inv.revision += 1;
        match msg {
            InvMsg::Programs(list) => {
                crate::crash::log(&format!("Inventario: {} programas.", list.len()));
                // Las aplicaciones de la Store tardan más: se conservan las de antes hasta que lleguen.
                let store: Vec<Program> = self.inv.programs.drain(..).filter(|p| p.is_store()).collect();
                self.inv.programs = list;
                self.inv.programs.extend(store);
                self.inv.loaded = true;
                self.look_pending();
                self.home.restart();
                // No hace falta esperar a que se mida nada: quien venga a esto lo tiene ya.
                self.load_startup();
                if self.shot.is_some() {
                    self.apply_shot();
                }
            }
            InvMsg::Store(list) => {
                crate::crash::log(&format!("Apps de la Store: {}.", list.len()));
                self.inv.programs.retain(|p| !p.is_store());
                self.inv.programs.extend(list);
                self.inv.complete = true;
                self.look_pending();
                // Lo que se esté limpiando no se interrumpe con otra búsqueda.
                if self.cleanup.busy() {
                    self.load_startup();
                } else {
                    let id = self.next_id();
                    self.cleanup.start(id);
                    worker::survey(self.engine.clone(), self.tx.clone(), id, self.startup.changes(), self.inv.programs.clone());
                }
            }
            InvMsg::Stats(id, st) => {
                let mut st = *st;
                // Al volver a mirar, el tamaño de antes vale hasta que llegue el nuevo.
                if let Some(old) = self.inv.stats.get(&id).filter(|_| self.inv.sized.contains(&id)) {
                    st.size_bytes = old.size_bytes;
                }
                self.inv.stats.insert(id, st);
            }
            InvMsg::Size(id, size) => {
                self.inv.measured.insert(id.clone());
                self.inv.sized.insert(id.clone());
                self.inv.stats.entry(id).or_default().size_bytes = size;
            }
            InvMsg::Icon(id, img) => {
                if let Some(icon) = scaled_icon(ctx, &img) {
                    self.inv.icons.insert(id.clone(), ctx.load_texture(format!("icon:{id}"), icon, TextureOptions::LINEAR));
                }
            }
            InvMsg::Done => {
                crate::crash::log("Medido lo que ocupa cada uno.");
                self.inv.measuring = false;
                let alive: HashSet<&str> = self.inv.programs.iter().map(|p| p.id.as_str()).collect();
                self.inv.stats.retain(|id, _| alive.contains(id.as_str()));
                self.inv.sized.retain(|id| alive.contains(id.as_str()));
                self.inv.icons.retain(|id, _| alive.contains(id.as_str()));
                self.list.checked.retain(|id| alive.contains(id.as_str()));
                self.home.settle();
            }
        }
    }

    fn on_quarantine_op(&mut self, ctx: &Context, op: QOp) {
        crate::diary::quarantine(&op);
        let lang = self.lang;
        match &op {
            QOp::Restored { id, .. } | QOp::Deleted { id, .. } => self.history.working(id, false),
            QOp::AllDeleted(r) => {
                self.history.all_done();
                if let Some(b) = &mut self.batch {
                    b.on_emptied(r.is_ok());
                }
            }
        }
        match op {
            QOp::Restored { id, name, result: Ok(rep) } => {
                // Con algo sin devolver no se da por hecho: `restore_notes` cuenta qué falta.
                if rep.failed.is_empty() {
                    let text = match self.history.kind_of(&id) {
                        // El programa se lo llevó su desinstalador: solo vuelven sus restos.
                        Some(EventKind::Uninstall) => lang.fill("Lo que quedaba de {} ha vuelto a su sitio. Para volver a usar el programa hay que instalarlo.", "What was left of {} is back in place. To use the program again you have to install it.", &[&name]),
                        Some(EventKind::Forced) => lang.fill("{} vuelve a estar como estaba.", "{} is back the way it was.", &[&name]),
                        _ => lang.pick("Todo ha vuelto a su sitio.", "Everything is back in place.").to_string(),
                    };
                    self.toast(ctx, ToastKind::Info, text);
                }
                self.restore_notes(ctx, &rep);
                self.reload_inventory();
            }
            QOp::Deleted { name, result: Ok(b), .. } => self.toast(ctx, ToastKind::Info, lang.fill("Vaciado lo de {}: {} liberados.", "Emptied what was kept from {}: {} freed.", &[&name, &fmt_size(lang, b)])),
            QOp::AllDeleted(Ok(b)) => self.toast(ctx, ToastKind::Info, lang.fill("Todo vacío: {} liberados.", "All emptied: {} freed.", &[&fmt_size(lang, b)])),
            QOp::Restored { result: Err(e), .. } | QOp::Deleted { result: Err(e), .. } | QOp::AllDeleted(Err(e)) => self.toast(ctx, ToastKind::Error, i18n::fail(lang, &e)),
        }
    }

    /// Lo que hay que saber después de devolver algo a su sitio.
    pub fn restore_notes(&mut self, ctx: &Context, rep: &raiz_core::quarantine::RestoreReport) {
        let lang = self.lang;
        if rep.needs_reboot {
            self.toast(ctx, ToastKind::Note, lang.pick("Reinicia Windows para terminar de devolverlo.", "Restart Windows to finish putting it back."));
        }
        if let Some((place, why)) = rep.failed.first() {
            let more = rep.failed.len() - 1;
            let mut text = format!("{place}: {}", i18n::reason(lang, why));
            if more > 0 {
                text += &lang.fill(" (y {} más)", " (and {} more)", &[&more]);
            }
            self.toast(ctx, ToastKind::Error, text);
        }
    }

    fn on_update(&mut self, ctx: &Context, asked: bool, result: Result<Option<Release>, String>) {
        let lang = self.lang;
        self.checking_update = false;
        match result {
            Ok(Some(r)) => self.update = Some(r),
            Ok(None) if asked => self.toast(ctx, ToastKind::Info, lang.pick("Tienes la última versión.", "You have the latest version.")),
            Err(_) if asked => self.toast(ctx, ToastKind::Error, lang.pick("No se pudo mirar si hay versión nueva. Comprueba la conexión a internet.", "Could not check for a new version. Check your internet connection.")),
            _ => {}
        }
    }

    // ------------------------------------------------------------ aspecto y ajustes

    fn apply_look(&mut self, ctx: &Context) {
        let want = (self.settings.theme, self.settings.text_size, self.settings.motion);
        if self.applied == Some(want) {
            return;
        }
        self.applied = Some(want);
        theme::apply(ctx, self.settings.theme);
        let zoom = match self.settings.text_size {
            // «Tamaño del texto» de Windows, que las ventanas propias no reciben solas.
            TextSize::Auto => self.engine.p.reg.value(Hive::CurrentUser, r"Software\Microsoft\Accessibility", "TextScaleFactor").and_then(|v| v.as_u32()).map_or(1.0, |v| v as f32 / 100.0),
            TextSize::Normal => 1.0,
            TextSize::Large => 1.2,
            TextSize::Larger => 1.4,
        };
        ctx.set_zoom_factor(zoom.clamp(1.0, 1.5));
        let moves = match self.settings.motion {
            Motion::Auto => crate::sys::animations_enabled(),
            Motion::On => true,
            Motion::Off => false,
        };
        ctx.all_styles_mut(|s| s.animation_time = if moves { 0.14 } else { 0.0 });
    }

    /// Cambios en ajustes: aplicarlos y guardar (sin escribir mientras se arrastra un control).
    fn sync_settings(&mut self, ctx: &Context) {
        if self.settings == self.saved {
            return;
        }
        self.apply_look(ctx);
        let lang = i18n::resolve(self.settings.language);
        if lang != self.lang {
            self.lang = lang;
            if self.menu {
                // El menú del Explorador habla el mismo idioma.
                self.set_menu(ctx, true);
            }
        }
        self.settings.quarantine_days = self.settings.quarantine_days.clamp(1, crate::settings::MAX_DAYS);
        if !ctx.input(|i| i.pointer.any_down()) {
            if self.settings.show_components != self.saved.show_components {
                self.inv.revision += 1;
            }
            self.settings.save();
            self.saved = self.settings.clone();
        }
    }

    // ------------------------------------------------------------ ventana

    /// Enseña de qué programa es un archivo. Si aún no se sabe qué hay instalado, espera.
    fn look_for(&mut self, path: String) {
        self.pending = Some(path);
        self.look_pending();
    }

    fn nobody(&mut self, ctx: &Context) {
        self.toast(ctx, ToastKind::Error, self.lang.pick("Eso no es de ningún programa de la lista.", "That does not belong to any program in the list."));
    }

    /// Busca de qué programa es el archivo que espera, si ya se conoce la lista.
    fn look_pending(&mut self) {
        if let Some(path) = self.pending.take_if(|_| self.inv.loaded) {
            self.ask = self.next_id();
            worker::lookup_path(self.engine.clone(), self.tx.clone(), self.ask, self.inv.programs.clone(), self.inv.complete, path);
        }
    }

    /// Selecciona un programa y se asegura de que se vea en la lista.
    pub fn focus_program(&mut self, id: &str) {
        self.page = Page::Programs;
        self.list.focus(id);
        self.inv.revision += 1;
    }

    fn go(&mut self, page: Page) {
        self.page = page;
    }

    fn shortcuts(&mut self, ctx: &Context) {
        if self.confirm.is_some() || self.wizard.is_some() || self.batch.is_some() {
            return;
        }
        let keys = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6];
        for (key, page) in keys.into_iter().zip(Page::ALL) {
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, key)) {
                self.go(page);
            }
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            self.go(Page::Programs);
            self.list.want_search = true;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F5)) {
            self.refresh();
        }
    }

    /// Vuelve a mirar lo que se ve en la página.
    pub fn refresh(&mut self) {
        match self.page {
            Page::Home | Page::Programs if !self.inv.measuring => self.reload_inventory(),
            Page::Cleanup => self.rescan_cleanup(),
            Page::Startup => self.load_startup(),
            Page::History => worker::load_records(self.engine.clone(), self.tx.clone()),
            _ => {}
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        let p = Palette::of(ui);
        let lang = self.lang;
        let narrow = ui.available_width() < 1040.0;
        let width = if narrow { 68.0 } else { 212.0 };
        let mut go = None;
        Panel::left("sidebar").exact_size(width).resizable(false).show_separator_line(false).frame(Frame::new().fill(p.panel).inner_margin(Margin { left: 12, right: 12, top: 16, bottom: 14 })).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            brand(ui, narrow);
            ui.add_space(14.0);
            for (i, page) in Page::ALL.into_iter().enumerate() {
                let badge = match page {
                    Page::Cleanup => self.cleanup.badge(lang),
                    Page::History => Some(self.kept().0).filter(|n| *n > 0).map(|n| lang.number(n as u64)),
                    _ => None,
                };
                if nav_item(ui, page.icon(), page.label(lang), badge.as_deref(), i + 1, self.page == page, narrow).clicked() {
                    go = Some(page);
                }
            }
            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                if self.engine.is_demo() {
                    side_note(ui, icons::EYE, p.info, lang.pick("Demostración", "Demo"), lang.pick("Programas inventados: nada de lo que hagas aquí toca tu equipo.", "Made-up programs: nothing you do here touches your computer."), narrow, false);
                } else if !self.is_admin {
                    side_note(ui, icons::WARNING, p.warn, lang.pick("Sin permisos", "No permissions"), lang.pick("Raíz no tiene permisos de administrador: habrá cosas que no podrá ver ni quitar. Ciérrala y ábrela con «Ejecutar como administrador».", "Raíz has no administrator permissions: some things cannot be seen or removed. Close it and open it with “Run as administrator”."), narrow, false);
                }
                if let Some(r) = self.update.clone() {
                    let text = lang.fill("Versión {}", "Version {}", &[&r.version]);
                    if side_note(ui, icons::DOWNLOAD_SIMPLE, p.accent, &text, lang.pick("Hay una versión nueva de Raíz. Pulsa para ver la página de descarga.", "There is a new version of Raíz. Click to see the download page."), narrow, true).clicked() {
                        let _ = self.engine.p.sys.open_web(&r.url);
                    }
                }
            });
        });
        if let Some(page) = go {
            self.go(page);
        }
    }

    /// Alto de la barra de botones de abajo, si la pantalla que se ve tiene una.
    fn bar_below(&self) -> f32 {
        use crate::views::{batch, programs, wizard};
        match (&self.wizard, &self.batch) {
            (Some(wz), _) => wizard::bar_height(wz).unwrap_or(0.0),
            (None, Some(_)) => batch::BAR,
            _ if self.page == Page::Programs && !self.list.checked.is_empty() => programs::BAR,
            _ => 0.0,
        }
    }

    fn toasts_ui(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        self.toasts.retain(|t| t.until > now);
        let Some(next) = self.toasts.iter().map(|t| t.until - now).reduce(f64::min) else { return };
        let p = Palette::of_ctx(ctx);
        let mut dismiss = None;
        // Por encima de la barra: no tapa sus botones.
        let up = (self.bar_below() + 14.0).max(20.0);
        egui::Area::new(egui::Id::unique("toasts")).order(egui::Order::Tooltip).anchor(Align2::RIGHT_BOTTOM, vec2(-20.0, -up)).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            for (i, toast) in self.toasts.iter().enumerate() {
                let (icon, color) = match toast.kind {
                    ToastKind::Info => (icons::CHECK_CIRCLE, p.accent),
                    ToastKind::Note => (icons::INFO, p.info),
                    ToastKind::Error => (icons::WARNING_CIRCLE, p.danger),
                };
                let frame = Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.border)).corner_radius(12).inner_margin(Margin::symmetric(14, 11)).shadow(kit::shadow(&p));
                let r = frame.show(ui, |ui| {
                    ui.set_max_width(400.0);
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        kit::glyph(ui, icon, theme::icon_fill(19.0), color);
                        let text = ui.add(egui::Label::new(RichText::new(&toast.text).font(theme::body(14.0)).color(p.text)).wrap());
                        // El lector lo dice solo, sin que haya que ir a buscarlo.
                        let live = if toast.kind == ToastKind::Error { Live::Assertive } else { Live::Polite };
                        ui.ctx().accesskit_node_builder(text.id, |n| n.set_live(live));
                    });
                });
                let all = r.response.interact(Sense::click());
                all.widget_info(|| WidgetInfo::labeled(Role::Button, true, self.lang.fill("Cerrar el aviso: {}", "Dismiss the notice: {}", &[&toast.text])));
                if all.has_focus() {
                    ui.painter().rect_stroke(all.rect.expand(2.0), 13, Stroke::new(2.0, p.info), StrokeKind::Outside);
                }
                if all.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    dismiss = Some(i);
                }
            }
        });
        if let Some(i) = dismiss {
            self.toasts.remove(i);
        }
        ctx.request_repaint_after(Duration::from_secs_f64(next.clamp(0.05, 10.0)));
    }

    /// Cuenta atrás de «elegir una ventana».
    fn hunter_ui(&mut self, ctx: &Context) {
        let Some(h) = &self.hunter else { return };
        let left = 10.0 - h.started.elapsed().as_secs_f32();
        let p = Palette::of_ctx(ctx);
        let lang = self.lang;
        let mut cancel = false;
        egui::Area::new(egui::Id::unique("hunter")).order(egui::Order::Tooltip).anchor(Align2::CENTER_TOP, vec2(0.0, 40.0)).show(ctx, |ui| {
            Frame::new().fill(p.card).stroke(Stroke::new(1.5, p.accent)).corner_radius(14).inner_margin(Margin::symmetric(18, 14)).shadow(kit::shadow(&p)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    kit::glyph(ui, icons::CROSSHAIR, theme::icon(28.0), p.accent);
                    ui.label(RichText::new(lang.pick("Haz clic en la ventana del programa que buscas", "Click the window of the program you are looking for")).font(theme::strong(15.0)).color(p.text));
                    ui.label(RichText::new(format!("{} s", left.max(0.0).ceil() as i32)).font(theme::display(20.0)).color(p.accent));
                    cancel = kit::btn(lang.pick("Cancelar", "Cancel")).small().show(ui).clicked();
                });
            });
        });
        if cancel {
            h.cancel.store(true, Ordering::SeqCst);
            self.hunter = None;
        } else {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    pub fn start_hunter(&mut self) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.hunter = Some(Hunter { cancel: cancel.clone(), started: Instant::now() });
        worker::hunt(self.engine.clone(), self.tx.clone(), cancel);
    }

    /// Soltar un acceso directo o un programa encima de la ventana lo busca en la lista. En Windows
    /// llega por otro camino (`dropfiles`).
    fn drop_ui(&mut self, ctx: &Context) {
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let p = Palette::of_ctx(ctx);
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop")));
            let r = ctx.content_rect();
            painter.rect_filled(r, 0, p.bg.gamma_multiply(0.88));
            painter.rect_stroke(r.shrink(14.0), 18, Stroke::new(2.5, p.accent), StrokeKind::Inside);
            painter.text(r.center() - vec2(0.0, 34.0), Align2::CENTER_CENTER, icons::CURSOR_CLICK, theme::icon(40.0), p.accent);
            painter.text(r.center() + vec2(0.0, 14.0), Align2::CENTER_CENTER, self.lang.pick("Suéltalo aquí y Raíz busca su programa", "Drop it here and Raíz finds its program"), theme::display(23.0), p.text);
        }
        if let Some(f) = ctx.input(|i| i.raw.dropped_files.first().cloned()) {
            self.look_for(f.path().to_string_lossy().into_owned());
        }
    }

    // ------------------------------------------------------------ diálogos

    fn confirm_ui(&mut self, ctx: &Context) {
        // El foco vuelve a donde estaba antes del diálogo. Hay que esperar a que egui lo dé por
        // cerrado: mientras, lo de detrás no puede tenerlo.
        let back = egui::Id::unique("confirm-volver");
        let pass = ctx.cumulative_pass_nr();
        let Some(confirm) = self.confirm.clone() else {
            if let Some((closed, id)) = ctx.data(|d| d.get_temp::<(u64, egui::Id)>(back)) {
                if pass > closed + 1 {
                    ctx.memory_mut(|m| m.request_focus(id));
                    ctx.data_mut(|d| d.remove::<(u64, egui::Id)>(back));
                }
                ctx.request_repaint();
            }
            return;
        };
        let lang = self.lang;
        let days = lang.count(self.settings.quarantine_days as usize, ("día", "días"), ("day", "days"));
        let cancel = lang.pick("Cancelar", "Cancel");
        let (title, body, ok, no, danger) = match &confirm {
            Confirm::BatchStart => {
                const SHOWN: usize = 6;
                let names: Vec<String> = self.inv.programs.iter().filter(|p| self.list.checked.contains(&p.id)).map(|p| kit::truncate_chars(&p.name, 48)).collect();
                let n = names.len();
                let mut who = names.iter().take(SHOWN).cloned().collect::<Vec<_>>().join(", ");
                if n > SHOWN {
                    who += &lang.fill(" y {} más", " and {} more", &[&(n - SHOWN)]);
                }
                (
                    lang.fill("¿Desinstalar {}?", "Uninstall {}?", &[&lang.count(n, ("programa", "programas"), ("program", "programs"))]),
                    if self.settings.permanent_delete {
                        lang.fill("{}.\n\nVan uno detrás de otro, sin preguntar cuando se puede. Si alguno abre su ventana, contesta ahí. Tienes activado borrar para siempre: ni los programas ni lo que quede de ellos se podrán devolver.", "{}.\n\nThey go one after another, without asking when possible. If one opens its window, answer there. Permanent delete is on: neither the programs nor what they leave behind can be put back.", &[&who])
                    } else {
                        lang.fill("{}.\n\nVan uno detrás de otro, sin preguntar cuando se puede: así, alguno borra también sus ajustes. Si otro abre su ventana, contesta ahí. Para volver a usarlos habrá que instalarlos.\n\nLo que quede de ellos se guarda {} por si acaso, y Raíz no toca lo que sea tuyo.", "{}.\n\nThey go one after another, without asking when possible: that way, some also delete their settings. If another opens its window, answer there. To use them again you will have to install them.\n\nWhat they leave behind is kept for {} just in case, and Raíz does not touch what is yours.", &[&who, &days])
                    },
                    lang.pick("Desinstalar", "Uninstall"),
                    cancel,
                    self.settings.permanent_delete,
                )
            }
            Confirm::EmptyAll => (
                lang.pick("¿Vaciar todo lo guardado?", "Empty everything kept?").to_string(),
                lang.fill("Se liberan {} y ya no se podrá devolver nada de lo que hay guardado.", "This frees {} and nothing kept can be put back any more.", &[&fmt_size(lang, self.kept().1)]),
                lang.pick("Vaciar todo", "Empty all"),
                cancel,
                true,
            ),
            Confirm::EmptyOne { name, .. } => (
                lang.fill("¿Vaciar lo de {}?", "Empty what is kept from {}?", &[name]),
                lang.pick("Ya no se podrá devolver a su sitio.", "It can no longer be put back.").to_string(),
                lang.pick("Vaciar", "Empty"),
                cancel,
                true,
            ),
            Confirm::EmptyNow { bytes } => (
                lang.fill("¿Borrar esos {} para siempre?", "Delete those {} for good?", &[&fmt_size(lang, *bytes)]),
                lang.pick("Se guardan por si echas algo en falta. Si los borras ya, no se podrán devolver.", "They are kept in case you miss something. If you delete them now, they can't be put back.").to_string(),
                lang.pick("Borrar", "Delete"),
                cancel,
                true,
            ),
            Confirm::CleanJunk => {
                let (title, body) = self.cleanup.confirm_text(lang);
                (title, body, lang.pick("Limpiar", "Clean"), cancel, false)
            }
            Confirm::PermanentOn => (
                lang.pick("¿Borrar para siempre desde ahora?", "Delete permanently from now on?").to_string(),
                lang.pick("Raíz dejará de guardar una copia de lo que quita. Si algo falla después, no habrá vuelta atrás.", "Raíz will stop keeping a copy of what it removes. If something breaks later, there is no way back.").to_string(),
                lang.pick("Borrar para siempre", "Delete permanently"),
                lang.pick("Seguir guardando copia", "Keep a copy"),
                true,
            ),
            Confirm::StartupKeep { name, .. } => (
                lang.fill("¿Apagar {}?", "Turn off {}?", &[name]),
                lang.pick("Es de seguridad o de un controlador, y suele hacer falta. Si algo deja de funcionar, puedes volver a encenderlo aquí.", "It belongs to security software or a driver, and it is usually needed. If something stops working, you can turn it on again here.").to_string(),
                lang.pick("Apagar", "Turn off"),
                lang.pick("Dejarlo encendido", "Leave it on"),
                true,
            ),
            Confirm::SelfUninstall { .. } => (
                lang.pick("¿Desinstalar Raíz?", "Uninstall Raíz?").to_string(),
                lang.pick("Se cerrará y se abrirá su desinstalador.", "It will close and its uninstaller will open.").to_string(),
                lang.pick("Desinstalar Raíz", "Uninstall Raíz"),
                cancel,
                false,
            ),
            Confirm::NeedsAdmin { exe } => (
                lang.pick("Su desinstalador pide permisos de administrador", "Its uninstaller asks for administrator permissions").to_string(),
                lang.fill("Este programa se instaló solo para ti, así que cualquier otro programa pudo cambiar su desinstalador. Dale permiso solo si te fías de él:\n\n{}", "This program was installed just for you, so any other program could have changed its uninstaller. Allow it only if you trust it:\n\n{}", &[exe]),
                lang.pick("Darle permiso", "Allow it"),
                lang.pick("No darle permiso", "Do not allow it"),
                false,
            ),
            Confirm::Close => (
                lang.pick("Hay algo a medias", "Something is still running").to_string(),
                lang.pick("Si cierras ahora, la desinstalación o la limpieza se quedará sin terminar.", "If you close now, the uninstall or clean-up will be left unfinished.").to_string(),
                lang.pick("Cerrar igualmente", "Close anyway"),
                lang.pick("Esperar", "Wait"),
                true,
            ),
        };
        let p = Palette::of_ctx(ctx);
        let mut answer: Option<bool> = None;
        let frame = Frame::new().fill(p.card).stroke(Stroke::new(1.0, p.border)).corner_radius(18).shadow(kit::shadow(&p)).inner_margin(26);
        // Al abrirse, el foco va a la respuesta que no hace nada (así el lector lo anuncia y un
        // Intro distraído no acepta); al cerrarse, vuelve a donde estaba.
        let memo = egui::Id::unique("confirm-antes");
        let seen = ctx.data(|d| d.get_temp::<(u64, Option<egui::Id>)>(memo)).filter(|(last, _)| last + 2 >= pass);
        let fresh = seen.is_none();
        let before = seen.map_or_else(|| ctx.memory(|m| m.focused()), |(_, b)| b);
        ctx.data_mut(|d| d.insert_temp(memo, (pass, before)));
        let modal = egui::Modal::new(egui::Id::unique("confirm")).frame(frame).show(ctx, |ui| {
            ui.set_width(430.0);
            ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                n.set_role(Role::AlertDialog);
                n.set_label(title.as_str());
                n.set_description(body.as_str());
            });
            kit::title(ui, &title, 22.0);
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(&body).font(theme::body(14.5)).color(p.dim)).wrap());
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                let b = kit::btn(ok);
                if (if danger { b.danger() } else { b.primary() }).show(ui).clicked() {
                    answer = Some(true);
                }
                let no = kit::btn(no).show(ui);
                // Lo peligroso no se acepta con un Intro distraído.
                if fresh || (danger && ui.memory(|m| m.focused().is_none())) {
                    no.request_focus();
                }
                if no.clicked() {
                    answer = Some(false);
                }
            });
        });
        if modal.should_close() && answer.is_none() {
            answer = Some(false);
        }
        let Some(yes) = answer else { return };
        self.confirm = None;
        ctx.data_mut(|d| d.remove::<(u64, Option<egui::Id>)>(memo));
        if let Some(id) = before {
            ctx.data_mut(|d| d.insert_temp(back, (pass, id)));
            ctx.request_repaint();
        }
        self.on_answer(ctx, confirm, yes);
    }

    fn on_answer(&mut self, ctx: &Context, confirm: Confirm, yes: bool) {
        let (engine, tx) = (self.engine.clone(), self.tx.clone());
        match confirm {
            Confirm::NeedsAdmin { .. } => self.wiz_admin(yes),
            _ if !yes => {}
            Confirm::BatchStart => self.start_batch(),
            Confirm::EmptyAll => {
                let ids: Vec<String> = self.records.iter().filter(|r| !r.restored && !r.permanent).map(|r| r.id.clone()).collect();
                ids.iter().for_each(|id| self.history.working(id, true));
                worker::q_delete_all(engine, tx, ids);
            }
            Confirm::EmptyOne { id, name } => {
                self.history.working(&id, true);
                worker::q_delete(engine, tx, id, name);
            }
            // El asistente puede estar encima de una tanda acabada: se vacía lo de la pantalla que se ve.
            Confirm::EmptyNow { .. } if self.wizard.is_some() => self.wiz_empty(),
            Confirm::EmptyNow { .. } => self.batch_empty(),
            Confirm::CleanJunk => self.clean_junk(),
            Confirm::PermanentOn => self.settings.permanent_delete = true,
            Confirm::StartupKeep { id, .. } => self.set_startup(&id, false),
            Confirm::SelfUninstall { id } => self.uninstall_self(ctx, &id),
            Confirm::Close => {
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    /// Desinstalar un programa. Raíz no se desinstala a sí misma con el asistente: no podría
    /// borrar su propio archivo.
    pub fn uninstall(&mut self, prog: Program) {
        if raiz_core::engine::is_self(&prog) {
            self.confirm = Some(Confirm::SelfUninstall { id: prog.id });
        } else {
            self.start_wizard(prog, crate::views::wizard::Mode::Normal);
        }
    }

    fn uninstall_self(&mut self, ctx: &Context, id: &str) {
        let cmd = self.inv.get(id).and_then(|p| self.engine.uninstall_command(p, false));
        let Some(cmd) = cmd.filter(|c| c.url.is_none()) else { return };
        // Su desinstalador no sigue mientras Raíz esté abierta.
        crate::instance::release();
        match std::process::Command::new(&cmd.exe).spawn() {
            Ok(_) => {
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Err(e) => self.toast(ctx, ToastKind::Error, i18n::fail(self.lang, &e.to_string())),
        }
    }

    // ------------------------------------------------------------ capturas

    /// Abre directamente una vista (solo para las capturas de pantalla de la demo).
    fn apply_shot(&mut self) {
        let Some(view) = self.shot.clone() else { return };
        let want = std::env::var("RAIZ_SCREENSHOT_PROGRAM").unwrap_or_else(|_| "Firefox".into()).to_lowercase();
        let pick = self.inv.programs.iter().find(|p| p.name.to_lowercase().contains(&want)).cloned();
        use crate::views::wizard::Mode;
        match (view.as_str(), pick) {
            ("cleanup" | "orphans", _) => self.page = Page::Cleanup,
            ("startup", _) => self.page = Page::Startup,
            ("history", _) => {
                // Con algo guardado, para que se vea cómo se devuelve.
                for name in ["Zoom", "Free PDF", "Node"] {
                    let Some(q) = self.inv.programs.iter().find(|q| q.name.contains(name)) else { continue };
                    let report = self.engine.scan(q, &self.engine.prepare(q), ScanMode::Forced, &|_| {});
                    let _ = self.engine.execute(q, &report, &raiz_core::engine::ExecuteOptions { permanent: false, forced: true });
                }
                self.page = Page::History;
                self.refresh();
            }
            ("settings", _) => self.page = Page::Settings,
            ("programs", _) => self.page = Page::Programs,
            ("details", Some(p)) => self.focus_program(&p.id),
            ("batch", _) => {
                self.list.checked = self.inv.programs.iter().filter(|p| ["VLC", "7-Zip", "WinRAR", "Free PDF"].iter().any(|n| p.name.contains(n))).map(|p| p.id.clone()).collect();
                self.start_batch();
            }
            ("wizard-prepare" | "wizard-run" | "wizard-run-done", Some(p)) => self.start_wizard(p, Mode::Normal),
            ("wizard-look", Some(p)) => self.start_wizard(p, Mode::Look),
            ("wizard" | "wizard-done", Some(p)) => self.start_wizard(p, Mode::Forced),
            _ => {}
        }
    }
}

impl eframe::App for RaizApp {
    fn logic(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        // Un clic es un clic aunque se tarde en soltar, como en todo Windows (y aunque el equipo
        // vaya tan lento que pase un segundo entre dos imágenes). Con el dedo, mantener abre el menú.
        let hold = if ctx.input(|i| i.any_touches()) { 0.8 } else { f64::INFINITY };
        if ctx.options(|o| o.input_options.max_click_duration) != hold {
            ctx.options_mut(|o| o.input_options.max_click_duration = hold);
        }
        self.poll(ctx);
        self.sync_settings(ctx);
        // Al volver a la ventana: puede venir de encender la protección del sistema.
        let front = ctx.input(|i| i.focused);
        if front && !self.front {
            crate::worker::look_restore_points(self.engine.clone(), self.tx.clone());
        }
        self.front = front;
        let dark = ctx.global_style().visuals.dark_mode;
        if self.title_bar != Some(dark) {
            self.title_bar = Some(dark);
            let p = Palette::get(dark);
            crate::sys::title_bar(frame, p.panel, p.text, dark);
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close && self.busy() && crate::crash::smoke_test().is_none() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm = Some(Confirm::Close);
        }
        let done = crate::crash::on_frame(|| {
            format!("{} programas, {} medidos, {} iconos, {} entradas guardadas.", self.inv.programs.len(), self.inv.sized.len(), self.inv.icons.len(), self.records.len())
        });
        if done {
            self.allow_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if crate::crash::smoke_test().is_some() {
            // La prueba automática necesita fotogramas aunque no haya nada que pintar.
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        ui.set_min_size(ui.available_size());
        #[cfg(debug_assertions)]
        if self.shot.as_deref() == Some("gallery") {
            return crate::views::gallery::ui(ui);
        }
        self.shortcuts(&ctx);
        if self.wizard.is_some() {
            self.ui_wizard(ui);
        } else if self.batch.is_some() {
            self.ui_batch(ui);
        } else {
            self.sidebar(ui);
            CentralPanel::default().frame(Frame::new().fill(Palette::of(ui).bg)).show(ui, |ui| match self.page {
                Page::Home => self.ui_home(ui),
                Page::Programs => self.ui_programs(ui),
                Page::Cleanup => self.ui_cleanup(ui),
                Page::Startup => self.ui_startup(ui),
                Page::History => self.ui_history(ui),
                Page::Settings => self.ui_settings(ui),
            });
            self.drop_ui(&ctx);
        }
        self.confirm_ui(&ctx);
        self.hunter_ui(&ctx);
        self.toasts_ui(&ctx);
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        Palette::get(visuals.dark_mode).bg.to_normalized_gamma_f32()
    }
}

// ---------------------------------------------------------------- piezas

/// El icono al tamaño en que se va a pintar. `None` si los datos no cuadran: egui exige
/// exactamente ancho × alto × 4 bytes.
fn scaled_icon(ctx: &Context, img: &IconImage) -> Option<egui::ColorImage> {
    let (w, h) = (img.width, img.height);
    if !(1..=1024).contains(&w) || !(1..=1024).contains(&h) || img.rgba.len() as u64 != u64::from(w) * u64::from(h) * 4 {
        return None;
    }
    let want = (32.0 * ctx.pixels_per_point()).round() as u32;
    let buf = image::RgbaImage::from_raw(w, h, img.rgba.clone())?;
    let buf = if w > want + want / 4 { image::imageops::resize(&buf, want, (h * want / w).max(1), image::imageops::FilterType::Lanczos3) } else { buf };
    Some(egui::ColorImage::from_rgba_unmultiplied([buf.width() as usize, buf.height() as usize], buf.as_raw()))
}

/// La planta de Raíz, su línea de tierra y el nombre.
fn brand(ui: &mut Ui, narrow: bool) {
    let (p, s) = (Palette::of(ui), Soil::of(ui));
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Heading, true, "Raíz"));
    let f = kit::feather(ui);
    let x = if narrow { rect.center().x } else { rect.left() + 22.0 };
    let foot = pos2(x, rect.top() + 28.0);
    let mut m = Mesh::default();
    logo(&mut m, foot, 1.0, &s, f);
    ui.painter().add(Shape::mesh(m));
    if !narrow {
        ui.painter().text(pos2(rect.left() + 48.0, rect.center().y), Align2::LEFT_CENTER, "Raíz", theme::display(27.0), p.text);
    }
}

/// El signo de Raíz: dos hojas y tres raíces.
pub fn logo(m: &mut Mesh, foot: Pos2, scale: f32, s: &Soil, f: f32) {
    use crate::garden::{Leaf, leaf, ribbon};
    let v = |x: f32, y: f32| foot + vec2(x, y) * scale;
    let curve = |a: Pos2, b: Pos2, c: Pos2| -> Vec<Pos2> {
        (0..=14)
            .map(|i| {
                let t = i as f32 / 14.0;
                let (p, q) = (a + (b - a) * t, b + (c - b) * t);
                p + (q - p) * t
            })
            .collect()
    };
    let taper = |w: f32| move |i: usize| w * scale * (1.0 - i as f32 / 14.0 * 0.72);
    for (b, c, w) in [(v(0.5, 8.0), v(-0.5, 17.5), 1.9), (v(-3.5, 4.5), v(-9.5, 13.0), 1.5), (v(3.5, 4.5), v(9.5, 11.5), 1.5)] {
        ribbon(m, &curve(v(0.0, -1.0), b, c), taper(w), |_| s.root, f);
    }
    ribbon(m, &curve(v(0.0, 1.0), v(0.3, -6.0), v(0.0, -12.0)), |i| (1.6 - i as f32 * 0.03) * scale, |_| s.stem, f);
    let blade = |len: f32, width: f32, bend: f32, light, shade| Leaf { len: len * scale, width: width * scale, bend, light, shade, blade: false };
    leaf(m, v(0.0, -9.0), vec2(0.64, -0.77), blade(15.0, 7.6, 0.22, s.leaf_light, s.leaf), f);
    leaf(m, v(0.0, -6.0), vec2(-0.78, -0.63), blade(12.5, 6.6, -0.22, s.leaf, s.leaf_light), f);
}

fn nav_item(ui: &mut Ui, icon: &'static str, label: &str, badge: Option<&str>, n: usize, selected: bool, narrow: bool) -> egui::Response {
    let p = Palette::of(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Tab, true, selected, badge.map_or_else(|| label.to_string(), |b| format!("{label}, {b}"))));
    let t = ui.ctx().animate_bool_with_time(resp.id, resp.hovered() || resp.has_focus(), ui.style().animation_time);
    let on = ui.ctx().animate_bool_with_time(resp.id.with("on"), selected, ui.style().animation_time);
    let painter = ui.painter();
    painter.rect_filled(rect, 11, p.card.gamma_multiply(t * (1.0 - on)));
    painter.rect_filled(rect, 11, p.card_hover.gamma_multiply(on));
    let color = p.dim.lerp_to_gamma(p.text, t.max(on));
    let glyph = if selected { theme::icon_fill(20.0) } else { theme::icon(20.0) };
    let ix = if narrow { rect.center().x } else { rect.left() + 22.0 };
    painter.text(pos2(ix, rect.center().y), Align2::CENTER_CENTER, icon, glyph, if selected { p.accent } else { color });
    if !narrow {
        painter.text(pos2(rect.left() + 42.0, rect.center().y), Align2::LEFT_CENTER, label, theme::strong(14.5), color);
        if let Some(b) = badge {
            painter.text(pos2(rect.right() - 12.0, rect.center().y), Align2::RIGHT_CENTER, b, theme::body(12.5), if selected { p.dim } else { p.faint });
        }
    } else if badge.is_some() {
        painter.circle_filled(rect.right_top() + vec2(-9.0, 10.0), 3.5, p.accent);
    }
    if resp.has_focus() {
        painter.rect_stroke(rect, 11, Stroke::new(2.0, p.info), StrokeKind::Inside);
    }
    let tip = if narrow { format!("{label}  ·  Ctrl+{n}") } else { format!("Ctrl+{n}") };
    resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip)
}

/// Aviso fijo al pie de la barra lateral. Solo es un botón (y parada del tabulador) si hace algo.
#[allow(clippy::too_many_arguments)]
fn side_note(ui: &mut Ui, icon: &'static str, color: Color32, label: &str, tip: &str, narrow: bool, button: bool) -> egui::Response {
    let p = Palette::of(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), if button { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| WidgetInfo::labeled(if button { Role::Button } else { Role::Label }, true, format!("{label}. {tip}")));
    ui.painter().rect_filled(rect, 11, p.soft(color));
    let ix = if narrow { rect.center().x } else { rect.left() + 21.0 };
    ui.painter().text(pos2(ix, rect.center().y), Align2::CENTER_CENTER, icon, theme::icon(18.0), color);
    if !narrow {
        kit::text_fit(ui.painter(), pos2(rect.left() + 40.0, rect.center().y), Align2::LEFT_CENTER, label, theme::strong(13.5), color, rect.width() - 50.0);
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(rect, 11, Stroke::new(2.0, p.info), StrokeKind::Inside);
    }
    resp.on_hover_text(tip)
}
