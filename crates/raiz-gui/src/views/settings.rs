//! Ajustes.

use egui::epaint::Mesh;
use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Layout, RichText, Sense, Shape, Ui, vec2};
use raiz_core::update::{REPO, VERSION};
use raiz_core::{menu, winpath};

use crate::app::{Confirm, RaizApp, ToastKind, logo};
use crate::i18n::{self, Lang, fmt_ago};
use crate::settings::{LangPref, Motion, TextSize, ThemePref};
use crate::theme::{self, Palette, Soil};
use crate::{icons, kit};

/// Días que se puede guardar lo que se quita.
const DAYS: [u32; 5] = [3, 7, 15, 30, 90];

/// Una fila: qué es a la izquierda, el control a la derecha.
fn row(ui: &mut Ui, title: &str, hint: &str, control: impl FnOnce(&mut Ui)) {
    let p = Palette::of(ui);
    // Un solo texto con dos letras: así queda centrado con el control.
    let mut job = LayoutJob::default();
    job.append(title, 0.0, TextFormat::simple(theme::strong(14.5), p.text));
    if !hint.is_empty() {
        job.append(&format!("\n{hint}"), 0.0, TextFormat::simple(theme::body(13.5), p.dim));
    }
    ui.horizontal(|ui| {
        ui.set_min_height(42.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            control(ui);
            ui.add_space(14.0);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(job).wrap()));
        });
    });
}

fn group(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    kit::title(ui, title, 18.0);
    ui.add_space(4.0);
    kit::card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 12.0;
        add(ui);
    });
    ui.add_space(26.0);
}

impl RaizApp {
    pub fn ui_settings(&mut self, ui: &mut Ui) {
        kit::page(ui, 780.0, |ui| {
            let lang = self.lang;
            kit::page_head(ui, lang.pick("Ajustes", "Settings"), lang.pick("Se guardan solos.", "Saved automatically."), |_| {});
            ui.add_space(18.0);
            group(ui, lang.pick("Aspecto", "Look"), |ui| self.look_settings(ui, lang));
            group(ui, lang.pick("Al quitar programas", "When removing programs"), |ui| self.remove_settings(ui, lang));
            group(ui, lang.pick("En Windows", "In Windows"), |ui| self.windows_settings(ui, lang));
            group(ui, lang.pick("Versiones nuevas", "New versions"), |ui| self.update_settings(ui, lang));
            self.about(ui, lang);
        });
    }

    fn look_settings(&mut self, ui: &mut Ui, lang: Lang) {
        let auto = lang.pick("Como Windows", "Same as Windows");
        let s = &mut self.settings;
        let name = lang.pick("Idioma", "Language");
        row(ui, name, "", |ui| {
            kit::segmented(ui, name, &[(LangPref::Auto, auto), (LangPref::Es, "Español"), (LangPref::En, "English")], &mut s.language);
        });
        let name = lang.pick("Tema", "Theme");
        row(ui, name, "", |ui| {
            kit::segmented(ui, name, &[(ThemePref::System, auto), (ThemePref::Light, lang.pick("Claro", "Light")), (ThemePref::Dark, lang.pick("Oscuro", "Dark"))], &mut s.theme);
        });
        let name = lang.pick("Tamaño de la letra", "Text size");
        row(ui, name, "", |ui| {
            kit::segmented(ui, name, &[(TextSize::Auto, auto), (TextSize::Normal, "Normal"), (TextSize::Large, lang.pick("Grande", "Large")), (TextSize::Larger, lang.pick("Muy grande", "Larger"))], &mut s.text_size);
        });
        let name = lang.pick("Animaciones", "Animations");
        row(ui, name, "", |ui| {
            kit::segmented(ui, name, &[(Motion::Auto, auto), (Motion::On, lang.pick("Sí", "On")), (Motion::Off, lang.pick("No", "Off"))], &mut s.motion);
        });
    }

