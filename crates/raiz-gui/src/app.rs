//! Estado de la aplicación, cabecera, pestañas y avisos.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::Instant;

use egui::{Align, Align2, Color32, Context, Frame, Layout, Margin, Panel, RichText, Stroke, TextureHandle, TextureOptions, Ui, vec2};
use raiz_core::model::*;
use raiz_core::quarantine::Record;
use raiz_core::Engine;

use crate::i18n::{Key, Lang, fmt_size, t, tf};
use crate::settings::Settings;
use crate::theme::{self, Palette};
use crate::views::batch::BatchState;
use crate::views::wizard::Wizard;
use crate::widgets;
use crate::worker::{self, Msg, QOp, Tx};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Programs,
    Quarantine,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    All,
    Programs,
    Store,
    Autostart,
    Unused,
    Broken,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sort {
    Size,
    Name,
    LastUsed,
    Installed,
}

pub struct Hunter {
    pub cancel: Arc<AtomicBool>,
    pub started: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Error,
}

pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    pub until: f64,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Confirm {
    BatchStart,
    QuarantineAll,
    QuarantineOne { id: String, name: String },
}

pub struct RaizApp {
    pub engine: Engine,
    pub tx: Tx,
    rx: Receiver<Msg>,
    pub settings: Settings,
    saved_settings: Settings,
    applied_theme: crate::settings::ThemePref,
    pub lang: Lang,
    pub tab: Tab,
    pub is_admin: bool,
    pub logo: TextureHandle,
    // inventario
    pub programs: Vec<Program>,
    pub stats: HashMap<String, ProgramStats>,
    pub icons: HashMap<String, TextureHandle>,
    pub loading: bool,
    pub store_loading: bool,
    pub max_size: u64,
    // lista
    pub query: String,
    pub filter: Filter,
    pub sort: Sort,
    pub view: Vec<usize>,
    pub view_dirty: bool,
    pub selected: Option<String>,
    pub checked: HashSet<String>,
    pub scroll_to: Option<usize>,
    pub hunter: Option<Hunter>,
    // flujos
    pub wizard: Option<Wizard>,
    pub wiz_counter: u64,
    pub batch: Option<BatchState>,
    pub confirm: Option<Confirm>,
    // cuarentena
    pub records: Vec<Record>,
    pub records_loaded: bool,
    // avisos
    pub toasts: Vec<Toast>,
    pub shot: Option<String>,
}

impl RaizApp {
    pub fn new(cc: &eframe::CreationContext<'_>, engine: Engine) -> Self {
        let settings = Settings::load();
        cc.egui_ctx.set_fonts(theme::fonts());
        theme::apply(&cc.egui_ctx, settings.theme);
        let lang = Lang::resolve(settings.language);
        let (tx, rx) = mpsc::channel();
        let tx = Tx::new(tx, cc.egui_ctx.clone());
        let logo = load_logo(&cc.egui_ctx);
        let shot = std::env::var("RAIZ_SCREENSHOT_VIEW").ok().filter(|s| !s.is_empty());
        let app = Self {
            engine: engine.clone(),
            tx: tx.clone(),
            rx,
            saved_settings: settings.clone(),
            applied_theme: settings.theme,
            settings,
            lang,
            tab: Tab::Programs,
            is_admin: crate::sys::is_admin(),
            logo,
            programs: Vec::new(),
            stats: HashMap::new(),
            icons: HashMap::new(),
            loading: true,
            store_loading: true,
            max_size: 0,
            query: String::new(),
            filter: Filter::All,
            sort: Sort::Size,
            view: Vec::new(),
            view_dirty: true,
            selected: None,
            checked: HashSet::new(),
            scroll_to: None,
            hunter: None,
            wizard: None,
            wiz_counter: 0,
            batch: None,
            confirm: None,
            records: Vec::new(),
            records_loaded: false,
            toasts: Vec::new(),
            shot,
        };
        worker::startup(engine, tx, app.settings.quarantine_days);
        app
    }

    pub fn toast(&mut self, ctx: &Context, kind: ToastKind, text: impl Into<String>) {
        let now = ctx.input(|i| i.time);
        self.toasts.push(Toast { text: text.into(), kind, until: now + if kind == ToastKind::Error { 8.0 } else { 4.5 } });
        ctx.request_repaint();
    }

    pub fn reload_inventory(&mut self) {
        self.programs.clear();
        self.stats.clear();
        self.icons.clear();
        self.view.clear();
        self.view_dirty = true;
        self.loading = true;
        self.store_loading = true;
        self.max_size = 0;
        worker::startup(self.engine.clone(), self.tx.clone(), self.settings.quarantine_days);
    }

    pub fn program_by_id(&self, id: &str) -> Option<&Program> {
        self.programs.iter().find(|p| p.id == id)
    }

