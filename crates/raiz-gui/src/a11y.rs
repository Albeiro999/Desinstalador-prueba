//! La interfaz construida de verdad, sin ventana, para comprobar lo que oye un lector de pantalla
//! y por dónde va el tabulador.

use std::time::{Duration, Instant};

use egui::accesskit::{Action, ActionRequest, Node, NodeId, Role, Toggled, TreeId};
use egui::{Context, Event, Key, Modifiers, RawInput, Rect, pos2, vec2};
use raiz_core::Engine;

use crate::app::{Page, RaizApp};
use crate::i18n::Lang;

struct Ui {
    ctx: Context,
    app: RaizApp,
    time: f64,
    nodes: Vec<(NodeId, Node)>,
    focus: NodeId,
    shapes: Vec<egui::epaint::ClippedShape>,
}

impl Ui {
    fn new(page: Page) -> Self {
        Self::open(page, None)
    }

    /// Con `shot`, la vista que piden las capturas de la demo (asistente, historial con algo...).
    fn open(page: Page, shot: Option<&str>) -> Self {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut app = RaizApp::new(&eframe::CreationContext::_new_kittest(ctx.clone()), Engine::demo(), None);
        app.lang = Lang::Es;
        app.page = page;
        app.shot = shot.map(Into::into);
        ctx.all_styles_mut(|s| s.animation_time = 0.0);
        ctx.set_zoom_factor(1.0);
        let mut ui = Ui { ctx, app, time: 0.0, nodes: Vec::new(), focus: NodeId(0), shapes: Vec::new() };
        let start = Instant::now();
        loop {
            ui.run(Vec::new());
            let a = &ui.app;
            if a.inv.loaded && !a.inv.measuring && a.cleanup.found().is_some() && a.startup.enabled().is_some() {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(60), "la demo no termina de cargar");
            std::thread::sleep(Duration::from_millis(5));
        }
        ui.settle();
        ui
    }

    fn run(&mut self, events: Vec<Event>) {
        self.time += 0.1;
        let input = RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1240.0, 800.0))), time: Some(self.time), focused: true, events, ..Default::default() };
        let mut frame = eframe::Frame::_new_kittest();
        eframe::App::logic(&mut self.app, &self.ctx, &mut frame);
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut frame));
        out.textures_delta.clear();
        self.shapes = out.shapes;
        if let Some(update) = out.platform_output.accesskit_update {
            self.nodes = update.nodes;
            self.focus = update.focus;
        }
    }

    fn settle(&mut self) {
        for _ in 0..4 {
            self.run(Vec::new());
        }
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.run(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
        self.run(vec![Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers }]);
        self.settle();
    }

    /// Lo que se oye de un nodo: su nombre.
    fn name(n: &Node) -> &str {
        n.label().or(n.value()).unwrap_or("")
    }

    /// Deja pasar fotogramas hasta que aparezca algo que empieza así.
    fn wait_for(&mut self, start: &str) {
        let from = Instant::now();
        while self.find(start).is_empty() {
            assert!(from.elapsed() < Duration::from_secs(60), "no aparece «{start}»:\n{}", self.dump());
            std::thread::sleep(Duration::from_millis(5));
            self.run(Vec::new());
        }
        self.settle();
    }

    fn find(&self, start: &str) -> Vec<&Node> {
        self.nodes.iter().map(|(_, n)| n).filter(|n| !n.is_hidden() && Self::name(n).starts_with(start)).collect()
    }

    fn focused(&self) -> Option<&Node> {
        self.nodes.iter().find(|(id, _)| *id == self.focus).map(|(_, n)| n)
    }

    fn focused_name(&self) -> &str {
        self.focused().map_or("", |n| Self::name(n))
    }

    /// Pulsa algo como lo haría un lector de pantalla.
    fn click(&mut self, start: &str) {
        let id = self.nodes.iter().find(|(_, n)| Self::name(n).starts_with(start) && n.supports_action(Action::Click)).unwrap_or_else(|| panic!("no hay nada que pulsar llamado «{start}»:\n{}", self.dump())).0;
        self.run(vec![Event::AccessKitActionRequest(ActionRequest { action: Action::Click, target_tree: TreeId::ROOT, target_node: id, data: None })]);
        self.settle();
    }

    /// Pulsa con el ratón, tarda en soltar y mientras tanto le tiembla la mano.
    fn slow_click(&mut self, start: &str) {
        let b = self.find(start)[0].bounds().expect("se ve");
        let at = pos2((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0);
        let button = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.run(vec![Event::PointerMoved(at)]);
        self.run(vec![button(at, true)]);
        for i in 0..30 {
            self.run(vec![Event::PointerMoved(at + vec2((i % 3) as f32 * 4.0, 2.0))]);
        }
        self.run(vec![button(at + vec2(8.0, 2.0), false)]);
        self.settle();
    }

    /// Pulsa Tab hasta llegar a lo que empieza así.
    fn tab_to(&mut self, start: &str) {
        for _ in 0..300 {
            if self.focused_name().starts_with(start) {
                return;
            }
            self.key(Key::Tab, Modifiers::NONE);
        }
        panic!("el tabulador no llega a «{start}»:\n{}", self.dump());
    }

    fn dump(&self) -> String {
        self.nodes
            .iter()
            .filter(|(_, n)| !n.is_hidden() && !Self::name(n).is_empty())
            .map(|(_, n)| format!("{:?} {:?} «{}»\n", n.role(), n.toggled(), Self::name(n)))
            .collect()
    }

    /// Lo que se va enfocando al pulsar Tab, en orden, hasta volver al principio. Las posiciones
    /// son las de antes de desplazar nada.
    fn tab_order(&mut self) -> Vec<(Rect, String)> {
        let before = self.nodes.clone();
        let mut seen = Vec::new();
        let mut out = Vec::new();
        for _ in 0..300 {
            self.key(Key::Tab, Modifiers::NONE);
            if seen.contains(&self.focus) {
                break;
            }
            seen.push(self.focus);
            if let Some((_, n)) = before.iter().find(|(id, _)| *id == self.focus) {
                let r = n.bounds().expect("sin sitio");
                out.push((Rect::from_min_max(pos2(r.x0 as f32, r.y0 as f32), pos2(r.x1 as f32, r.y1 as f32)), Self::name(n).to_string()));
            }
        }
        out
    }
}