    fn remove_settings(&mut self, ui: &mut Ui, lang: Lang) {
        let name = lang.pick("Guardar por si acaso", "Keep just in case");
        let s = &mut self.settings;
        let permanent = s.permanent_delete;
        row(ui, name, lang.pick("Días que puedes devolver lo que quitaste.", "Days you can put back what you removed."), |ui| {
            if permanent {
                return;
            }
            let mut days = DAYS.to_vec();
            if !days.contains(&s.quarantine_days) {
                days.push(s.quarantine_days);
                days.sort_unstable();
            }
            let names: Vec<String> = days.iter().map(u32::to_string).collect();
            let options: Vec<(u32, &str)> = days.iter().copied().zip(names.iter().map(String::as_str)).collect();
            kit::segmented(ui, name, &options, &mut s.quarantine_days);
        });
        let mut forever = permanent;
        if switch_row(ui, lang.pick("Borrar para siempre", "Delete permanently"), lang.pick("No guarda nada: libera el sitio al momento, pero no se puede deshacer.", "Keeps nothing: frees the space right away, but it cannot be undone."), &mut forever) {
            if forever {
                self.confirm = Some(Confirm::PermanentOn);
            } else {
                self.settings.permanent_delete = false;
            }
        }
        let points = match self.engine.no_restore_points() {
            Some(why) => lang.fill("Ahora no se puede: {}.", "Not possible now: {}.", &[&i18n::reason(lang, &why)]),
            None => lang.pick("Tarda un minuto. Sirve para volver atrás todo Windows si algo sale mal.", "Takes a minute. It lets you roll back all of Windows if something goes wrong.").to_string(),
        };
        let s = &mut self.settings;
        switch_row(ui, lang.pick("Crear antes un punto de restauración", "Create a restore point first"), &points, &mut s.restore_point);
        switch_row(ui, lang.pick("Marcar también lo que «parece suyo»", "Also tick what “looks like it belongs to it”"), lang.pick("Quita más, pero revisa la lista antes de aceptar.", "Removes more, but check the list before you accept."), &mut s.select_medium);
        switch_row(ui, lang.pick("Enseñar los componentes", "Show components"), lang.pick("Piezas que usan otros programas, como Visual C++ o .NET. Mejor no quitarlas.", "Parts that other programs use, like Visual C++ or .NET. Better not to remove them."), &mut s.show_components);
    }

    fn windows_settings(&mut self, ui: &mut Ui, lang: Lang) {
        let mut on = self.menu;
        let title = lang.pick("«Desinstalar con Raíz» en el botón derecho", "“Uninstall with Raíz” in the right-click menu");
        let hint = lang.pick("Al pulsar sobre un programa o su acceso directo. En Windows 11 sale en «Mostrar más opciones».", "When you click a program or its shortcut. In Windows 11 it is under “Show more options”.");
        if switch_row(ui, title, hint, &mut on) {
            let ctx = ui.ctx().clone();
            self.set_menu(&ctx, on);
        }
    }

    pub fn set_menu(&mut self, ctx: &egui::Context, on: bool) {
        let (p, lang) = (self.engine.p.clone(), self.lang);
        let exe = std::env::current_exe().unwrap_or_default().to_string_lossy().into_owned();
        if on && winpath::is_within(&exe, &p.dirs.temp) {
            // Abierta desde dentro del ZIP: el menú apuntaría a una copia que Windows borra.
            self.toast(ctx, ToastKind::Note, lang.pick("Raíz está en una carpeta temporal. Sácala del ZIP a una carpeta tuya y prueba otra vez.", "Raíz is in a temporary folder. Take it out of the ZIP into a folder of yours and try again."));
            return;
        }
        if let Err(e) = menu::set(&p, &exe, menu_text(lang), on) {
            self.toast(ctx, ToastKind::Error, i18n::fail(lang, &e.to_string()));
        }
        self.menu = menu::is_on(&p);
    }

