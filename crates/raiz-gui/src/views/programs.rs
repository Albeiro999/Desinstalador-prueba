//! Programas: la lista completa, con filtros, orden y la ficha del que está elegido.

use std::collections::HashSet;

use egui::accesskit::SortDirection;
use egui::epaint::Mesh;
use egui::{Align, Align2, CentralPanel, Color32, CursorIcon, EventFilter, FocusDirection, Frame, Id, Key, Layout, Margin, Modifiers, Panel, Pos2, Rect, Response, RichText, Role, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use raiz_core::model::Program;

use crate::app::{Confirm, Inventory, RaizApp, ToastKind, plant_seed};
use crate::garden::{Ground, Plant, Roots};
use crate::i18n::{Lang, fmt_ago, fmt_date, fmt_size, installer_label};
use crate::kit::{Look, Tick};
use crate::theme::{self, Palette, Soil};
use crate::views::wizard::Mode;
use crate::{icons, kit, worker};

const ROW: f32 = 58.0;
const DETAILS: f32 = 332.0;
/// Alto de la barra de los marcados.
pub const BAR: f32 = 66.0;
const BIG: u64 = 1 << 30;
const NEW_DAYS: i64 = 30;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Filter {
    #[default]
    All,
    Idle,
    Big,
    New,
    Store,
    Broken,
    Components,
}

impl Filter {
    const ALL: [Filter; 7] = [Filter::All, Filter::Idle, Filter::Big, Filter::New, Filter::Store, Filter::Broken, Filter::Components];

    fn label(self, lang: Lang) -> &'static str {
        match self {
            Filter::All => lang.pick("Todos", "All"),
            Filter::Idle => lang.pick("Sin usar", "Not in use"),
            Filter::Big => lang.pick("Más de 1 GB", "Over 1 GB"),
            Filter::New => lang.pick("Recién instalados", "Just installed"),
            Filter::Store => lang.pick("De la Store", "From the Store"),
            Filter::Broken => lang.pick("Se desinstalan mal", "Hard to uninstall"),
            Filter::Components => lang.pick("Componentes", "Components"),
        }
    }

    fn matches(self, inv: &Inventory, p: &Program, components: bool) -> bool {
        match self {
            Filter::Components => p.is_runtime,
            _ if p.is_runtime && !components => false,
            Filter::All => true,
            Filter::Idle => inv.idle(p),
            Filter::Big => inv.size(p).is_some_and(|b| b >= BIG),
            Filter::New => p.install_date.is_some_and(|d| (0..=NEW_DAYS).contains(&(chrono::Local::now().date_naive() - d).num_days())),
            Filter::Store => p.is_store(),
            Filter::Broken => p.is_broken,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Sort {
    Name,
    #[default]
    Size,
    Used,
    Installed,
}

/// De qué depende el orden de la lista.
#[derive(Clone, PartialEq)]
struct OrderKey {
    query: String,
    filter: Filter,
    sort: Sort,
    flip: bool,
    components: bool,
}

#[derive(Default)]
pub struct ListState {
    pub query: String,
    filter: Filter,
    sort: Sort,
    /// Orden contrario al natural de la columna.
    flip: bool,
    pub checked: HashSet<String>,
    selected: Option<String>,
    /// Ids en el orden en que se ven.
    order: Vec<String>,
    counts: [usize; 7],
    made: Option<(OrderKey, u64, bool)>,
    made_at: f64,
    over: bool,
    pub want_search: bool,
    want_focus: bool,
    /// Se está moviendo con el teclado: solo entonces se enseña el foco.
    keys: bool,
    scroll_to: bool,
}

/// ¿Se llama así, o lo hace alguien que se llama así? `query` ya viene sin tildes ni mayúsculas.
fn named(p: &Program, query: &str) -> bool {
    fold(&p.name).contains(query) || p.publisher.as_deref().is_some_and(|x| fold(x).contains(query))
}

impl ListState {
    /// Elige un programa quitando lo que pueda esconderlo.
    pub fn focus(&mut self, id: &str) {
        self.query.clear();
        self.filter = Filter::All;
        self.selected = Some(id.to_string());
        self.scroll_to = true;
        self.want_focus = true;
        self.made = None;
    }

    pub fn show(&mut self, filter: Filter) {
        self.query.clear();
        self.filter = filter;
        self.selected = None;
    }

    /// Rehace el orden. Mientras llegan medidas espera a que el ratón no esté encima: las filas
    /// no se mueven debajo del cursor.
    fn arrange(&mut self, inv: &Inventory, components: bool, now: f64) {
        let key = OrderKey { query: fold(&self.query), filter: self.filter, sort: self.sort, flip: self.flip, components };
        let stale = match &self.made {
            None => true,
            Some((k, ..)) if *k != key => true,
            Some((_, rev, measuring)) => *rev != inv.revision && (*measuring != inv.measuring || (now - self.made_at > 0.8 && !self.over)),
        };
        let gone = || self.order.iter().any(|id| inv.get(id).is_none());
        if !stale && !(self.made.as_ref().is_some_and(|m| m.1 != inv.revision) && gone()) {
            return;
        }
        for (n, f) in self.counts.iter_mut().zip(Filter::ALL) {
            *n = inv.programs.iter().filter(|p| f.matches(inv, p, components)).count();
        }
        let mut v: Vec<&Program> = inv.programs.iter().filter(|p| self.filter.matches(inv, p, components) && (key.query.is_empty() || named(p, &key.query))).collect();
        v.sort_by_cached_key(|p| fold(&p.name));
        let used = |p: &Program| inv.stats.get(&p.id).and_then(|s| s.last_used);
        match self.sort {
            Sort::Name => {}
            Sort::Size => v.sort_by_key(|p| std::cmp::Reverse(inv.size(p))),
            // Los que hace más que no se usan, primero; los que no se sabe, al final.
            Sort::Used => v.sort_by_key(|p| (used(p).is_none(), used(p))),
            Sort::Installed => v.sort_by_key(|p| std::cmp::Reverse(p.install_date)),
        }
        if self.flip {
            // Lo desconocido se queda al final en los dos sentidos.
            let known = v.iter().filter(|p| match self.sort {
                Sort::Name => true,
                Sort::Size => inv.size(p).is_some(),
                Sort::Used => used(p).is_some(),
                Sort::Installed => p.install_date.is_some(),
            });
            let n = known.count();
            v[..n].reverse();
        }
        self.order = v.into_iter().map(|p| p.id.clone()).collect();
        self.made = Some((key, inv.revision, inv.measuring));
        self.made_at = now;
    }

    fn step(&mut self, by: isize) {
        let Some(last) = self.order.len().checked_sub(1) else { return };
        let at = self.selected.as_ref().and_then(|s| self.order.iter().position(|x| x == s));
        let to = match at {
            Some(i) => i.saturating_add_signed(by).min(last),
            None if by < 0 => last,
            None => 0,
        };
        self.selected = Some(self.order[to].clone());
        self.scroll_to = true;
    }
}

/// Minúsculas y sin tildes: «musica» encuentra «Música».
fn fold(s: &str) -> String {
    s.trim()
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

/// Lo que se pide desde la lista o la ficha.
enum Act {
    Uninstall(String),
    Look(String),
    Force(String),
    Folder(String),
    Web(String),
    Close,
}

/// Dónde empieza cada columna, según lo que quepa.
struct Cols {
    size: f32,
    used: Option<f32>,
    installed: Option<f32>,
    act: Option<f32>,
    /// Hasta dónde llega el nombre.
    name_to: f32,
}

impl Cols {
    /// Con la ficha abierta el botón está en ella: se deja ese sitio al nombre.
    fn new(r: Rect, card: bool) -> Self {
        let w = r.width();
        let mut x = r.right() - 14.0;
        let mut take = |on: bool, w: f32| {
            on.then(|| {
                x -= w;
                x
            })
        };
        let act = take(w > 560.0 && !card, 122.0);
        let installed = take(w > 850.0, 112.0);
        // Estrecha (letra grande): las columnas se juntan para que el nombre se lea.
        let tight = w < 640.0;
        let used = take(w > 470.0, if tight { 112.0 } else { 130.0 });
        let size = take(true, if tight { 100.0 } else { 128.0 }).unwrap_or_default();
        Cols { size, used, installed, act, name_to: size - 14.0 }
    }
}

impl RaizApp {
    pub(super) fn open_folder(&mut self, ctx: &egui::Context, dir: &str) {
        if self.engine.p.sys.show_in_explorer(dir).is_err() {
            self.toast(ctx, ToastKind::Error, self.lang.pick("No se pudo abrir la carpeta.", "The folder could not be opened."));
        }
    }

    pub fn ui_programs(&mut self, ui: &mut Ui) {
        let mut st = std::mem::take(&mut self.list);
        let act = self.programs_page(ui, &mut st);
        self.list = st;
        let ctx = ui.ctx().clone();
        let prog = |id: &str| self.inv.get(id).cloned();
        match act {
            Some(Act::Uninstall(id)) => {
                if let Some(p) = prog(&id) {
                    self.uninstall(p);
                }
            }
            Some(Act::Look(id)) => {
                if let Some(p) = prog(&id) {
                    self.start_wizard(p, Mode::Look);
                }
            }
            Some(Act::Force(id)) => {
                if let Some(p) = prog(&id) {
                    self.start_wizard(p, Mode::Forced);
                }
            }
            Some(Act::Folder(dir)) => self.open_folder(&ctx, &dir),
            Some(Act::Web(url)) => {
                if self.engine.p.sys.open_web(&url).is_err() {
                    self.toast(&ctx, ToastKind::Error, self.lang.pick("No se pudo abrir el navegador.", "The browser could not be opened."));
                }
            }
            Some(Act::Close) => self.list.selected = None,
            None => {}
        }
    }

    fn programs_page(&mut self, ui: &mut Ui, st: &mut ListState) -> Option<Act> {
        let p = Palette::of(ui);
        let mut act = None;
        st.arrange(&self.inv, self.settings.show_components, ui.input(|i| i.time));
        if st.selected.as_ref().is_some_and(|id| self.inv.loaded && self.inv.get(id).is_none()) {
            st.selected = None;
        }
        // Las zonas se reservan a mano y se añaden en el orden en que se ven, que es el del
        // tabulador: lista, ficha y barra de los marcados.
        let full = ui.available_rect_before_wrap();
        let cut = full.bottom() - if st.checked.is_empty() { 0.0 } else { BAR };
        let body = full.with_max_y(cut);
        let chosen = st.selected.as_ref().and_then(|id| self.inv.get(id)).cloned();
        // La ficha, al lado si cabe; si no, por encima de la lista.
        let beside = full.width() > 960.0;
        let card_w = if beside && chosen.is_some() { DETAILS } else { 0.0 };
        ui.scope_builder(egui::UiBuilder::new().max_rect(body.with_max_x(body.right() - card_w)), |ui| {
            CentralPanel::default().frame(Frame::new().fill(p.bg)).show(ui, |ui| {
                Frame::new().inner_margin(Margin { left: 28, right: 22, top: 22, bottom: 0 }).show(ui, |ui| {
                    self.programs_head(ui, st);
                    ui.add_space(12.0);
                    self.table(ui, st, &mut act);
                });
            });
        });
        if let Some(prog) = chosen.as_ref() {
            let rect = Rect::from_min_max(pos2(body.right() - DETAILS, body.top()), body.max);
            if !beside {
                // Tapa la lista: lo de debajo no recibe el ratón.
                ui.interact(rect, Id::unique("ficha-fondo"), Sense::click());
                ui.painter().add(kit::shadow(&p).as_shape(rect, 0));
            }
            ui.painter().rect_filled(rect, 0, p.panel);
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Min)), |ui| {
                ui.set_clip_rect(rect);
                self.details(ui, prog, &mut act);
            });
        }
        // ---- Barra de los marcados
        if !st.checked.is_empty() {
            ui.scope_builder(egui::UiBuilder::new().max_rect(full.with_min_y(cut)), |ui| self.ticked_bar(ui, st, &mut act));
        }
        let free = self.confirm.is_none() && !ui.memory(|m| m.focused().is_some_and(|f| f == search_id()));
        if free && st.selected.is_some() && ui.input(|i| i.key_pressed(Key::Escape)) {
            act = Some(Act::Close);
        }
        act
    }

    fn ticked_bar(&mut self, ui: &mut Ui, st: &mut ListState, act: &mut Option<Act>) {
        let (p, lang) = (Palette::of(ui), self.lang);
        Panel::bottom("marcados").exact_size(BAR).resizable(false).show_separator_line(false).frame(Frame::new().fill(p.panel).inner_margin(Margin::symmetric(28, 0))).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                let bytes = worker::sum_bytes(st.checked.iter().filter_map(|id| self.inv.get(id)).filter_map(|q| self.inv.size(q)));
                let n = lang.count(st.checked.len(), ("programa", "programas"), ("program", "programs"));
                ui.label(RichText::new(n).font(theme::strong(15.5)).color(p.text));
                ui.label(RichText::new(fmt_size(lang, bytes)).font(theme::body(15.0)).color(p.dim));
                let text = lang.fill("Desinstalar {}", "Uninstall {}", &[&st.checked.len()]);
                let go = kit::btn(&text).icon(icons::TRASH).primary();
                let clear = kit::btn(lang.pick("Desmarcar", "Clear")).ghost();
                // A la derecha, pero añadidos de izquierda a derecha.
                let room = go.measure(ui) + clear.measure(ui) + ui.spacing().item_spacing.x;
                ui.add_space((ui.available_width() - room).max(0.0));
                if clear.show(ui).clicked() {
                    st.checked.clear();
                }
                if go.show(ui).clicked() {
                    if st.checked.len() == 1 {
                        *act = st.checked.iter().next().cloned().map(Act::Uninstall);
                    } else {
                        self.confirm = Some(Confirm::BatchStart);
                    }
                }
            });
        });
    }

    fn programs_head(&mut self, ui: &mut Ui, st: &mut ListState) {
        let lang = self.lang;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                kit::title(ui, lang.pick("Programas", "Programs"), 27.0);
                let (done, all) = self.inv.progress();
                let bytes = worker::sum_bytes(self.inv.real().filter_map(|q| self.inv.size(q)));
                let sub = if !self.inv.loaded {
                    lang.pick("Mirando qué hay instalado…", "Looking at what is installed…").to_string()
                } else if self.inv.measuring && done < all {
                    lang.fill("Midiendo… {} de {}", "Measuring… {} of {}", &[&done, &all])
                } else {
                    lang.fill("{} · {}", "{} · {}", &[&lang.count(self.inv.real().count(), ("programa", "programas"), ("program", "programs")), &fmt_size(lang, bytes)])
                };
                kit::dim(ui, sub);
            });
            // Pegados a la derecha, pero de izquierda a derecha: así los recorre el tabulador.
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let rest = ui.available_width();
                let buttons = 2.0 * (34.0 + 6.0);
                let w = (rest - buttons - 12.0).clamp(150.0, 300.0);
                ui.add_space((rest - w - buttons).max(0.0));
                let r = kit::search(ui, search_id(), &mut st.query, lang.pick("Buscar", "Search"), lang.pick("Borrar la búsqueda", "Clear the search"), w);
                if std::mem::take(&mut st.want_search) {
                    r.request_focus();
                }
                if r.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown)) {
                    st.want_focus = true;
                    st.keys = true;
                    st.scroll_to = true;
                    if st.selected.is_none() {
                        st.step(1);
                    }
                }
                let tip = lang.pick("Señala una ventana y Raíz te dice de qué programa es", "Point at a window and Raíz tells you which program it belongs to");
                if kit::icon_btn(ui, icons::CROSSHAIR, tip, self.hunter.is_none() && self.inv.loaded).clicked() {
                    self.start_hunter();
                }
                if kit::icon_btn(ui, icons::ARROWS_CLOCKWISE, lang.pick("Volver a mirar (F5)", "Look again (F5)"), !self.inv.measuring).clicked() {
                    self.reload_inventory();
                }
            });
        });
        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            for (f, n) in Filter::ALL.into_iter().zip(st.counts) {
                // Un filtro vacío no aporta nada, salvo que sea el elegido.
                if (n > 0 || f == Filter::All || f == st.filter) && kit::chip(ui, f.label(lang), Some(n), st.filter == f).clicked() {
                    st.filter = f;
                }
            }
        });
    }

    fn table(&mut self, ui: &mut Ui, st: &mut ListState, act: &mut Option<Act>) {
        let (p, lang) = (Palette::of(ui), self.lang);
        let area = ui.available_rect_before_wrap();
        let card = st.selected.is_some();
        let cols = Cols::new(area, card);
        self.table_head(ui, st, &cols, &p);
        if st.order.is_empty() {
            return match (self.inv.loaded, st.query.is_empty()) {
                (false, _) => kit::waiting(ui, lang.pick("Mirando qué hay instalado…", "Looking at what is installed…")),
                (_, false) => {
                    let query = fold(&st.query);
                    let hits = |f: Filter| self.inv.programs.iter().filter(|q| f.matches(&self.inv, q, self.settings.show_components) && named(q, &query)).count();
                    // Puede estar, pero no en este filtro.
                    let Some((to, n)) = [Filter::All, Filter::Components].into_iter().map(|f| (f, hits(f))).find(|(_, n)| *n > 0) else {
                        // Las apps de la Store tardan más en llegar: puede ser una de ellas.
                        if !self.inv.complete {
                            return kit::waiting(ui, lang.pick("Mirando las apps de la Store…", "Looking at the Store apps…"));
                        }
                        return kit::empty(ui, "lupa", lang.pick("Nada con ese nombre", "Nothing with that name"), lang.pick("Prueba con otra palabra, o arrastra aquí el acceso directo del programa.", "Try another word, or drag the program's shortcut here."));
                    };
                    let text = lang.count(n, ("programa coincide", "programas coinciden"), ("program matches", "programs match"));
                    kit::empty(ui, "lupa", lang.pick("No está en este filtro", "Not in this filter"), &lang.fill("{} en «{}».", "{} in “{}”.", &[&text, &to.label(lang)]));
                    ui.vertical_centered(|ui| {
                        ui.add_space(14.0);
                        if kit::btn(&lang.fill("Ver en «{}»", "See in “{}”", &[&to.label(lang)])).show(ui).clicked() {
                            st.filter = to;
                        }
                    });
                }
                (_, true) if st.filter == Filter::Idle => {
                    let text = if !self.inv.usage_known() { lang.pick("Aún se está mirando cuándo se abrió cada uno.", "Still checking when each one was opened.") } else { lang.pick("Windows no recuerda ninguno que lleve meses sin abrirse.", "Windows does not remember any that has not been opened for months.") };
                    kit::empty(ui, "hoja", lang.pick("Nada olvidado", "Nothing forgotten"), text)
                }
                _ => kit::empty(ui, "vacio", lang.pick("Aquí no hay nada", "Nothing here"), lang.pick("Prueba con otro filtro.", "Try another filter.")),
            };
        }

        // Un solo elemento con foco para toda la lista: se recorre con las flechas.
        let id = Id::unique("lista");
        let view = ui.available_rect_before_wrap();
        let list = ui.interact(view, id, Sense::focusable_noninteractive());
        let place = st.selected.as_ref().and_then(|s| st.order.iter().position(|x| x == s));
        list.widget_info(|| {
            let now = place.and_then(|i| Some((i, self.inv.get(st.order.get(i)?)?)));
            let text = now.map_or_else(|| lang.pick("Programas", "Programs").to_string(), |(i, q)| format!("{}, {}", self.spoken(q, st.checked.contains(&q.id)), lang.fill("{} de {}", "{} of {}", &[&(i + 1), &st.order.len()])));
            WidgetInfo::labeled(Role::List, true, text)
        });
        kit::described(&list, lang.pick("Flechas para moverse, Espacio para marcar, Intro para desinstalar.", "Arrows to move, Space to tick, Enter to uninstall."));
        if std::mem::take(&mut st.want_focus) {
            list.request_focus();
        }
        // Con Tab o Mayús+Tab (que llega un fotograma más tarde): se enseña dónde se está.
        if list.gained_focus() && ui.memory(|m| matches!(m.focused_via(), Some(FocusDirection::Next | FocusDirection::Previous))) {
            st.keys = true;
            st.scroll_to = true;
        }
        let ring = list.has_focus() && st.keys;
        if list.has_focus() {
            ui.memory_mut(|m| m.set_focus_lock_filter(id, EventFilter { vertical_arrows: true, ..Default::default() }));
            self.list_keys(ui, st, (view.height() / ROW) as isize, act);
        }

        let biggest = st.order.iter().filter_map(|id| self.inv.get(id)).filter_map(|q| self.inv.size(q)).max().unwrap_or(1).max(1);
        let mut scroll = ScrollArea::vertical().id_salt("filas").auto_shrink([false, false]);
        if std::mem::take(&mut st.scroll_to)
            && let Some(i) = st.selected.as_ref().and_then(|s| st.order.iter().position(|x| x == s)) {
            let top = i as f32 * ROW;
            let offset = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
            if top < offset {
                scroll = scroll.vertical_scroll_offset((top - ROW * 0.5).max(0.0));
            } else if top + ROW > offset + view.height() {
                scroll = scroll.vertical_scroll_offset(top + ROW * 1.5 - view.height());
            }
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let order = std::mem::take(&mut st.order);
        let out = scroll.show_rows(ui, ROW, order.len(), |ui, range| {
            for pid in &order[range] {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                if let Some(q) = self.inv.get(pid) {
                    let cols = Cols::new(Rect::from_x_y_ranges(area.x_range(), rect.y_range()), card);
                    self.row(ui, st, q, rect, &cols, biggest, ring, act);
                }
            }
        });
        st.order = order;
        ui.data_mut(|d| d.insert_temp(id, out.state.clamped_offset().y));
        st.over = ui.rect_contains_pointer(view);
        // Sin ninguno elegido no hay fila que rodear: se rodea la lista.
        if list.has_focus() && st.selected.as_ref().is_none_or(|s| !st.order.contains(s)) {
            ui.painter().rect_stroke(view.with_max_x(view.right() - 6.0), 12, Stroke::new(2.0, p.info), StrokeKind::Inside);
        }
        // La lista se difumina al llegar a la barra de abajo.
        if out.state.clamped_offset().y + view.height() < out.content_size.y - 4.0 {
            fade(ui, Rect::from_min_max(pos2(view.left() - 6.0, view.bottom() - 26.0), pos2(view.right(), view.bottom())), p.bg);
        }
    }

    fn list_keys(&mut self, ui: &mut Ui, st: &mut ListState, page: isize, act: &mut Option<Act>) {
        for (key, by) in [(Key::ArrowDown, 1), (Key::ArrowUp, -1), (Key::PageDown, page.max(1)), (Key::PageUp, -page.max(1)), (Key::Home, isize::MIN), (Key::End, isize::MAX)] {
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
                st.step(by);
                st.keys = true;
            }
        }
        let Some(id) = st.selected.clone() else { return };
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Space)) && !st.checked.remove(&id) {
            st.checked.insert(id.clone());
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter) || i.consume_key(Modifiers::NONE, Key::Delete)) {
            *act = Some(Act::Uninstall(id));
        }
    }

    fn table_head(&self, ui: &mut Ui, st: &mut ListState, cols: &Cols, p: &Palette) {
        let lang = self.lang;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
        // Casilla que marca todo lo que se ve.
        let on = st.order.iter().filter(|id| st.checked.contains(*id)).count();
        let box_rect = Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(26.0, 26.0));
        let all = ui.interact(box_rect, Id::unique("todos"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let tip = lang.pick("Marcar todos los que se ven", "Tick all the ones shown");
        all.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on > 0 && on == st.order.len(), tip));
        kit::paint_tick(ui.painter(), box_rect.center(), Tick::of(on, st.order.len()), all.hovered(), p);
        if all.has_focus() {
            ui.painter().rect_stroke(box_rect, 8, Stroke::new(2.0, p.info), StrokeKind::Inside);
        }
        if all.on_hover_text(tip).clicked() {
            if on == st.order.len() {
                for id in &st.order {
                    st.checked.remove(id);
                }
            } else {
                st.checked.extend(st.order.iter().cloned());
            }
        }
        let mut col = |x: f32, sort: Sort, text: &str| {
            let current = st.sort == sort;
            let color = if current { p.text } else { p.dim };
            let g = kit::galley(ui.painter(), text, theme::strong(13.0), color);
            let r = Rect::from_min_size(pos2(x - 6.0, rect.top()), vec2(g.size().x + 28.0, rect.height()));
            let resp = ui.interact(r, Id::unique("orden").with(text), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            resp.widget_info(|| WidgetInfo::selected(Role::ColumnHeader, true, current, text));
            if current {
                let up = matches!(sort, Sort::Name | Sort::Used) != st.flip;
                ui.ctx().accesskit_node_builder(resp.id, |n| n.set_sort_direction(if up { SortDirection::Ascending } else { SortDirection::Descending }));
            }
            let w = g.size().x;
            ui.painter().galley_with_override_text_color(pos2(x, rect.center().y - g.size().y / 2.0), g, if resp.hovered() { p.text } else { color });
            if current {
                // La flecha dice hacia dónde crece lo que se ordena.
                let up = matches!(sort, Sort::Name | Sort::Used) != st.flip;
                ui.painter().text(pos2(x + w + 11.0, rect.center().y), Align2::CENTER_CENTER, if up { icons::ARROW_UP } else { icons::ARROW_DOWN }, theme::icon(13.0), p.text);
            }
            if resp.has_focus() {
                ui.painter().rect_stroke(r, 8, Stroke::new(2.0, p.info), StrokeKind::Inside);
            }
            if resp.clicked() {
                st.flip = current && !st.flip;
                st.sort = sort;
            }
        };
        col(rect.left() + 42.0, Sort::Name, lang.pick("Nombre", "Name"));
        col(cols.size, Sort::Size, lang.pick("Ocupa", "Size"));
        if let Some(x) = cols.used {
            col(x, Sort::Used, lang.pick("Último uso", "Last used"));
        }
        if let Some(x) = cols.installed {
            col(x, Sort::Installed, lang.pick("Instalado", "Installed"));
        }
        ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.border));
    }

    /// Una fila tal como la oye el lector de pantalla.
    fn spoken(&self, q: &Program, ticked: bool) -> String {
        let lang = self.lang;
        let mut parts = vec![q.name.clone()];
        parts.extend(self.inv.size(q).map(|b| fmt_size(lang, b)));
        parts.push(self.last_use(q).0);
        parts.push(if ticked { lang.pick("marcado", "ticked") } else { lang.pick("sin marcar", "not ticked") }.into());
        if q.is_broken {
            parts.push(lang.pick("se desinstala mal", "hard to uninstall").into());
        } else if q.is_runtime {
            parts.push(lang.pick("componente", "component").into());
        }
        parts.join(", ")
    }

    /// Texto y color del último uso.
    fn last_use(&self, q: &Program) -> (String, bool) {
        let lang = self.lang;
        match self.inv.stats.get(&q.id) {
            None => ("…".into(), true),
            Some(s) if s.running_processes > 0 => (lang.pick("Abierto ahora", "Open now").into(), false),
            Some(s) => s.last_used.map_or_else(|| (lang.pick("Sin datos", "No data").into(), true), |t| (fmt_ago(lang, t), false)),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn row(&self, ui: &mut Ui, st: &mut ListState, q: &Program, rect: Rect, cols: &Cols, biggest: u64, focus: bool, act: &mut Option<Act>) {
        let (p, lang) = (Palette::of(ui), self.lang);
        let rect = rect.shrink2(vec2(0.0, 1.0)).with_max_x(rect.right() - 6.0);
        let id = Id::unique("fila").with(&q.id);
        let resp = ui.interact(rect, id, Sense::CLICK);
        let chosen = st.selected.as_deref() == Some(q.id.as_str());
        let ticked = st.checked.contains(&q.id);
        let hot = ui.rect_contains_pointer(rect);
        let painter = ui.painter().clone();
        let fill = if chosen { p.card_hover } else if hot { p.card } else { Color32::TRANSPARENT };
        painter.rect_filled(rect, 12, fill);
        resp.widget_info(|| WidgetInfo::labeled(Role::ListItem, true, self.spoken(q, ticked)));
        ui.ctx().accesskit_node_builder(id, |n| n.set_selected(chosen));
        if chosen {
            // El fondo solo apenas se distingue (sobre todo en claro): además, una marca.
            painter.rect_filled(Rect::from_min_max(pos2(rect.left(), rect.top() + 11.0), pos2(rect.left() + 3.0, rect.bottom() - 11.0)), 2, p.accent);
        }
        if chosen && focus {
            painter.rect_stroke(rect, 12, Stroke::new(2.0, p.info), StrokeKind::Inside);
        }
        let y = rect.center().y;

        let box_rect = Rect::from_center_size(pos2(rect.left() + 18.0, y), vec2(34.0, ROW - 6.0));
        let tick = ui.interact(box_rect, id.with("casilla"), Sense::CLICK).on_hover_cursor(CursorIcon::PointingHand);
        tick.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, ticked, lang.fill("Marcar {}", "Tick {}", &[&q.name])));
        kit::paint_tick(&painter, box_rect.center(), if ticked { Tick::On } else { Tick::Off }, tick.hovered(), &p);
        if tick.clicked() && !st.checked.remove(&q.id) {
            st.checked.insert(q.id.clone());
        }

        let icon = Rect::from_center_size(pos2(rect.left() + 58.0, y), vec2(32.0, 32.0));
        kit::seed(&painter, icon, &q.name, self.inv.icons.get(&q.id), p.dark);
        let x = icon.right() + 13.0;
        let mut width = cols.name_to - x;
        let mark = if q.is_broken {
            Some((lang.pick("Se desinstala mal", "Hard to uninstall"), p.danger))
        } else if q.is_runtime {
            Some((lang.pick("Componente", "Component"), p.info))
        } else {
            None
        };
        if let Some((text, _)) = mark {
            width -= kit::tag_width(&painter, text) + 8.0;
        }
        let who = q.publisher.as_deref().filter(|w| !w.is_empty());
        let name_y = if who.is_some() { y - 9.5 } else { y };
        let name = kit::text_fit(&painter, pos2(x, name_y), Align2::LEFT_CENTER, &q.name, theme::strong(14.5), p.text, width);
        if let Some(who) = who {
            kit::text_fit(&painter, pos2(x, y + 10.0), Align2::LEFT_CENTER, who, theme::body(12.5), p.dim, cols.name_to - x);
        }
        if let Some((text, color)) = mark {
            kit::paint_tag(&painter, pos2(name.right() + 8.0, name.center().y - 9.5), text, color, &p);
        }

        match self.inv.size(q) {
            Some(b) => {
                // Mientras no se mide es lo que dice su instalador: se ve más tenue.
                let sure = self.inv.sized.contains(&q.id);
                painter.text(pos2(cols.size, y - 6.0), Align2::LEFT_CENTER, fmt_size(lang, b), theme::strong(13.5), if sure { p.text } else { p.faint });
                let frac = (b as f32 / biggest as f32).sqrt();
                kit::bar(&painter, Rect::from_min_size(pos2(cols.size, y + 9.0), vec2(84.0, 4.0)), frac, p.border.gamma_multiply(0.7), if self.inv.idle(q) { p.warn } else { p.accent });
            }
            None => {
                painter.text(pos2(cols.size, y), Align2::LEFT_CENTER, if self.inv.sized.contains(&q.id) { "—" } else { "…" }, theme::body(13.5), p.faint);
            }
        }
        if let Some(cx) = cols.used {
            let (text, faint) = self.last_use(q);
            let color = if faint { p.faint } else if self.inv.idle(q) { p.warn } else { p.dim };
            kit::text_fit(&painter, pos2(cx, y), Align2::LEFT_CENTER, &text, theme::body(13.5), color, 120.0);
        }
        if let Some(cx) = cols.installed {
            let text = q.install_date.map_or_else(|| "—".to_string(), |d| fmt_date(lang, d));
            painter.text(pos2(cx, y), Align2::LEFT_CENTER, text, theme::body(13.5), if q.install_date.is_some() { p.dim } else { p.faint });
        }
        let mut pressed = false;
        if let Some(cx) = cols.act.filter(|_| hot || chosen) {
            let b = Rect::from_min_size(pos2(cx, y - 15.0), vec2(112.0, 30.0));
            let text = lang.pick("Desinstalar", "Uninstall");
            let r = ui.interact(b, id.with("quitar"), Sense::CLICK).on_hover_cursor(CursorIcon::PointingHand);
            r.widget_info(|| WidgetInfo::labeled(Role::Button, true, lang.fill("Desinstalar {}", "Uninstall {}", &[&q.name])));
            painter.rect(b, 9, if r.hovered() { p.accent } else { p.press() }, Stroke::new(1.0, if r.hovered() { p.accent } else { p.border }), StrokeKind::Inside);
            painter.text(b.center(), Align2::CENTER_CENTER, text, theme::strong(13.5), if r.hovered() { p.on_accent } else { p.text });
            if r.clicked() {
                pressed = true;
                *act = Some(Act::Uninstall(q.id.clone()));
            }
        }
        if resp.double_clicked() {
            *act = Some(Act::Uninstall(q.id.clone()));
        } else if resp.clicked() && !pressed {
            st.selected = Some(q.id.clone());
            st.want_focus = true;
            st.keys = false;
        }
        self.row_menu(&resp, q, act);
    }

    /// Botón derecho sobre una fila.
    fn row_menu(&self, resp: &Response, q: &Program, act: &mut Option<Act>) {
        let lang = self.lang;
        resp.context_menu(|ui| {
            ui.set_min_width(210.0);
            for (text, a) in self.actions(q) {
                if ui.button(text).clicked() {
                    *act = Some(a);
                    ui.close();
                }
            }
            if ui.button(lang.pick("Copiar el nombre", "Copy the name")).clicked() {
                ui.ctx().copy_text(q.name.clone());
                ui.close();
            }
        });
    }

    fn actions(&self, q: &Program) -> Vec<(&'static str, Act)> {
        let lang = self.lang;
        let mut v = vec![(lang.pick("Desinstalar", "Uninstall"), Act::Uninstall(q.id.clone())), (lang.pick("Ver sus raíces", "See its roots"), Act::Look(q.id.clone()))];
        if let Some(dir) = q.install_location.clone().filter(|d| self.engine.p.fs.exists(d)) {
            v.push((lang.pick("Abrir su carpeta", "Open its folder"), Act::Folder(dir)));
        }
        v.push((lang.pick("Buscar en internet", "Search the web"), Act::Web(web_search(q))));
        if let Some(site) = &q.website {
            v.push((lang.pick("Página del programa", "Program's website"), Act::Web(site.clone())));
        }
        if !q.is_store() && !q.is_broken {
            v.push((lang.pick("Quitar sin su desinstalador", "Remove without its uninstaller"), Act::Force(q.id.clone())));
        }
        v
    }

    fn details(&self, ui: &mut Ui, q: &Program, act: &mut Option<Act>) {
        let (p, lang) = (Palette::of(ui), self.lang);
        // Con la ventana baja el retrato cede sitio a los botones y los datos.
        let tall = if ui.available_height() < 520.0 { 140.0 } else { 176.0 };
        let (top, _) = ui.allocate_exact_size(vec2(ui.available_width(), tall), Sense::hover());
        self.portrait(ui, top, q);
        let x = Rect::from_center_size(pos2(top.right() - 26.0, top.top() + 26.0), vec2(34.0, 34.0));
        if kit::icon_btn(&mut ui.new_child(egui::UiBuilder::new().max_rect(x)), icons::X, lang.pick("Cerrar la ficha (Esc)", "Close (Esc)"), true).clicked() {
            *act = Some(Act::Close);
        }
        ScrollArea::vertical().id_salt(("ficha", &q.id)).auto_shrink([false, false]).show(ui, |ui| {
            Frame::new().inner_margin(Margin { left: 22, right: 22, top: 14, bottom: 22 }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                kit::title(ui, &kit::truncate_chars(&q.name, 90), 21.0);
                if let Some(who) = &q.publisher {
                    kit::dim(ui, who);
                }
                ui.add_space(10.0);
                let st = self.inv.stats.get(&q.id);
                if q.is_broken {
                    kit::notice(ui, icons::WARNING, p.warn, lang.pick("Su desinstalador ya no existe. Raíz puede quitarlo sin él.", "Its uninstaller is gone. Raíz can remove it without it."));
                    ui.add_space(6.0);
                }
                if q.is_runtime {
                    kit::notice(ui, icons::PUZZLE_PIECE, p.info, lang.pick("Es un componente que usan otros programas. Si lo quitas, alguno puede dejar de abrirse.", "It is a component other programs use. If you remove it, some may stop opening."));
                    ui.add_space(6.0);
                }
                if self.inv.idle(q) {
                    let ago = st.and_then(|s| s.last_used).map(|t| fmt_ago(lang, t)).unwrap_or_default();
                    kit::notice(ui, icons::LEAF, p.warn, &lang.fill("Se abrió por última vez {}, según Windows.", "Last opened {}, according to Windows.", &[&ago]));
                    ui.add_space(6.0);
                }
                let w = ui.available_width();
                let main = if q.is_broken { lang.pick("Quitar lo que queda", "Remove what is left") } else { lang.pick("Desinstalar", "Uninstall") };
                let go = kit::btn(main).icon(icons::TRASH).primary().width(w).show(ui);
                kit::named(&go, format!("{main}: {}", q.name));
                if go.clicked() {
                    *act = Some(Act::Uninstall(q.id.clone()));
                }
                ui.add_space(3.0);
                let look = kit::btn(lang.pick("Ver sus raíces", "See its roots")).icon(icons::TREE_STRUCTURE).look(Look::Secondary).width(w).show(ui);
                if look.on_hover_text(lang.pick("Enseña todo lo que tiene repartido por el equipo, sin quitar nada", "Shows everything it has around the computer, without removing anything")).clicked() {
                    *act = Some(Act::Look(q.id.clone()));
                }
                ui.add_space(14.0);

                let mut facts: Vec<(&str, String)> = Vec::new();
                if let Some(b) = self.inv.size(q) {
                    facts.push((lang.pick("Ocupa", "Size"), fmt_size(lang, b)));
                }
                facts.push((lang.pick("Último uso", "Last used"), self.last_use(q).0));
                if let Some(d) = q.install_date {
                    facts.push((lang.pick("Instalado", "Installed"), fmt_date(lang, d)));
                }
                if let Some(v) = &q.version {
                    facts.push((lang.pick("Versión", "Version"), v.clone()));
                }
                if let Some(s) = st.filter(|s| s.running_processes > 0) {
                    facts.push((lang.pick("Memoria", "Memory"), lang.fill("{} ahora mismo", "{} right now", &[&fmt_size(lang, s.ram_bytes)])));
                }
                if st.is_some_and(|s| s.autostart) {
                    facts.push((lang.pick("Arranque", "Startup"), lang.pick("Se abre con Windows", "Opens with Windows").into()));
                }
                facts.push((lang.pick("Instalador", "Installer"), installer_label(lang, q).into()));
                for (name, value) in facts {
                    let (r, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
                    kit::read(ui, r, ("dato", name), format!("{name}: {value}"));
                    ui.painter().text(r.left_center(), Align2::LEFT_CENTER, name, theme::body(13.5), p.dim);
                    kit::text_fit(ui.painter(), pos2(r.right(), r.center().y), Align2::RIGHT_CENTER, &value, theme::strong(13.5), p.text, w - 96.0);
                }
                if let Some(dir) = &q.install_location {
                    ui.add_space(4.0);
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
                    let text = lang.pick("Copiar la ruta", "Copy the path");
                    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{text}: {dir}")));
                    kit::paint_path(ui.painter(), r.left_center(), Align2::LEFT_CENTER, dir, 12.0, if resp.hovered() { p.text } else { p.dim }, w);
                    if resp.has_focus() {
                        ui.painter().rect_stroke(r.expand2(vec2(6.0, 0.0)), 6, Stroke::new(2.0, p.info), StrokeKind::Inside);
                    }
                    if resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(format!("{dir}\n{text}")).clicked() {
                        ui.ctx().copy_text(dir.clone());
                    }
                }
                ui.add_space(12.0);
                for (text, a) in self.actions(q).into_iter().skip(2) {
                    let icon = match a {
                        Act::Folder(_) => icons::FOLDER_OPEN,
                        Act::Force(_) => icons::SHOVEL,
                        _ if text == lang.pick("Buscar en internet", "Search the web") => icons::MAGNIFYING_GLASS,
                        _ => icons::GLOBE,
                    };
                    if side_action(ui, icon, text).clicked() {
                        *act = Some(a);
                    }
                }
                kit::follow_focus(ui);
            });
        });
    }

    /// Retrato: la planta del programa en su trozo de tierra.
    fn portrait(&self, ui: &Ui, r: Rect, q: &Program) {
        let (p, s) = (Palette::of(ui), Soil::of(ui));
        let f = kit::feather(ui);
        let painter = ui.painter().with_clip_rect(r);
        painter.rect_filled(r, 0, p.bg.lerp_to_gamma(p.accent, if p.dark { 0.05 } else { 0.08 }));
        // 1 con el retrato entero; menos, todo más pequeño.
        let k = r.height() / 176.0;
        let surface = r.top() + 96.0 * k;
        let x = r.center().x;
        let g = Ground { rect: Rect::from_min_max(pos2(r.left(), surface), r.max), surface, bounds: vec![surface + 52.0 * k], mounds: vec![x], seed: plant_seed(q) };
        let foot: Pos2 = pos2(x, g.top(x) + 2.0);
        let mut m = Mesh::default();
        g.paint(&mut m, &s, f);
        Roots::new(plant_seed(q), 60.0 * k, 74.0).paint(&mut m, foot + vec2(0.0, 32.0 * k), 1.0, s.root, s.tip, 1.0, f);
        Plant { seed: plant_seed(q), vigor: self.inv.vigor(q), height: 74.0 * k }.paint(&mut m, foot, 0.0, 1.0, &s, f);
        g.grass(&mut m, &s, f);
        painter.add(Shape::mesh(m));
        kit::seed(&painter, Rect::from_center_size(foot + vec2(0.0, 18.0 * k), vec2(36.0, 36.0) * k), &q.name, self.inv.icons.get(&q.id), p.dark);
    }
}