    pub fn quarantine_count(&self) -> usize {
        self.records.iter().filter(|r| !r.restored && !r.permanent).count()
    }

    // ------------------------------------------------------------ mensajes

    fn poll(&mut self, ctx: &Context) {
        while let Ok(msg) = self.rx.try_recv() {
            self.handle(ctx, msg);
        }
    }

    fn handle(&mut self, ctx: &Context, msg: Msg) {
        match msg {
            Msg::Programs(mut list) => {
                crate::crash::log(&format!("Inventario: {} programas.", list.len()));
                if self.shot.is_some() && list.is_empty() {
                    let (progs, stats) = crate::sample::programs();
                    list = progs;
                    self.stats = stats;
                }
                let for_shot = self.shot.is_some().then(|| list.clone());
                self.programs = list;
                self.loading = false;
                if let Some(l) = for_shot {
                    self.apply_shot(&l);
                }
                self.view_dirty = true;
                self.recompute_max();
            }
            Msg::StorePrograms(list) => {
                self.store_loading = false;
                let known: HashSet<String> = self.programs.iter().map(|p| p.id.clone()).collect();
                self.programs.extend(list.into_iter().filter(|p| !known.contains(&p.id)));
                self.view_dirty = true;
            }
            Msg::Records(r) => {
                self.records = if self.shot.is_some() && r.is_empty() { crate::sample::records() } else { r };
                self.records_loaded = true;
            }
            Msg::Stats(id, st) => {
                self.stats.insert(id, *st);
                self.view_dirty = true;
                self.recompute_max();
            }
            Msg::Icon(id, img) => {
                // egui exige exactamente ancho × alto × 4 bytes; un icono raro se ignora.
                let (w, h) = (img.width as u64, img.height as u64);
                let ok = (1..=1024).contains(&w) && (1..=1024).contains(&h) && img.rgba.len() as u64 == w * h * 4;
                if ok {
                    let ci = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &img.rgba);
                    let tex = ctx.load_texture(format!("icon:{id}"), ci, TextureOptions::LINEAR);
                    self.icons.insert(id, tex);
                }
            }
            Msg::Hunted { program, picked } => {
                self.hunter = None;
                match program {
                    Some(id) => self.focus_program(&id),
                    None if picked => {
                        let m = t(self.lang, Key::HunterNone);
                        self.toast(ctx, ToastKind::Error, m);
                    }
                    None => {}
                }
            }
            Msg::Dropped(id) => match id {
                Some(id) => self.focus_program(&id),
                None => {
                    let m = t(self.lang, Key::DropNotFound);
                    self.toast(ctx, ToastKind::Error, m);
                }
            },
            Msg::Wiz(wid, m) => self.on_wiz_msg(ctx, wid, m),
            Msg::Batch(bid, m) => self.on_batch_msg(bid, m),
            Msg::Quarantine(op) => self.on_quarantine_op(ctx, op),
        }
    }

    fn recompute_max(&mut self) {
        self.max_size = self.stats.values().filter_map(|s| s.size_bytes).max().unwrap_or(0);
    }

    /// Selecciona un programa y se asegura de que se vea en la lista.
    pub fn focus_program(&mut self, id: &str) {
        self.tab = Tab::Programs;
        self.filter = Filter::All;
        self.query.clear();
        self.selected = Some(id.to_string());
        self.view_dirty = true;
        self.recompute_view();
        if let Some(pos) = self.view.iter().position(|&i| self.programs.get(i).is_some_and(|p| p.id == id)) {
            self.scroll_to = Some(pos);
        }
    }

    fn on_quarantine_op(&mut self, ctx: &Context, op: QOp) {
        let lang = self.lang;
        match op {
            QOp::Restored { name, result } => match result {
                Ok(rep) => {
                    let msg = tf(lang, Key::QToastRestored, &[&name]);
                    self.toast(ctx, ToastKind::Info, msg);
                    if rep.needs_reboot {
                        self.toast(ctx, ToastKind::Info, t(lang, Key::NeedsReboot));
                    }
                    if !rep.failed.is_empty() {
                        let first = rep.failed.iter().map(|(a, b)| format!("{a}: {b}")).next().unwrap_or_default();
                        self.toast(ctx, ToastKind::Error, first);
                    }
                    self.reload_inventory();
                }
                Err(e) => self.toast(ctx, ToastKind::Error, e),
            },
            QOp::Deleted { name, result } => match result {
                Ok(b) => {
                    let msg = tf(lang, Key::QToastEmptied, &[&name, &fmt_size(lang, b)]);
                    self.toast(ctx, ToastKind::Info, msg);
                }
                Err(e) => self.toast(ctx, ToastKind::Error, e),
            },
            QOp::AllDeleted(result) => match result {
                Ok(b) => {
                    let msg = tf(lang, Key::QToastAllEmptied, &[&fmt_size(lang, b)]);
                    self.toast(ctx, ToastKind::Info, msg);
                }
                Err(e) => self.toast(ctx, ToastKind::Error, e),
            },
        }
    }

    // ------------------------------------------------------------ interfaz

    fn header(&mut self, ui: &mut Ui) {
        let p = Palette::of(ui);
        let lang = self.lang;
        let panel = Panel::top("header")
            .frame(Frame::new().fill(p.panel).inner_margin(Margin { left: 22, right: 22, top: 10, bottom: 6 }))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    ui.add(egui::Image::new(&self.logo).fit_to_exact_size(vec2(44.0, 44.0)));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.label(RichText::new("Raíz").size(24.0).color(p.text).strong());
                        ui.label(RichText::new(t(lang, Key::Subtitle)).size(12.5).color(p.dim));
                    });
                    ui.add_space(26.0);
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let busy = self.wizard.is_some() || self.batch.is_some();
                    let count = self.quarantine_count();
                    for (tab, key, cnt) in [
                        (Tab::Programs, Key::TabPrograms, None),
                        (Tab::Quarantine, Key::TabQuarantine, Some(count)),
                        (Tab::Settings, Key::TabSettings, None),
                    ] {
                        if widgets::tab(ui, &p, t(lang, key), cnt, self.tab == tab).clicked() && !busy {
                            self.tab = tab;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.engine.is_demo() {
                            widgets::badge(ui, t(lang, Key::DemoBadge), p.accent).on_hover_text(t(lang, Key::DemoTip));
                        }
                        if !self.is_admin {
                            widgets::badge(ui, t(lang, Key::NoAdmin), p.warn).on_hover_text(t(lang, Key::NoAdminTip));
                        }
                    });
                });
            });
        let r = panel.response.rect;
        ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, p.border));
    }

    fn toasts_ui(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        self.toasts.retain(|t| t.until > now);
        if self.toasts.is_empty() {
            return;
        }
        let dark = ctx.global_style().visuals.dark_mode;
        let p = if dark { Palette::dark() } else { Palette::light() };
        let mut dismiss = None;
        egui::Area::new(egui::Id::unique("toasts"))
            .order(egui::Order::Tooltip)
            .anchor(Align2::RIGHT_BOTTOM, vec2(-20.0, -20.0))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                for (i, toast) in self.toasts.iter().enumerate() {
                    let color = if toast.kind == ToastKind::Error { p.danger } else { p.accent };
                    let resp = Frame::new()
                        .fill(p.card)
                        .stroke(Stroke::new(1.0, color.gamma_multiply(0.6)))
                        .corner_radius(10)
                        .inner_margin(Margin::symmetric(14, 11))
                        .shadow(egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(90) })
                        .show(ui, |ui| {
                            ui.set_max_width(380.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 10.0;
                                let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), egui::Sense::hover());
                                ui.painter().circle_filled(r.center(), 4.0, color);
                                ui.add(egui::Label::new(RichText::new(&toast.text).color(p.text)).wrap());
                            });
                        })
                        .response
                        .interact(egui::Sense::click());
                    if resp.clicked() {
                        dismiss = Some(i);
                    }
                }
            });
        if let Some(i) = dismiss {
            self.toasts.remove(i);
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
    }

    /// Cambios en ajustes: aplicar tema e idioma y guardar (sin escribir mientras se arrastra el control).
    fn sync_settings(&mut self, ctx: &Context) {
        if self.settings == self.saved_settings {
            return;
        }
        if self.settings.theme != self.applied_theme {
            theme::apply(ctx, self.settings.theme);
            self.applied_theme = self.settings.theme;
        }
        self.lang = Lang::resolve(self.settings.language);
        self.settings.quarantine_days = self.settings.quarantine_days.clamp(1, 90);
        if !ctx.input(|i| i.pointer.any_down()) {
            self.settings.save();
            self.saved_settings = self.settings.clone();
        }
    }
}