/// Todas las pantallas, con las del asistente.
fn every_screen() -> Vec<(&'static str, Ui)> {
    let mut v: Vec<(&str, Ui)> = Page::ALL.iter().zip(["Inicio", "Programas", "Limpieza", "Arranque", "Historial vacío", "Ajustes"]).map(|(p, n)| (n, Ui::new(*p))).collect();
    for (shot, ready) in [("history", "Devolver "), ("wizard-prepare", "1. "), ("wizard", "Quitar "), ("wizard-look", "Cerrar"), ("wizard-done", "Listo")] {
        let mut ui = Ui::open(Page::Home, Some(shot));
        ui.wait_for(ready);
        v.push((shot, ui));
    }
    v
}

/// Ningún control sin nombre, ni dos con el mismo nombre y el mismo papel (harían cosas distintas).
#[test]
fn cada_control_tiene_su_nombre() {
    for (screen, ui) in every_screen() {
        let mut names: Vec<(String, String)> = Vec::new();
        for (_, n) in ui.nodes.iter().filter(|(_, n)| !n.is_hidden() && n.supports_action(Action::Click) && n.role() != Role::ScrollBar) {
            let name = Ui::name(n);
            // Los iconos son letras de una zona privada de la fuente: no se pueden leer.
            assert!(name.chars().any(char::is_alphanumeric), "{screen}: un {:?} sin nombre («{name}») en {:?}", n.role(), n.bounds());
            let key = (format!("{:?}", n.role()), name.to_string());
            assert!(!names.contains(&key), "{screen}: dos {key:?}");
            names.push(key);
        }
    }
}

/// De arriba abajo y de izquierda a derecha, como se ve. La barra lateral va primero y la ficha,
/// que es otra columna, después de su lista.
#[test]
fn el_tabulador_sigue_lo_que_se_ve() {
    for (screen, mut ui) in every_screen() {
        let side = if screen.starts_with("wizard") { 0.0 } else { 212.0 };
        let order: Vec<(Rect, String)> = ui.tab_order().into_iter().filter(|(r, _)| r.left() >= side).collect();
        for w in order.windows(2) {
            let ((a, an), (b, bn)) = (&w[0], &w[1]);
            let same_row = (a.top() - b.top()).abs() < 22.0;
            // La casilla de un grupo está a la izquierda de su cabecera.
            assert!(if same_row { b.left() > a.left() } else { b.top() > a.top() }, "{screen}: de «{an}» {a:?} se salta a «{bn}» {b:?}");
        }
    }
}