    fn update_settings(&mut self, ui: &mut Ui, lang: Lang) {
        let p = Palette::of(ui);
        if let Some(r) = self.update.clone() {
            let mut open = false;
            row(ui, &lang.fill("Ya está la versión {}", "Version {} is out", &[&r.version]), lang.pick("Descárgala e instálala encima: no pierdes nada.", "Download it and install it over this one: you lose nothing."), |ui| {
                open = kit::btn(lang.pick("Ver la descarga", "See the download")).icon(icons::DOWNLOAD_SIMPLE).primary().show(ui).clicked();
            });
            if open {
                self.open_page(ui, &r.url);
            }
        }
        switch_row(ui, lang.pick("Avisar cuando haya una", "Tell me when there is one"), lang.pick("Pregunta a GitHub una vez al día. No envía nada tuyo.", "Asks GitHub once a day. Sends nothing of yours."), &mut self.settings.check_updates);
        let last = self.settings.last_update_check.map(|t| lang.fill("Última vez: {}.", "Last time: {}.", &[&fmt_ago(lang, t)])).unwrap_or_default();
        let mut now = false;
        let busy = self.checking_update;
        row(ui, &lang.fill("Tienes la {}", "You have {}", &[&VERSION]), &last, |ui| {
            now = kit::btn(if busy { lang.pick("Mirando…", "Checking…") } else { lang.pick("Buscar ahora", "Check now") }).enabled(!busy).show(ui).clicked();
            if busy {
                ui.add(egui::Spinner::new().size(18.0).color(p.accent));
            }
        });
        if now {
            self.check_update(true);
        }
    }

    fn about(&mut self, ui: &mut Ui, lang: Lang) {
        let (p, s) = (Palette::of(ui), Soil::of(ui));
        let mut open: Option<String> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            let (rect, _) = ui.allocate_exact_size(vec2(56.0, 72.0), Sense::hover());
            let mut m = Mesh::default();
            logo(&mut m, rect.center() + vec2(0.0, 6.0), 1.75, &s, kit::feather(ui));
            ui.painter().add(Shape::mesh(m));
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add_space(6.0);
                ui.label(RichText::new(format!("Raíz {VERSION}")).font(theme::display(20.0)).color(p.text));
                kit::dim(ui, lang.pick("Gratis y de código abierto. Sin anuncios, sin cuentas y sin espiarte.", "Free and open source. No ads, no accounts and no spying."));
            });
        });
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(22.0, 8.0);
            for (text, path) in [
                (lang.pick("Página del proyecto", "Project page"), ""),
                (lang.pick("Avisar de un fallo", "Report a problem"), "/issues"),
                (lang.pick("Licencias", "Licences"), "/blob/main/LICENCIAS-DE-TERCEROS.txt"),
            ] {
                if kit::link(ui, text).clicked() {
                    open = Some(format!("https://github.com/{REPO}{path}"));
                }
            }
            if let Some(log) = crate::crash::log_path().filter(|_| !self.engine.is_demo())
                && kit::link(ui, lang.pick("Archivo de registro", "Log file")).on_hover_text(lang.pick("Lo que Raíz ha ido haciendo. Sirve para contar un fallo.", "What Raíz has been doing. Useful to report a problem.")).clicked()
                && let Err(e) = self.engine.p.sys.show_in_explorer(&log.to_string_lossy()) {
                let ctx = ui.ctx().clone();
                self.toast(&ctx, ToastKind::Error, i18n::fail(lang, &e.to_string()));
            }
        });
        if let Some(url) = open {
            self.open_page(ui, &url);
        }
    }

    fn open_page(&mut self, ui: &Ui, url: &str) {
        if self.engine.p.sys.open_web(url).is_err() {
            let ctx = ui.ctx().clone();
            let text = self.lang.fill("No se pudo abrir el navegador. La dirección es {}", "Could not open the browser. The address is {}", &[&url]);
            self.toast(&ctx, ToastKind::Error, text);
        }
    }
}

/// Lo que pone en el menú del botón derecho. El instalador usa el mismo texto.
pub fn menu_text(lang: Lang) -> &'static str {
    lang.pick("Desinstalar con Raíz", "Uninstall with Raíz")
}

/// Fila con interruptor. Devuelve si cambió.
fn switch_row(ui: &mut Ui, title: &str, hint: &str, value: &mut bool) -> bool {
    let mut changed = false;
    row(ui, title, hint, |ui| {
        let sw = kit::switch(ui, *value, true, title);
        kit::described(&sw, hint);
        if sw.clicked() {
            *value = !*value;
            changed = true;
        }
    });
    changed
}
