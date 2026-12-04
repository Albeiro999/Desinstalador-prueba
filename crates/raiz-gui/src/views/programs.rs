//! Pestaña «Programas»: búsqueda, tabla virtualizada y panel de detalles.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use egui::{Align, Align2, Color32, Context, CursorIcon, FontId, Frame, Layout, Margin, Panel, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, TextureHandle, Ui, vec2};
use raiz_core::model::*;

use crate::app::{Filter, Hunter, RaizApp, Sort};
use crate::i18n::{self, Key, Lang, fmt_ago, fmt_date, fmt_size, t, tf};
use crate::theme::Palette;
use crate::widgets::{self, BtnStyle};
use crate::worker;

const ROW_H: f32 = 58.0;
const UNUSED_DAYS: i64 = 180;
/// Tope de caracteres que se maquetan de un nombre (los reales no llegan, los absurdos no cuelgan la UI).
const MAX_NAME_CHARS: usize = 200;
const MAX_FIELD_CHARS: usize = 400;

fn info_color(p: &Palette) -> Color32 {
    if p.dark { Color32::from_rgb(0x6C, 0xAE, 0xFF) } else { Color32::from_rgb(0x2B, 0x6C, 0xC4) }
}

fn store_color(p: &Palette) -> Color32 {
    if p.dark { Color32::from_rgb(0xB1, 0x95, 0xFF) } else { Color32::from_rgb(0x6A, 0x4B, 0xCF) }
}

enum RowEvent {
    None,
    Select,
    Toggle,
}

enum ProgAction {
    None,
    Uninstall(Program),
    Force(Program),
    Batch,
}

impl RaizApp {
    pub fn recompute_view(&mut self) {
        if !self.view_dirty {
            return;
        }
        self.view_dirty = false;
        let q = self.query.trim().to_lowercase();
        let now = Utc::now();
        let mut idx: Vec<usize> = (0..self.programs.len())
            .filter(|&i| {
                let Some(p) = self.programs.get(i) else { return false };
                let st = self.stats.get(&p.id);
                let pass = match self.filter {
                    Filter::All => true,
                    Filter::Programs => !p.is_store(),
                    Filter::Store => p.is_store(),
                    Filter::Autostart => st.is_some_and(|s| s.autostart),
                    Filter::Unused => st.and_then(|s| s.last_used).is_some_and(|d| (now - d).num_days() > UNUSED_DAYS),
                    Filter::Broken => p.is_broken,
                };
                pass && (q.is_empty() || p.name.to_lowercase().contains(&q) || p.publisher.as_deref().is_some_and(|x| x.to_lowercase().contains(&q)))
            })
            .collect();
        let progs = &self.programs;
        let stats = &self.stats;
        match self.sort {
            Sort::Size => idx.sort_by(|&a, &b| {
                let sa = stats.get(&progs[a].id).and_then(|s| s.size_bytes);
                let sb = stats.get(&progs[b].id).and_then(|s| s.size_bytes);
                sb.cmp(&sa).then_with(|| progs[a].name.to_lowercase().cmp(&progs[b].name.to_lowercase()))
            }),
            Sort::Name => idx.sort_by_cached_key(|&i| progs[i].name.to_lowercase()),
            Sort::LastUsed => idx.sort_by(|&a, &b| {
                let la = stats.get(&progs[a].id).and_then(|s| s.last_used);
                let lb = stats.get(&progs[b].id).and_then(|s| s.last_used);
                match (la, lb) {
                    (Some(x), Some(y)) => x.cmp(&y),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                }
            }),
            Sort::Installed => idx.sort_by(|&a, &b| progs[b].install_date.cmp(&progs[a].install_date)),
        }
        self.view = idx;
    }