#[test]
fn cada_casilla_de_la_revision_dice_que_quita() {
    let mut ui = Ui::new(Page::Cleanup);
    ui.click("Pixel Forge Studio, ");
    let boxes: Vec<(String, Option<Toggled>)> = ui.find("Pixel Forge Studio, ").iter().filter(|n| n.role() == Role::CheckBox).map(|n| (Ui::name(n).to_string(), n.toggled())).collect();
    assert!(boxes.len() >= 3, "{boxes:?}");
    for (name, toggled) in &boxes {
        assert!([", es suyo, ", ", parece suyo, ", ", no es seguro, "].iter().any(|t| name.contains(t)), "{name}");
        assert!(name.contains('\\') && toggled.is_some(), "{name}");
    }
    let data = boxes.iter().find(|(n, _)| n.ends_with(r"C:\ProgramData\Pixel Forge Studio")).expect("falta la de ProgramData");
    assert!(data.0.contains(" 1,2 GB, "), "{data:?}");
    assert_eq!(ui.find("Marcar todo: Pixel Forge Studio")[0].toggled(), Some(Toggled::Mixed));

    // Lo que se despliega en «¿Por qué?» se puede leer.
    let read = |ui: &Ui| ui.nodes.iter().filter(|(_, n)| n.role() == Role::Label).map(|(_, n)| Ui::name(n).to_string()).collect::<Vec<_>>();
    let before = read(&ui);
    ui.click("¿Por qué? Pixel Forge Studio, C:\\ProgramData");
    let new: Vec<String> = read(&ui).into_iter().filter(|t| !before.contains(t)).collect();
    assert!(new.len() >= 2, "{new:?}");
    assert!(new.iter().any(|t| t.ends_with("suyo.")), "{new:?}");
}

#[test]
fn la_lista_de_programas_dice_si_esta_marcado() {
    let mut ui = Ui::new(Page::Programs);
    ui.tab_to("Programas");
    while ui.focused().is_some_and(|n| n.role() != Role::List) {
        ui.key(Key::Tab, Modifiers::NONE);
        ui.tab_to("Programas");
    }
    // Sin ninguno elegido, el anillo rodea la lista.
    let info = crate::theme::Palette::of_ctx(&ui.ctx).info;
    let ring = |ui: &Ui| ui.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.stroke.color == info && r.rect.width() > 500.0));
    assert!(ring(&ui), "no se ve el foco en la lista");
    ui.key(Key::ArrowDown, Modifiers::NONE);
    assert!(ui.focused_name().starts_with("Hollow Grove, 6,0 GB, ") && ui.focused_name().contains(", sin marcar, 1 de "), "{}", ui.focused_name());
    ui.key(Key::Space, Modifiers::NONE);
    assert!(ui.focused_name().contains(", marcado, "), "{}", ui.focused_name());
    let tick = ui.find("Marcar Hollow Grove");
    assert!(tick.len() == 1 && tick[0].role() == Role::CheckBox && tick[0].toggled() == Some(Toggled::True));
    assert_eq!(ui.find("Desinstalar: Hollow Grove")[0].role(), Role::Button);
    // Los datos de la ficha y lo que no está bien.
    assert!(!ui.find("Ocupa: 6,0 GB").is_empty() && !ui.find("Instalador: ").is_empty());
    assert!(ui.nodes.iter().any(|(_, n)| n.role() == Role::ListItem && Ui::name(n).ends_with(", se desinstala mal")) || {
        ui.click("Se desinstalan mal");
        ui.nodes.iter().any(|(_, n)| n.role() == Role::ListItem && Ui::name(n).ends_with(", se desinstala mal"))
    });
}

#[test]
fn los_interruptores_de_arranque_dicen_de_que_son() {
    let ui = Ui::new(Page::Startup);
    let s = ui.find("Discord, arranca con Windows");
    assert!(s.len() == 1 && s[0].role() == Role::Switch && s[0].toggled() == Some(Toggled::True));
}