impl eframe::App for RaizApp {
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.poll(ctx);
        self.sync_settings(ctx);
        let done = crate::crash::on_frame(|| {
            format!(
                "{} programas, {} con estadísticas, {} iconos, {} entradas de cuarentena.",
                self.programs.len(),
                self.stats.len(),
                self.icons.len(),
                self.records.len()
            )
        });
        if done {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if crate::crash::smoke_test().is_some() {
            // La prueba automática necesita fotogramas aunque no haya nada que pintar.
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        ui.set_min_size(ui.available_size());
        #[cfg(debug_assertions)]
        if self.shot.as_deref() == Some("gallery") {
            return crate::views::gallery::ui(ui);
        }
        self.header(ui);
        let in_flow = self.wizard.is_some() || self.batch.is_some();
        if self.wizard.is_some() {
            self.ui_wizard(ui);
        } else if self.batch.is_some() {
            self.ui_batch(ui);
        } else {
            match self.tab {
                Tab::Programs => self.ui_programs(ui),
                Tab::Quarantine => self.ui_quarantine(ui),
                Tab::Settings => self.ui_settings(ui),
            }
        }
        self.ui_confirm(&ctx);
        if !in_flow && self.tab == Tab::Programs {
            self.ui_drop_overlay(&ctx);
        }
        self.ui_hunter(&ctx);
        self.toasts_ui(&ctx);
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        let p = if visuals.dark_mode { Palette::dark() } else { Palette::light() };
        p.bg.to_normalized_gamma_f32()
    }
}

fn load_logo(ctx: &Context) -> TextureHandle {
    let img = image::load_from_memory_with_format(crate::LOGO_PNG, image::ImageFormat::Png)
        .map(|i| i.to_rgba8())
        .unwrap_or_else(|_| image::RgbaImage::new(1, 1));
    let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
    ctx.load_texture("logo", ci, TextureOptions::LINEAR)
}

/// Diálogos de confirmación (lote, vaciar cuarentena).
impl RaizApp {
    pub fn ui_confirm(&mut self, ctx: &Context) {
        let Some(confirm) = self.confirm.clone() else { return };
        let lang = self.lang;
        let dark = ctx.global_style().visuals.dark_mode;
        let p = if dark { Palette::dark() } else { Palette::light() };
        let (title, body, ok_label, danger) = match &confirm {
            Confirm::BatchStart => (
                tf(lang, Key::BatchConfirmTitle, &[&self.checked.len()]),
                t(lang, Key::BatchConfirmBody).to_string(),
                t(lang, Key::BatchStart),
                false,
            ),
            Confirm::QuarantineAll => (t(lang, Key::QConfirmAllTitle).to_string(), t(lang, Key::QConfirmAllBody).to_string(), t(lang, Key::QEmptyAll), true),
            Confirm::QuarantineOne { name, .. } => (tf(lang, Key::QConfirmOneTitle, &[name]), t(lang, Key::QConfirmOneBody).to_string(), t(lang, Key::QDelete), true),
        };
        let mut result: Option<bool> = None;
        let modal = egui::Modal::new(egui::Id::unique("confirm_modal")).show(ctx, |ui| {
            ui.set_width(430.0);
            ui.label(RichText::new(title).size(19.0).color(p.text).strong());
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(body).color(p.dim)).wrap());
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                let style = if danger { widgets::BtnStyle::danger(&p) } else { widgets::BtnStyle::primary(&p) };
                if widgets::button(ui, ok_label, style, true).clicked() {
                    result = Some(true);
                }
                if widgets::button(ui, t(lang, Key::Cancel), widgets::BtnStyle::secondary(&p), true).clicked() {
                    result = Some(false);
                }
            });
        });
        if modal.should_close() && result.is_none() {
            result = Some(false);
        }
        match result {
            Some(true) => {
                self.confirm = None;
                match confirm {
                    Confirm::BatchStart => self.start_batch(),
                    Confirm::QuarantineAll => {
                        let ids = self.records.iter().map(|r| r.id.clone()).collect();
                        worker::q_delete_all(self.engine.clone(), self.tx.clone(), ids);
                    }
                    Confirm::QuarantineOne { id, name } => worker::q_delete(self.engine.clone(), self.tx.clone(), id, name),
                }
            }
            Some(false) => self.confirm = None,
            None => {}
        }
    }

    /// Abre directamente una vista (solo para capturas de pantalla).
    pub fn apply_shot(&mut self, list: &[Program]) {
        let Some(view) = self.shot.clone() else { return };
        let want = std::env::var("RAIZ_SCREENSHOT_PROGRAM").unwrap_or_else(|_| "Firefox".into()).to_lowercase();
        let pick = list.iter().find(|p| p.name.to_lowercase().contains(&want)).or(list.first()).cloned();
        match view.as_str() {
            "quarantine" => self.tab = Tab::Quarantine,
            "settings" => self.tab = Tab::Settings,
            "batch" => {
                self.checked = list.iter().take(3).map(|p| p.id.clone()).collect();
                self.start_batch();
            }
            "wizard-prepare" | "wizard-run" | "wizard-run-done" => {
                if let Some(p) = pick {
                    self.start_wizard(p, false);
                }
            }
            "wizard" | "wizard-done" => {
                if let Some(p) = pick {
                    self.start_wizard(p, true);
                }
            }
            _ => {
                self.selected = pick.map(|p| p.id);
            }
        }
    }
}