    pub fn ui_programs(&mut self, ui: &mut Ui) {
        self.recompute_view();
        let p = Palette::of(ui);
        let mut action = ProgAction::None;

        let side = Panel::right("details")
            .exact_size(350.0)
            .resizable(false)
            .frame(Frame::new().fill(p.panel).inner_margin(Margin::same(20)))
            .show(ui, |ui| {
                action = self.details_panel(ui, &p);
            });
        let r = side.response.rect;
        ui.painter().vline(r.left() + 0.5, r.y_range(), Stroke::new(1.0, p.border));

        if !self.checked.is_empty() {
            let lang = self.lang;
            let bar = Panel::bottom("batchbar")
                .frame(Frame::new().fill(p.panel).inner_margin(Margin::symmetric(22, 12)))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if widgets::button(ui, &tf(lang, Key::BatchUninstall, &[&self.checked.len()]), BtnStyle::primary(&p), true).clicked() {
                            action = ProgAction::Batch;
                        }
                        if widgets::button(ui, t(lang, Key::BatchClear), BtnStyle::secondary(&p), true).clicked() {
                            self.checked.clear();
                        }
                    });
                });
            let r = bar.response.rect;
            ui.painter().hline(r.x_range(), r.top() + 0.5, Stroke::new(1.0, p.border));
        }

        egui::CentralPanel::default()
            .frame(Frame::new().fill(p.bg).inner_margin(Margin { left: 22, right: 22, top: 16, bottom: 6 }))
            .show(ui, |ui| {
                self.toolbar(ui, &p);
                ui.add_space(4.0);
                self.table(ui, &p);
            });

        match action {
            ProgAction::None => {}
            ProgAction::Uninstall(prog) => self.start_wizard(prog, false),
            ProgAction::Force(prog) => self.start_wizard(prog, true),
            ProgAction::Batch => self.confirm = Some(crate::app::Confirm::BatchStart),
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, p: &Palette) {
        let lang = self.lang;
        ui.horizontal(|ui| {
            let te = egui::TextEdit::singleline(&mut self.query)
                .hint_text(t(lang, Key::SearchHint))
                .desired_width(300.0)
                .margin(Margin::symmetric(12, 8));
            if ui.add(te).changed() {
                self.view_dirty = true;
            }
            ui.add_space(8.0);
            ui.label(widgets::dim(p, t(lang, Key::SortLabel)));
            let sort_label = |s: Sort| {
                t(
                    lang,
                    match s {
                        Sort::Size => Key::SortSize,
                        Sort::Name => Key::SortName,
                        Sort::LastUsed => Key::SortLastUsed,
                        Sort::Installed => Key::SortInstalled,
                    },
                )
            };
            egui::ComboBox::from_id_salt("sort").selected_text(sort_label(self.sort)).width(190.0).show_ui(ui, |ui| {
                for s in [Sort::Size, Sort::Name, Sort::LastUsed, Sort::Installed] {
                    if ui.selectable_value(&mut self.sort, s, sort_label(s)).changed() {
                        self.view_dirty = true;
                    }
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let hunting = self.hunter.is_some();
                if widgets::button_full(ui, t(lang, Key::Hunter), BtnStyle::secondary(p), !hunting, 0.0, true).on_hover_text(t(lang, Key::HunterTip)).clicked() {
                    let cancel = Arc::new(AtomicBool::new(false));
                    self.hunter = Some(Hunter { cancel: cancel.clone(), started: Instant::now() });
                    worker::hunt(self.engine.clone(), self.tx.clone(), self.programs.clone(), cancel);
                }
            });
        });
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for (f, k) in [
                (Filter::All, Key::FilterAll),
                (Filter::Programs, Key::FilterPrograms),
                (Filter::Store, Key::FilterStore),
                (Filter::Autostart, Key::FilterAutostart),
                (Filter::Unused, Key::FilterUnused),
                (Filter::Broken, Key::FilterBroken),
            ] {
                if widgets::chip(ui, p, t(lang, k), self.filter == f).clicked() {
                    self.filter = f;
                    self.view_dirty = true;
                }
            }
        });
        ui.add_space(4.0);
        let total: u64 = worker::sum_bytes(self.view.iter().filter_map(|&i| self.stats.get(&self.programs.get(i)?.id)?.size_bytes));
        let n = self.view.len();
        let text = if n == 1 { tf(lang, Key::SummaryOne, &[&fmt_size(lang, total)]) } else { tf(lang, Key::Summary, &[&n, &fmt_size(lang, total)]) };
        ui.horizontal(|ui| {
            ui.label(RichText::new(text).color(p.dim).size(13.5));
            if self.loading || self.store_loading {
                ui.add(egui::Spinner::new().size(13.0).color(p.dim));
                if !self.loading {
                    ui.label(RichText::new(t(lang, Key::LoadingStore)).color(p.dim).size(12.5));
                }
            }
        });
    }

    fn table(&mut self, ui: &mut Ui, p: &Palette) {
        let lang = self.lang;
        if self.loading {
            ui.add_space(60.0);
            ui.vertical_centered(|ui| {
                ui.add(egui::Spinner::new().size(28.0).color(p.accent));
                ui.add_space(8.0);
                ui.label(widgets::dim(p, t(lang, Key::Loading)));
            });
            return;
        }
        if self.view.is_empty() {
            ui.add_space(60.0);
            ui.vertical_centered(|ui| ui.label(widgets::dim(p, t(lang, Key::NoResults))));
            return;
        }
        let width = ui.available_width();
        let (size_w, last_w, inst_w) = (136.0, 112.0, 96.0);
        let cols = Cols { size_x: width - size_w - last_w - inst_w - 8.0, last_x: width - last_w - inst_w - 8.0, inst_x: width - inst_w - 8.0 };

        // cabecera de la tabla
        let (hr, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
        let hp = ui.painter();
        let f = FontId::proportional(12.0);
        hp.text(Pos2::new(hr.left() + 78.0, hr.center().y), Align2::LEFT_CENTER, t(lang, Key::ColProgram), f.clone(), p.dim);
        hp.text(Pos2::new(hr.left() + cols.size_x, hr.center().y), Align2::LEFT_CENTER, t(lang, Key::ColSize), f.clone(), p.dim);
        hp.text(Pos2::new(hr.left() + cols.last_x, hr.center().y), Align2::LEFT_CENTER, t(lang, Key::ColLastUsed), f.clone(), p.dim);
        hp.text(Pos2::new(hr.left() + cols.inst_x, hr.center().y), Align2::LEFT_CENTER, t(lang, Key::ColInstalled), f, p.dim);
        hp.hline(hr.x_range(), hr.bottom(), Stroke::new(1.0, p.border));

        let mut event: Option<(String, RowEvent)> = None;
        let mut area = ScrollArea::vertical().auto_shrink([false, false]);
        if let Some(pos) = self.scroll_to.take() {
            area = area.vertical_scroll_offset((pos as f32 * ROW_H - 3.0 * ROW_H).max(0.0));
        }
        area.show_rows(ui, ROW_H, self.view.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for row in range {
                // La lista puede cambiar entre fotogramas: nunca se indexa a ciegas.
                let Some(prog) = self.view.get(row).and_then(|&i| self.programs.get(i)) else {
                    ui.allocate_exact_size(vec2(ui.available_width().max(0.0), ROW_H), Sense::hover());
                    continue;
                };
                let st = self.stats.get(&prog.id);
                let icon = self.icons.get(&prog.id);
                let sel = self.selected.as_deref() == Some(prog.id.as_str());
                let chk = self.checked.contains(&prog.id);
                let ev = paint_row(ui, p, lang, prog, st, icon, self.max_size, sel, chk, &cols);
                if !matches!(ev, RowEvent::None) {
                    event = Some((prog.id.clone(), ev));
                }
            }
        });
        if let Some((id, ev)) = event {
            match ev {
                RowEvent::Select => self.selected = Some(id),
                RowEvent::Toggle => {
                    if !self.checked.remove(&id) {
                        self.checked.insert(id);
                    }
                }
                RowEvent::None => {}
            }
        }
    }

    fn details_panel(&mut self, ui: &mut Ui, p: &Palette) -> ProgAction {
        let lang = self.lang;
        let Some(prog) = self.selected.as_ref().and_then(|id| self.program_by_id(id)).cloned() else {
            ui.add_space(80.0);
            ui.vertical_centered(|ui| {
                ui.add(egui::Image::new(&self.logo).fit_to_exact_size(vec2(72.0, 72.0)).tint(Color32::WHITE.gamma_multiply(0.55)));
                ui.add_space(10.0);
                ui.add(egui::Label::new(RichText::new(t(lang, Key::SelectProgram)).color(p.text)).wrap());
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(t(lang, Key::SelectProgramHint)).color(p.dim).size(13.0)).wrap());
            });
            return ProgAction::None;
        };
        let st = self.stats.get(&prog.id).cloned();
        let mut action = ProgAction::None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let (r, _) = ui.allocate_exact_size(vec2(48.0, 48.0), Sense::hover());
            paint_icon(ui.painter(), r, &prog.name, self.icons.get(&prog.id), 48.0, p.dark);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add(egui::Label::new(RichText::new(widgets::truncate_chars(&prog.name, MAX_NAME_CHARS)).size(17.0).color(p.text).strong()).wrap());
                if let Some(pb) = &prog.publisher {
                    ui.label(RichText::new(widgets::truncate_chars(pb, MAX_NAME_CHARS)).color(p.dim).size(13.0));
                }
            });
        });
        if prog.is_broken || prog.is_runtime || prog.is_store() {
            ui.add_space(10.0);
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            if prog.is_broken {
                widgets::badge(ui, t(lang, Key::BadgeBroken), p.danger);
            }
            if prog.is_runtime {
                widgets::badge(ui, t(lang, Key::BadgeRuntime), p.warn);
            }
            if prog.is_store() {
                widgets::badge(ui, t(lang, Key::BadgeStore), store_color(p));
            }
        });
        if prog.is_runtime {
            ui.add_space(8.0);
            warn_box(ui, p, t(lang, Key::RuntimeWarn), p.warn);
        }
        if prog.is_broken {
            ui.add_space(8.0);
            warn_box(ui, p, t(lang, Key::BrokenHint), p.danger);
        }
        ui.add_space(12.0);
        let dash = || "—".to_string();
        let calc = t(lang, Key::Calculating).to_string();
        let mut rows: Vec<(Key, String)> = Vec::new();
        rows.push((Key::DetVersion, prog.version.as_deref().map(|v| widgets::truncate_chars(v, MAX_FIELD_CHARS)).unwrap_or_else(dash)));
        if let Some(loc) = &prog.install_location {
            rows.push((Key::DetFolder, widgets::middle_truncate(loc, MAX_FIELD_CHARS)));
        }
        rows.push((Key::DetSize, st.as_ref().and_then(|s| s.size_bytes).map(|b| fmt_size(lang, b)).unwrap_or_else(|| if st.is_some() { dash() } else { calc.clone() })));
        rows.push((Key::DetInstalled, prog.install_date.map(|d| fmt_date(lang, d)).unwrap_or_else(dash)));
        rows.push((Key::DetLastUsed, match &st {
            Some(s) => s.last_used.map(|d| fmt_ago(lang, d)).unwrap_or_else(dash),
            None => calc.clone(),
        }));
        rows.push((Key::DetProcesses, match &st {
            Some(s) if s.running_processes > 0 => tf(lang, Key::ProcessesFmt, &[&s.running_processes, &fmt_size(lang, s.ram_bytes)]),
            Some(_) => t(lang, Key::NotRunning).to_string(),
            None => calc.clone(),
        }));
        rows.push((Key::DetAutostart, match &st {
            Some(s) => t(lang, if s.autostart { Key::Yes } else { Key::No }).to_string(),
            None => calc,
        }));
        rows.push((Key::DetInstaller, i18n::installer_label(lang, &prog).to_string()));
        egui::Grid::new("detail_grid").num_columns(2).spacing([14.0, 9.0]).show(ui, |ui| {
            for (k, v) in rows {
                ui.label(RichText::new(t(lang, k)).color(p.dim).size(13.0));
                ui.add(egui::Label::new(RichText::new(v).color(p.text).size(13.5)).wrap());
                ui.end_row();
            }
        });
        ui.add_space(18.0);
        let w = ui.available_width();
        let uninstall_style = if prog.is_broken { BtnStyle::secondary(p) } else { BtnStyle::primary(p) };
        if widgets::button_sized(ui, t(lang, Key::Uninstall), uninstall_style, true, w).clicked() {
            action = ProgAction::Uninstall(prog.clone());
        }
        let force_style = if prog.is_broken { BtnStyle::primary(p) } else { BtnStyle::secondary(p) };
        if widgets::button_sized(ui, t(lang, Key::ForceRemove), force_style, true, w).on_hover_text(t(lang, Key::ForceTip)).clicked() {
            action = ProgAction::Force(prog.clone());
        }
        if cfg!(windows) && !self.engine.is_demo() {
            if let Some(loc) = &prog.install_location {
                if widgets::button_sized(ui, t(lang, Key::OpenFolder), BtnStyle::ghost(p), true, w).clicked() {
                    crate::sys::open_folder(loc);
                }
            }
        }
        action
    }

    /// Resalta la ventana cuando se arrastran archivos y procesa los que se sueltan.
    pub fn ui_drop_overlay(&mut self, ctx: &Context) {
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if hovering {
            let dark = ctx.global_style().visuals.dark_mode;
            let p = if dark { Palette::dark() } else { Palette::light() };
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop_overlay")));
            let r = ctx.content_rect();
            painter.rect_filled(r, 0, p.bg.gamma_multiply(0.82));
            painter.rect_stroke(r.shrink(14.0), 16, Stroke::new(2.5, p.accent), egui::StrokeKind::Inside);
            painter.text(r.center(), Align2::CENTER_CENTER, t(self.lang, Key::DropHere), FontId::proportional(22.0), p.accent);
        }
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for f in dropped {
            let path = f.path().to_string_lossy().into_owned();
            worker::lookup_path(self.engine.clone(), self.tx.clone(), self.programs.clone(), path);
        }
    }

    /// Cuenta atrás del modo cazador.
    pub fn ui_hunter(&mut self, ctx: &Context) {
        let Some(h) = &self.hunter else { return };
        let left = 10.0 - h.started.elapsed().as_secs_f32();
        let dark = ctx.global_style().visuals.dark_mode;
        let p = if dark { Palette::dark() } else { Palette::light() };
        let lang = self.lang;
        let mut cancel = false;
        egui::Area::new(egui::Id::unique("hunter"))
            .order(egui::Order::Tooltip)
            .anchor(Align2::CENTER_TOP, vec2(0.0, 96.0))
            .show(ctx, |ui| {
                Frame::new()
                    .fill(p.card)
                    .stroke(Stroke::new(1.5, p.accent))
                    .corner_radius(12)
                    .inner_margin(Margin::symmetric(18, 14))
                    .shadow(egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(110) })
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 14.0;
                            let (r, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                            widgets::paint_target(ui.painter(), r.center(), 11.0, p.accent);
                            ui.label(RichText::new(t(lang, Key::HunterPrompt)).color(p.text));
                            ui.label(RichText::new(format!("{} s", left.max(0.0).ceil() as i32)).size(20.0).color(p.accent));
                            if widgets::button(ui, t(lang, Key::HunterCancel), BtnStyle::secondary(&p), true).clicked() {
                                cancel = true;
                            }
                        });
                    });
            });
        if cancel {
            if let Some(h) = self.hunter.take() {
                h.cancel.store(true, Ordering::SeqCst);
            }
        } else {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
    }
}