fn search_id() -> Id {
    Id::unique("buscar")
}

/// Búsqueda en internet del nombre del programa, sin la versión.
fn web_search(q: &Program) -> String {
    let mut out = String::from("https://duckduckgo.com/?q=");
    let text = match &q.publisher {
        Some(w) if !fold(&q.name).contains(&fold(w)) => format!("{} {w}", q.name),
        _ => q.name.clone(),
    };
    for b in text.bytes().take(200) {
        if b.is_ascii_alphanumeric() { out.push(b as char) } else { out.push_str(&format!("%{b:02X}")) }
    }
    out
}

fn side_action(ui: &mut Ui, icon: &str, text: &str) -> Response {
    let p = Palette::of(ui);
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, text));
    let hot = resp.hovered() || resp.has_focus();
    ui.painter().rect_filled(r.expand2(vec2(8.0, 0.0)), 9, if hot { p.card_hover } else { Color32::TRANSPARENT });
    ui.painter().text(pos2(r.left() + 9.0, r.center().y), Align2::CENTER_CENTER, icon, theme::icon(17.0), p.dim);
    ui.painter().text(pos2(r.left() + 28.0, r.center().y), Align2::LEFT_CENTER, text, theme::body(14.0), if hot { p.text } else { p.dim });
    if resp.has_focus() {
        ui.painter().rect_stroke(r.expand2(vec2(8.0, 0.0)), 9, Stroke::new(2.0, p.info), StrokeKind::Inside);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Degradado hacia `color` por abajo.
pub fn fade(ui: &Ui, r: Rect, color: Color32) {
    let mut m = Mesh::default();
    m.colored_vertex(r.left_top(), color.gamma_multiply(0.0));
    m.colored_vertex(r.right_top(), color.gamma_multiply(0.0));
    m.colored_vertex(r.left_bottom(), color);
    m.colored_vertex(r.right_bottom(), color);
    m.add_triangle(0, 1, 2);
    m.add_triangle(2, 1, 3);
    ui.painter().add(Shape::mesh(m));
}

#[cfg(test)]
mod tests {
    use super::*;
    use raiz_core::model::ProgramStats;

    fn inv(sizes: &[(&str, Option<u64>)]) -> Inventory {
        let mut inv = Inventory { loaded: true, ..Default::default() };
        for (name, size) in sizes {
            inv.programs.push(Program { id: name.to_string(), name: name.to_string(), ..Default::default() });
            inv.stats.insert(name.to_string(), ProgramStats { size_bytes: *size, ..Default::default() });
        }
        inv
    }

    #[test]
    fn orden_y_desconocidos_al_final() {
        let inv = inv(&[("b", Some(5)), ("a", None), ("Ñu", Some(9)), ("c", Some(5))]);
        let mut st = ListState::default();
        st.arrange(&inv, false, 0.0);
        assert_eq!(st.order, ["Ñu", "b", "c", "a"]);
        st.flip = true;
        st.arrange(&inv, false, 0.0);
        assert_eq!(st.order, ["c", "b", "Ñu", "a"]);
        st.sort = Sort::Name;
        st.flip = false;
        st.query = "ñ".into();
        st.arrange(&inv, false, 0.0);
        assert_eq!(st.order, ["Ñu"]);
    }

    #[test]
    fn las_filas_no_se_mueven_bajo_el_raton() {
        let mut inv = inv(&[("a", Some(1)), ("b", Some(2))]);
        inv.measuring = true;
        let mut st = ListState::default();
        st.arrange(&inv, false, 0.0);
        inv.stats.get_mut("a").unwrap().size_bytes = Some(50);
        inv.revision += 1;
        st.over = true;
        st.arrange(&inv, false, 10.0);
        assert_eq!(st.order, ["b", "a"]);
        inv.measuring = false;
        st.arrange(&inv, false, 10.1);
        assert_eq!(st.order, ["a", "b"]);
        // Uno que ya no está desaparece en el acto.
        inv.programs.remove(0);
        inv.revision += 1;
        st.arrange(&inv, false, 10.2);
        assert_eq!(st.order, ["b"]);
    }

    #[test]
    fn flechas_sin_salirse() {
        let inv = inv(&[("a", Some(3)), ("b", Some(2)), ("c", Some(1))]);
        let mut st = ListState::default();
        st.step(1);
        assert_eq!(st.selected, None);
        st.arrange(&inv, false, 0.0);
        for (by, want) in [(1, "a"), (1, "b"), (99, "c"), (isize::MIN, "a"), (isize::MAX, "c"), (-1, "b")] {
            st.step(by);
            assert_eq!(st.selected.as_deref(), Some(want));
        }
    }

    #[test]
    fn busqueda_en_internet_bien_escrita() {
        let q = Program { name: "7-Zip & Más".into(), publisher: Some("Igor Pavlov".into()), ..Default::default() };
        let u = web_search(&q);
        assert!(u.starts_with("https://duckduckgo.com/?q=7%2DZip%20%26%20M%C3%A1s%20Igor"), "{u}");
    }
}