#[test]
fn devolver_va_antes_que_borrar_y_el_dialogo_no_pierde_el_foco() {
    let mut ui = Ui::open(Page::Home, Some("history"));
    ui.wait_for("Devolver ");
    let order: Vec<String> = ui.tab_order().into_iter().map(|(_, n)| n).collect();
    let at = |s: &str| order.iter().position(|n| n.starts_with(s)).unwrap_or_else(|| panic!("{s}: {order:?}"));
    assert!(at("Devolver ") < at("Vaciar ya ") && at("Devolver ") < at("Vaciar todo"), "{order:?}");
    assert!(order.iter().rposition(|n| n.starts_with("Devolver ")).unwrap() < at("Vaciar todo"), "{order:?}");

    ui.tab_to("Vaciar todo");
    ui.key(Key::Enter, Modifiers::NONE);
    // Se abre en la respuesta que no borra, y el tabulador no sale del diálogo.
    assert_eq!(ui.focused_name(), "Cancelar");
    for (modifiers, want) in [(Modifiers::SHIFT, "Vaciar todo"), (Modifiers::NONE, "Cancelar")] {
        ui.key(Key::Tab, modifiers);
        assert_eq!(ui.focused_name(), want);
    }
    assert!(ui.nodes.iter().any(|(_, n)| n.role() == Role::AlertDialog && Ui::name(n) == "¿Vaciar todo lo guardado?"));
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(ui.find("¿Vaciar todo").is_empty());
    assert_eq!(ui.focused_name(), "Vaciar todo");
}

/// Un aviso flotante se pone por encima de la barra de abajo: no tapa sus botones.
#[test]
fn un_aviso_no_tapa_los_botones_de_abajo() {
    let mut ticked = Ui::new(Page::Programs);
    ticked.app.list.checked = ticked.app.inv.programs.iter().take(3).map(|p| p.id.clone()).collect();
    let mut screens = vec![("programs", ticked)];
    for (shot, ready) in [("wizard-prepare", "1. "), ("wizard", "Quitar "), ("wizard-done", "Listo"), ("batch", "Volver a la lista")] {
        let mut ui = Ui::open(Page::Home, Some(shot));
        ui.wait_for(ready);
        screens.push((shot, ui));
    }
    for (screen, mut ui) in screens {
        let ctx = ui.ctx.clone();
        ui.app.toast(&ctx, crate::app::ToastKind::Error, "El disco está lleno y no cabe nada más. ".repeat(9));
        ui.settle();
        let notice = ui.find("Cerrar el aviso: ")[0].bounds().expect("se ve");
        let buttons: Vec<f64> = ui.nodes.iter().filter(|(_, n)| !n.is_hidden() && n.role() == Role::Button).filter_map(|(_, n)| n.bounds()).map(|b| b.y0).filter(|y| *y > 725.0).collect();
        assert!(!buttons.is_empty(), "{screen}: no hay barra");
        assert!(buttons.iter().all(|y| notice.y1 < *y), "{screen}: el aviso llega a {} y hay botones en {buttons:?}", notice.y1);
    }
}