struct Cols {
    size_x: f32,
    last_x: f32,
    inst_x: f32,
}

fn warn_box(ui: &mut Ui, p: &Palette, text: &str, color: Color32) {
    Frame::new()
        .fill(color.gamma_multiply(0.12))
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.45)))
        .corner_radius(8)
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(text).color(p.text).size(13.0)).wrap());
        });
}

fn paint_icon(painter: &egui::Painter, rect: Rect, name: &str, icon: Option<&TextureHandle>, size: f32, dark: bool) {
    match icon {
        Some(tex) => {
            let r = Rect::from_center_size(rect.center(), vec2(size * 0.75, size * 0.75));
            painter.image(tex.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        None => widgets::paint_avatar(painter, rect.center(), size * 0.40, name, dark),
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_row(ui: &mut Ui, p: &Palette, lang: Lang, prog: &Program, st: Option<&ProgramStats>, icon: Option<&TextureHandle>, max_size: u64, selected: bool, checked: bool, cols: &Cols) -> RowEvent {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    if !ui.is_rect_visible(rect) {
        return RowEvent::None;
    }
    let painter = ui.painter_at(rect);
    let hovered = resp.hovered();
    if selected {
        painter.rect_filled(rect.shrink2(vec2(0.0, 2.0)), 9, p.card);
        painter.rect_stroke(rect.shrink2(vec2(0.0, 2.0)), 9, Stroke::new(1.0, p.accent.gamma_multiply(0.55)), egui::StrokeKind::Inside);
    } else if hovered {
        painter.rect_filled(rect.shrink2(vec2(0.0, 2.0)), 9, p.card.gamma_multiply(0.7));
    } else {
        painter.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, p.border.gamma_multiply(0.55)));
    }
    let cy = rect.center().y;
    // casilla
    let check_rect = Rect::from_min_size(Pos2::new(rect.left() + 6.0, rect.top()), vec2(34.0, ROW_H));
    let over_check = resp.hover_pos().is_some_and(|pos| check_rect.contains(pos));
    widgets::paint_checkbox(&painter, check_rect, checked, over_check, p);
    // icono
    let icon_rect = Rect::from_center_size(Pos2::new(rect.left() + 58.0, cy), vec2(34.0, 34.0));
    paint_icon(&painter, icon_rect, &prog.name, icon, 34.0, p.dark);
    // nombre + insignias
    let text_x = rect.left() + 82.0;
    let name_w = (cols.size_x - 82.0 - 12.0).max(60.0);
    let mut job = egui::text::LayoutJob::simple_singleline(widgets::truncate_chars(&prog.name, MAX_NAME_CHARS), FontId::proportional(14.5), p.text);
    job.wrap.max_width = name_w;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = painter.layout_job(job);
    let name_size = galley.size();
    painter.galley(Pos2::new(text_x, cy - 19.0), galley, p.text);
    // insignias a continuación del nombre (si caben)
    let mut bx = text_x + name_size.x + 8.0;
    let limit = text_x + name_w;
    let mut badges: Vec<(String, Color32)> = Vec::new();
    if prog.is_broken {
        badges.push((t(lang, Key::BadgeBroken).to_string(), p.danger));
    }
    if prog.is_runtime {
        badges.push((t(lang, Key::BadgeRuntime).to_string(), p.warn));
    }
    if let Some(s) = st {
        if s.running_processes > 0 {
            badges.push((tf(lang, Key::BadgeRunning, &[&fmt_size(lang, s.ram_bytes)]), p.accent));
        }
        if s.autostart {
            badges.push((t(lang, Key::BadgeAutostart).to_string(), info_color(p)));
        }
    }
    if prog.is_store() {
        badges.push((t(lang, Key::BadgeStore).to_string(), store_color(p)));
    }
    for (text, color) in badges {
        let w = widgets::badge_width(&painter, &text);
        if bx + w > limit {
            break;
        }
        widgets::paint_badge(&painter, Pos2::new(bx, cy - 19.0 + (name_size.y - 20.0) / 2.0), &text, color, 0.14);
        bx += w + 6.0;
    }
    let mut sub = String::new();
    if let Some(pb) = &prog.publisher {
        sub.push_str(pb);
    }
    if let Some(v) = &prog.version {
        if !sub.is_empty() {
            sub.push_str(" · ");
        }
        sub.push_str(v);
    }
    let sub_text = widgets::middle_truncate(&sub, ((name_w / 6.6) as usize).clamp(10, MAX_FIELD_CHARS));
    painter.text(Pos2::new(text_x, cy + 11.0), Align2::LEFT_CENTER, sub_text, FontId::proportional(12.5), p.dim);
    // tamaño + barra
    let size_text = match st {
        Some(s) => s.size_bytes.map(|b| fmt_size(lang, b)).unwrap_or_else(|| "—".into()),
        None => "…".into(),
    };
    painter.text(Pos2::new(rect.left() + cols.size_x, cy - 8.0), Align2::LEFT_CENTER, size_text, FontId::proportional(14.0), p.text);
    let bar_w = 104.0;
    let bar = Rect::from_min_size(Pos2::new(rect.left() + cols.size_x, cy + 9.0), vec2(bar_w, 4.0));
    painter.rect_filled(bar, 2, p.border.gamma_multiply(0.8));
    if let Some(b) = st.and_then(|s| s.size_bytes) {
        if max_size > 0 {
            let frac = (b as f64 / max_size as f64).sqrt().clamp(0.02, 1.0) as f32;
            painter.rect_filled(Rect::from_min_size(bar.min, vec2(bar_w * frac, 4.0)), 2, p.accent.gamma_multiply(0.75));
        }
    }
    // último uso
    let (last_text, last_color) = match st {
        Some(s) => match s.last_used {
            Some(d) => (fmt_ago(lang, d), if (Utc::now() - d).num_days() > UNUSED_DAYS { p.warn } else { p.text }),
            None => ("—".to_string(), p.dim),
        },
        None => ("…".to_string(), p.dim),
    };
    painter.text(Pos2::new(rect.left() + cols.last_x, cy), Align2::LEFT_CENTER, last_text, FontId::proportional(13.5), last_color);
    // instalado
    let inst = prog.install_date.map(|d| fmt_date(lang, d)).unwrap_or_else(|| "—".into());
    painter.text(Pos2::new(rect.left() + cols.inst_x, cy), Align2::LEFT_CENTER, inst, FontId::proportional(13.5), p.dim);

    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if resp.clicked() {
        if resp.interact_pointer_pos().is_some_and(|pos| check_rect.contains(pos)) {
            return RowEvent::Toggle;
        }
        return RowEvent::Select;
    }
    RowEvent::None
}