/// Antes de borrar lo guardado que ya caducó, se dice al abrir Raíz, no solo en el historial.
#[test]
fn lo_que_se_va_a_borrar_se_dice_al_abrir() {
    let mut ui = Ui::new(Page::Home);
    let now = chrono::Utc::now();
    let kept = |id: &str, name: &str, notice, personal| raiz_core::quarantine::Record { id: id.into(), program_name: name.into(), created: now - chrono::Duration::days(8), bytes: 3 << 20, expiry_notice: notice, personal, ..Default::default() };
    let some = vec![kept("a", "Foo", Some(now), false), kept("b", "Bar", Some(now), false), kept("c", "Bar", Some(now), false), kept("d", "Mío", None, true), kept("e", "Nuevo", None, false)];
    let notice = "Cerrar el aviso: Desde ";
    for _ in 0..2 {
        // Se vuelve a leer lo guardado a menudo: se dice una sola vez.
        ui.app.tx.send(crate::worker::Msg::Records(some.clone()));
        ui.settle();
        let said: Vec<&str> = ui.find(notice).into_iter().map(Ui::name).collect();
        assert!(said.len() == 1 && said[0].contains(" lo que guardó de Foo y Bar. "), "{said:?}");
        assert!(!ui.find("9,0 MB se borran desde ").is_empty(), "{}", ui.dump());
    }
    // Si luego caduca algo más, también.
    ui.click(notice);
    assert!(ui.find(notice).is_empty());
    ui.app.tx.send(crate::worker::Msg::Records(vec![kept("a", "Foo", Some(now), false), kept("e", "Nuevo", Some(now), false)]));
    ui.settle();
    assert!(Ui::name(ui.find(notice)[0]).contains(" lo que guardó de Nuevo. "));
    // Cada cosa con su día: primero, y en Inicio solo, lo que se borra antes.
    let ago = |h: i64| Some(now - chrono::Duration::hours(h));
    ui.app.tx.send(crate::worker::Msg::Records(vec![kept("f", "Tarde", ago(0), false), kept("g", "Pronto", ago(24), false)]));
    ui.settle();
    let said: Vec<&str> = ui.find(notice).into_iter().map(Ui::name).collect();
    assert!(said.iter().any(|t| t.contains("Desde hoy, ") && t.contains(" lo que guardó de Pronto. ")), "{said:?}");
    assert!(said.iter().any(|t| t.contains("Desde mañana, ") && t.contains(" lo que guardó de Tarde. ")), "{said:?}");
    assert!(!ui.find("3,0 MB se borran desde hoy").is_empty(), "{}", ui.dump());
    // Sin nada a punto de irse, Inicio dice lo de siempre.
    ui.app.tx.send(crate::worker::Msg::Records(vec![kept("e", "Nuevo", None, false)]));
    ui.settle();
    assert!(!ui.find("3,0 MB guardados por si acaso").is_empty(), "{}", ui.dump());
}

/// Hay quien tarda en soltar el botón, y equipos en los que entre dos imágenes pasa un segundo.
#[test]
fn un_clic_lento_tambien_es_un_clic() {
    let mut ui = Ui::new(Page::Home);
    ui.slow_click("Programas");
    assert!(ui.app.page == Page::Programs, "{}", ui.dump());
}

#[test]
fn lo_que_se_busca_y_esta_en_otro_filtro_se_encuentra() {
    let mut ui = Ui::new(Page::Programs);
    ui.app.list.query = "visual c++".into();
    ui.settle();
    assert_eq!(ui.find("No está en este filtro").len(), 1, "{}", ui.dump());
    ui.click("Ver en «Componentes»");
    assert!(!ui.find("Microsoft Visual C++").is_empty(), "{}", ui.dump());
    ui.app.list.query = "no hay nada que se llame así".into();
    ui.settle();
    assert_eq!((ui.find("Nada con ese nombre").len(), ui.find("Ver en ").len()), (1, 0));
}

/// También al terminar con un programa: lo que no se puede deshacer se pregunta antes.
#[test]
fn borrar_ya_lo_guardado_se_pregunta() {
    let mut ui = Ui::open(Page::Home, Some("wizard-done"));
    ui.wait_for("Borrar ya esos");
    ui.click("Borrar ya esos");
    assert_eq!(ui.focused_name(), "Cancelar");
    ui.key(Key::Escape, Modifiers::NONE);
    assert_eq!((ui.find("¿Borrar esos").len(), ui.find("Borrar ya esos").len()), (0, 1), "cancelar lo deja como estaba");
    ui.click("Borrar ya esos");
    ui.key(Key::Tab, Modifiers::NONE);
    assert_eq!(ui.focused_name(), "Borrar");
    ui.key(Key::Enter, Modifiers::NONE);
    let from = Instant::now();
    while !ui.find("Borrar ya esos").is_empty() {
        assert!(from.elapsed() < Duration::from_secs(60), "no lo borra:\n{}", ui.dump());
        std::thread::sleep(Duration::from_millis(5));
        ui.run(Vec::new());
    }
    assert!(ui.find("Devolver los restos").is_empty(), "ya no hay nada que devolver");
}

#[test]
fn el_tabulador_desplaza_hasta_lo_que_no_se_ve() {
    for (page, last) in [(Page::Cleanup, "Limpiar "), (Page::Startup, "2 servicios"), (Page::Settings, "Licencias")] {
        let mut ui = Ui::new(page);
        ui.tab_to(last);
        ui.settle();
        let r = ui.focused().and_then(|n| n.bounds()).expect("sin foco");
        assert!(r.y0 >= 0.0 && r.y1 <= 800.0, "«{last}» se queda fuera: {r:?}");
    }
}
