//! One window, shared project, tabbed workspaces. Edits use the engine exclusively.
mod authoring;
mod canvas;
mod i18n;
mod library;
use egui::{Align2, Color32, FontId, Rect, Stroke, Vec2};
use pcbcraft_doc::{Id, PinRef, Project, TEMPLATES};
use pcbcraft_geom::Point;
use pcbcraft_mcp::SharedSession;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Schematic,
    Pcb,
    Libraries,
    Checks,
}
#[derive(Clone, Serialize, Deserialize)]
struct Preferences {
    dark: bool,
    grid: bool,
    accent: [u8; 3],
    #[serde(default)]
    language: i18n::Lang,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            dark: true,
            grid: true,
            accent: [91, 224, 188],
            language: i18n::Lang::default(),
        }
    }
}
#[derive(Clone)]
enum Tool {
    Select,
    Place(String),
    LibraryPlace(String, String, Box<pcbcraft_library::SymbolDefinition>),
    CustomPlace(String, Box<pcbcraft_library::SymbolDefinition>),
    Wire(Option<PinRef>),
    Route(Option<(Id, String)>),
    Move,
    Cutout,
}
#[derive(Clone, Copy)]
struct Camera {
    center: Point,
    zoom: f32,
}
impl Camera {
    fn screen(self, p: Point, rect: Rect) -> egui::Pos2 {
        rect.center()
            + Vec2::new(
                (p.x - self.center.x) as f32 * self.zoom,
                (p.y - self.center.y) as f32 * self.zoom,
            )
    }
    fn world(self, p: egui::Pos2, rect: Rect) -> Point {
        Point::new(
            self.center.x + (p.x - rect.center().x) as f64 / self.zoom as f64,
            self.center.y + (p.y - rect.center().y) as f64 / self.zoom as f64,
        )
    }
}
pub struct App {
    session: SharedSession,
    project: Project,
    revision: u64,
    checks: Value,
    tab: Tab,
    tool: Tool,
    selected: Option<Id>,
    selected_unit: u32,
    route_layer: pcbcraft_doc::Layer,
    preferences: Preferences,
    appearance: bool,
    palette: bool,
    schematic: Camera,
    pcb: Camera,
    drag: Option<(Id, Point)>,
    drag_offset: Point,
    cursor: Option<Point>,
    message: String,
    message_a11y: String,
    value: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    cutout_radius: f64,
    path: String,
    saved_revision: Option<u64>,
    command: String,
    params: String,
    command_open: bool,
    capture: Option<String>,
    frames: u32,
    fonts_ready: bool,
    library: library::Browser,
}
impl App {
    pub fn with_project_path(mut self, path: Option<String>) -> Self {
        if let Some(path) = path {
            self.path = path;
            self.saved_revision = self.session.lock().ok().map(|s| s.revision);
        }
        self
    }
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        session: SharedSession,
        capture: Option<String>,
        tab: Option<&str>,
        light: bool,
    ) -> Self {
        let mut preferences: Preferences = cc
            .storage
            .and_then(|s| eframe::get_value(s, "preferences"))
            .unwrap_or_default();
        if light {
            preferences.dark = false;
        }
        if let Some(text) = cc
            .storage
            .and_then(|storage| storage.get_string("recovery"))
            && text.len() <= pcbcraft_io_limit()
            && let Ok(project) = serde_json::from_str::<Project>(&text)
            && project.validate().is_ok()
            && let Ok(mut current) = session.lock()
            && current.revision == 0
            && current.project.components.is_empty()
        {
            let _ = current.replace(project);
        }
        let mut app = Self::create(session, preferences, capture, tab);
        if !app.project.components.is_empty() {
            let initial = app.tab;
            app.tab = Tab::Schematic;
            app.fit();
            app.tab = Tab::Pcb;
            app.fit();
            app.tab = initial;
        }
        app
    }
    fn create(
        session: SharedSession,
        preferences: Preferences,
        capture: Option<String>,
        tab: Option<&str>,
    ) -> Self {
        let lang = preferences.language;
        let project = session
            .lock()
            .map(|s| s.project.clone())
            .unwrap_or_default();
        let width = project.board.width;
        let height = project.board.height;
        let library = library::Browser {
            editor: authoring::initial_editor(tab, &project),
            ..Default::default()
        };
        Self {
            session,
            project,
            revision: u64::MAX,
            checks: json!({}),
            tab: match tab {
                Some("pcb") => Tab::Pcb,
                Some("checks") => Tab::Checks,
                Some("libraries" | "project-library" | "symbol-editor" | "footprint-editor") => {
                    Tab::Libraries
                }
                _ => Tab::Schematic,
            },
            tool: Tool::Select,
            selected: None,
            selected_unit: 1,
            route_layer: pcbcraft_doc::Layer::Front,
            preferences,
            appearance: false,
            palette: false,
            schematic: Camera {
                center: Point::new(40.0, 24.0),
                zoom: 11.0,
            },
            pcb: Camera {
                center: Point::new(30.0, 20.0),
                zoom: 15.0,
            },
            drag: None,
            drag_offset: Point::default(),
            cursor: None,
            message: i18n::t(
                lang,
                "Ready · A add · W wire · X route · M move · R rotate · E properties",
            ),
            message_a11y: i18n::t_logical(
                lang,
                "Ready · A add · W wire · X route · M move · R rotate · E properties",
            )
            .to_owned(),
            value: String::new(),
            x: 0.0,
            y: 0.0,
            width,
            height,
            cutout_radius: 1.6,
            path: "design.pcbcraft".into(),
            saved_revision: None,
            command: "component.add".into(),
            params: "{\"kind\":\"resistor\",\"position\":{\"x\":30,\"y\":20}}".into(),
            command_open: false,
            capture,
            frames: 0,
            fonts_ready: false,
            library,
        }
    }
    fn tr(&self, key: &'static str) -> String {
        i18n::t(self.preferences.language, key)
    }
    fn trf(&self, key: &'static str, args: &[&str]) -> String {
        i18n::tf(self.preferences.language, key, args)
    }
    fn set_status_t(&mut self, key: &'static str) {
        let lang = self.preferences.language;
        self.message = i18n::t(lang, key);
        self.message_a11y = i18n::t_logical(lang, key).to_owned();
    }
    fn set_status_tf(&mut self, key: &'static str, args: &[&str]) {
        let lang = self.preferences.language;
        self.message = i18n::tf(lang, key, args);
        self.message_a11y = i18n::tf_logical(lang, key, args);
    }
    fn set_status_raw(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.message_a11y = text.clone();
        self.message = text;
    }
    fn ensure_fonts(&mut self, ctx: &egui::Context) {
        if self.fonts_ready {
            return;
        }
        self.fonts_ready = true;
        let mut fonts = egui::FontDefinitions::default();
        let mut added = false;

        #[cfg(has_hebrew_craft_font)]
        {
            const HEBREW_NAME: &str = "Noto Sans Hebrew";
            let bytes: &[u8] = include_bytes!(env!("HEBREW_CRAFT_FONT_PATH"));
            if bytes.len() as u64 <= MAX_FONT_BYTES
                && try_insert_validated_font(&mut fonts, HEBREW_NAME, bytes.to_vec())
            {
                added = true;
            }
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            const CANDIDATES: [(&str, &str); 10] = [
                (
                    "Arial Hebrew",
                    "/System/Library/Fonts/Supplemental/Arial Hebrew.ttf",
                ),
                ("SF Hebrew", "/System/Library/Fonts/SFHebrew.ttf"),
                ("Arial Hebrew Local", "/Library/Fonts/Arial Hebrew.ttf"),
                (
                    "Noto Sans Hebrew",
                    "/usr/share/fonts/truetype/noto/NotoSansHebrew-Regular.ttf",
                ),
                (
                    "Noto Sans Hebrew Variable",
                    "/usr/share/fonts/truetype/noto/NotoSansHebrew[wdth,wght].ttf",
                ),
                (
                    "Noto Sans Hebrew Arch",
                    "/usr/share/fonts/noto/NotoSansHebrew-Regular.ttf",
                ),
                (
                    "Noto Sans Hebrew Arch Variable",
                    "/usr/share/fonts/noto/NotoSansHebrew[wdth,wght].ttf",
                ),
                (
                    "DejaVu Sans",
                    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                ),
                ("Arial", "C:\\Windows\\Fonts\\arial.ttf"),
                ("Segoe UI", "C:\\Windows\\Fonts\\segoeui.ttf"),
            ];
            let mut user_paths: Vec<(String, std::path::PathBuf)> = Vec::new();
            for var in ["XDG_DATA_HOME", "HOME"] {
                if let Ok(base) = std::env::var(var) {
                    let base = base.trim();
                    if base.is_empty() {
                        continue;
                    }
                    let fonts_dir = if var == "HOME" {
                        vec![
                            std::path::PathBuf::from(base).join(".local/share/fonts"),
                            std::path::PathBuf::from(base).join("Library/Fonts"),
                        ]
                    } else {
                        vec![std::path::PathBuf::from(base).join("fonts")]
                    };
                    for dir in fonts_dir {
                        for file in [
                            "NotoSansHebrew-Regular.ttf",
                            "NotoSansHebrew[wdth,wght].ttf",
                        ] {
                            user_paths.push((format!("User {file}"), dir.join(file)));
                        }
                    }
                }
            }
            for (name, path) in CANDIDATES
                .iter()
                .map(|(n, p)| ((*n).to_string(), std::path::PathBuf::from(p)))
                .chain(user_paths)
            {
                if fonts.font_data.contains_key(&name) {
                    continue;
                }
                if std::fs::metadata(&path).is_ok_and(|m| m.len() == 0 || m.len() > MAX_FONT_BYTES)
                {
                    continue;
                }
                if let Ok(bytes) = std::fs::read(&path)
                    && try_insert_validated_font(&mut fonts, &name, bytes)
                {
                    added = true;
                }
            }
        }

        if added {
            ctx.set_fonts(fonts);
        }
    }
    fn refresh(&mut self) {
        let snapshot = self.session.lock().ok().and_then(|s| {
            if s.revision != self.revision {
                Some((s.project.clone(), s.revision, s.checks()))
            } else {
                None
            }
        });
        if let Some((p, r, checks)) = snapshot {
            self.project = p;
            self.revision = r;
            self.checks = checks;
            if self
                .selected
                .is_some_and(|id| !self.project.ids().any(|present| present == id))
            {
                self.selected = None;
            }
            self.width = self.project.board.width;
            self.height = self.project.board.height;
            self.load_properties();
        }
    }
    fn run(&mut self, command: &str, params: Value) {
        let lang = self.preferences.language;
        let result = self
            .session
            .lock()
            .map_err(|_| i18n::t(lang, "Session unavailable"))
            .and_then(|mut s| {
                s.execute(command, params, Some(self.revision))
                    .map_err(|e| e.to_string())
            });
        match result {
            Ok(v) => {
                self.set_status_tf("{} · committed", &[command]);
                if let Some(skipped) = v
                    .pointer("/result/unassigned_components")
                    .and_then(Value::as_array)
                    && !skipped.is_empty()
                {
                    let count = skipped.len().to_string();
                    self.set_status_tf(
                        "{} library symbols need a footprint assignment in Libraries",
                        &[&count],
                    );
                }
                if let Some(id) = v.pointer("/result/id").and_then(Value::as_u64) {
                    if self.selected != Some(id) {
                        self.selected_unit = 1;
                    }
                    self.selected = Some(id);
                }
            }
            Err(e) => self.set_status_raw(e),
        }
        self.refresh();
    }
    fn tool_call(&mut self, name: &str, args: Value) -> bool {
        let result = pcbcraft_mcp::call_tool(&self.session, name, &args);
        let success = result.get("isError").and_then(Value::as_bool) != Some(true);
        if success {
            self.set_status_tf("{} · complete", &[name]);
        } else if let Some(err) = result.pointer("/content/0/text").and_then(Value::as_str) {
            self.set_status_raw(err);
        } else {
            self.set_status_t("operation failed");
        }
        self.refresh();
        if success && (name == "save" || name == "open") {
            self.saved_revision = Some(self.revision);
        }
        success
    }
    fn accent(&self) -> Color32 {
        if !self.preferences.dark && self.preferences.accent == [91, 224, 188] {
            return Color32::from_rgb(18, 135, 110);
        }
        Color32::from_rgb(
            self.preferences.accent[0],
            self.preferences.accent[1],
            self.preferences.accent[2],
        )
    }
    fn surface(&self) -> Color32 {
        if self.preferences.dark {
            Color32::from_rgb(20, 29, 43)
        } else {
            Color32::from_rgb(245, 247, 251)
        }
    }
    fn muted(&self) -> Color32 {
        if self.preferences.dark {
            Color32::from_rgb(140, 157, 182)
        } else {
            Color32::from_rgb(88, 104, 128)
        }
    }
    fn ink(&self) -> Color32 {
        if self.preferences.dark {
            Color32::from_rgb(225, 234, 247)
        } else {
            Color32::from_rgb(34, 48, 68)
        }
    }
    fn select(&mut self, id: Option<Id>) {
        self.selected = id;
        self.selected_unit = 1;
        self.load_properties();
    }
    fn load_properties(&mut self) {
        if let Some(id) = self.selected {
            if let Some(c) = self.project.component(id) {
                if c.unit_placement(self.selected_unit).is_none() {
                    self.selected_unit = 1;
                }
                self.value = c.value.clone();
                let position = c
                    .unit_placement(self.selected_unit)
                    .map(|p| p.0)
                    .unwrap_or(c.position);
                self.x = position.x;
                self.y = position.y;
            } else if let Some(f) = self.project.footprint(id) {
                self.x = f.position.x;
                self.y = f.position.y;
                if let Some(c) = self.project.component(f.component) {
                    self.value = c.value.clone();
                }
            }
        }
    }
    fn change_tab(&mut self, tab: Tab) {
        if tab == Tab::Pcb
            && let Some(c) = self.selected.and_then(|id| self.project.component(id))
        {
            self.selected = self
                .project
                .board
                .footprints
                .iter()
                .find(|f| f.component == c.id)
                .map(|f| f.id);
        }
        if (tab == Tab::Schematic || tab == Tab::Libraries)
            && let Some(f) = self.selected.and_then(|id| self.project.footprint(id))
        {
            self.selected = Some(f.component);
        }
        self.tab = tab;
        self.tool = Tool::Select;
        self.drag = None;
        self.load_properties();
    }
    fn rotate(&mut self) {
        if let Some(id) = self.selected {
            if let Some(c) = self.project.component(id) {
                self.run(
                    "component.rotate",
                    json!({"id":id,"unit":self.selected_unit,"degrees":c.unit_placement(self.selected_unit).map(|p|p.1).unwrap_or(c.rotation)+90.0}),
                );
            } else if let Some(f) = self.project.footprint(id) {
                self.run(
                    "footprint.rotate",
                    json!({"id":id,"degrees":f.rotation+90.0}),
                );
            }
        }
    }
    fn shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() || ctx.current_pass_index() > 0 {
            return;
        }
        ctx.input(|i| {
            if i.modifiers.command {
                if i.key_pressed(egui::Key::Z) {
                    self.tool_call(if i.modifiers.shift { "redo" } else { "undo" }, json!({}));
                }
                if i.key_pressed(egui::Key::Y) {
                    self.tool_call("redo", json!({}));
                }
                if i.key_pressed(egui::Key::S) {
                    self.tool_call("save", json!({"path":self.path}));
                }
                if i.key_pressed(egui::Key::K) {
                    self.command_open = !self.command_open;
                }
                return;
            }
            if i.key_pressed(egui::Key::A) && self.tab == Tab::Schematic {
                self.palette = true;
            }
            if i.key_pressed(egui::Key::W) && self.tab == Tab::Schematic {
                self.tool = Tool::Wire(None);
            }
            if i.key_pressed(egui::Key::X) && self.tab == Tab::Pcb {
                self.tool = Tool::Route(None);
            }
            if i.key_pressed(egui::Key::M) {
                self.select_hover();
                self.tool = Tool::Move;
            }
            if i.key_pressed(egui::Key::R) {
                self.select_hover();
                self.rotate();
            }
            if i.key_pressed(egui::Key::E) {
                self.select_hover();
                self.appearance = false;
                self.load_properties();
            }
            if i.key_pressed(egui::Key::Home) {
                self.fit();
            }
            if i.key_pressed(egui::Key::Escape) {
                self.tool = Tool::Select;
                self.drag = None;
                self.palette = false;
            }
            if i.key_pressed(egui::Key::Delete)
                && let Some(id) = self.selected
            {
                self.run("object.delete", json!({"id":id}));
                self.select(None);
            }
        });
    }
    fn style(&self, ctx: &egui::Context) {
        let mut visuals = if self.preferences.dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        visuals.panel_fill = if self.preferences.dark {
            Color32::from_rgb(17, 24, 36)
        } else {
            Color32::from_rgb(235, 239, 245)
        };
        visuals.window_fill = self.surface();
        visuals.selection.bg_fill = self.accent().gamma_multiply(0.25);
        visuals.selection.stroke = Stroke::new(1.0, self.accent());
        craft_ui::theme::WidgetPalette {
            noninteractive: self.surface(),
            inactive: self.surface(),
            hovered: if self.preferences.dark {
                Color32::from_rgb(37, 53, 73)
            } else {
                Color32::from_rgb(215, 225, 236)
            },
            active: self.accent().gamma_multiply(0.25),
            open: self.surface(),
        }
        .apply_to(
            &mut visuals.widgets,
            egui::CornerRadius::same(6),
            Stroke::new(1.0, self.ink()),
        );
        ctx.set_visuals(visuals);
        ctx.style_mut_of(ctx.theme(), |s| {
            s.spacing.item_spacing = Vec2::new(8.0, 8.0);
            s.spacing.button_padding = Vec2::new(10.0, 6.0);
        });
    }
    fn header(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("header").exact_size(118.0).show(ui, |ui| {
            ui.add_space(7.0);
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                ui.label(
                    egui::RichText::new("PCBCraft")
                        .size(22.0)
                        .strong()
                        .color(self.accent()),
                );
                ui.label(egui::RichText::new("/").color(self.muted()));
                ui.label(egui::RichText::new(&self.project.name).size(16.0));
                if self.saved_revision != Some(self.revision) {
                    ui.label(egui::RichText::new("*").color(self.accent()));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let lang = self.preferences.language;
                    if i18n::button(ui, lang, "Appearance").clicked() {
                        self.appearance = !self.appearance;
                    }
                    if i18n::button(ui, lang, "Save  Ctrl+S").clicked() {
                        self.tool_call("save", json!({"path":self.path}));
                    }
                    if i18n::button(ui, lang, "Redo").clicked() {
                        self.tool_call("redo", json!({}));
                    }
                    if i18n::button(ui, lang, "Undo").clicked() {
                        self.tool_call("undo", json!({}));
                    }
                    ui.label(
                        egui::RichText::new("MCP FIRST")
                            .size(10.0)
                            .color(self.muted()),
                    );
                });
            });
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                for (tab, label_key) in [
                    (Tab::Schematic, "Schematic"),
                    (Tab::Pcb, "PCB Layout"),
                    (Tab::Libraries, "Libraries"),
                    (Tab::Checks, "Checks"),
                ] {
                    let label = self.tr(label_key);
                    let logical_label = i18n::t_logical(self.preferences.language, label_key);
                    let (_, rect) = ui.allocate_space(Vec2::new(132.0, 30.0));
                    let selected = self.tab == tab;
                    let accent = self.accent();
                    let ink = self.ink();
                    let muted = self.muted();
                    let response =
                        craft_ui::tabs::Tab::new(ui.id().with(label_key), logical_label, selected)
                            .show_at(ui, rect, |ui, response| {
                                if selected || response.hovered() {
                                    ui.painter().rect_filled(
                                        rect,
                                        6.0,
                                        accent.gamma_multiply(if selected { 0.16 } else { 0.08 }),
                                    );
                                }
                                ui.painter().text(
                                    rect.center(),
                                    Align2::CENTER_CENTER,
                                    label,
                                    FontId::proportional(13.0),
                                    if selected { ink } else { muted },
                                );
                                if selected {
                                    ui.painter().line_segment(
                                        [rect.left_bottom(), rect.right_bottom()],
                                        Stroke::new(2.0, accent),
                                    );
                                }
                            });
                    if response.clicked() {
                        self.change_tab(tab);
                    }
                }
                let lang = self.preferences.language;
                i18n::add_button(ui, lang, false, "3D Board")
                    .on_hover_text(self.tr("A real Rust 3D viewer is planned."));
            });
            let lang = self.preferences.language;
            ui.horizontal(|ui| {
                ui.add_space(12.0);
                if i18n::selectable_label(
                    ui,
                    lang,
                    matches!(self.tool, Tool::Select),
                    "Select  Esc",
                )
                .clicked()
                {
                    self.tool = Tool::Select;
                }
                match self.tab {
                    Tab::Schematic => {
                        if i18n::button(ui, lang, "Add symbol  A").clicked() {
                            self.palette = !self.palette;
                        }
                        if i18n::selectable_label(
                            ui,
                            lang,
                            matches!(self.tool, Tool::Wire(_)),
                            "Wire  W",
                        )
                        .clicked()
                        {
                            self.tool = Tool::Wire(None);
                        }
                        if i18n::button(ui, lang, "Sync to PCB >").clicked() {
                            self.run("board.sync", json!({}));
                            self.change_tab(Tab::Pcb);
                        }
                    }
                    Tab::Pcb => {
                        egui::ComboBox::from_id_salt("route-layer")
                            .selected_text(self.route_layer.name())
                            .width(64.0)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.route_layer,
                                    pcbcraft_doc::Layer::Front,
                                    "F.Cu",
                                );
                                ui.selectable_value(
                                    &mut self.route_layer,
                                    pcbcraft_doc::Layer::Back,
                                    "B.Cu",
                                );
                            });
                        if i18n::selectable_label(
                            ui,
                            lang,
                            matches!(self.tool, Tool::Route(_)),
                            "Route  X",
                        )
                        .clicked()
                        {
                            self.tool = Tool::Route(None);
                        }
                        if i18n::button(ui, lang, "Sync schematic").clicked() {
                            self.run("board.sync", json!({}));
                        }
                        if i18n::selectable_label(
                            ui,
                            lang,
                            matches!(self.tool, Tool::Cutout),
                            "Circular cutout",
                        )
                        .clicked()
                        {
                            self.tool = Tool::Cutout;
                        }
                    }
                    _ => {}
                }
                if i18n::button(ui, lang, "Move  M").clicked() {
                    self.tool = Tool::Move;
                }
                if i18n::button(ui, lang, "Rotate  R").clicked() {
                    self.rotate();
                }
                if i18n::button(ui, lang, "Fit").clicked() {
                    self.fit();
                }
                if i18n::button(ui, lang, "Commands  Ctrl+K").clicked() {
                    self.command_open = !self.command_open;
                }
            });
        });
    }
    fn fit(&mut self) {
        if self.tab == Tab::Pcb {
            self.pcb.center = Point::new(
                self.project.board.width / 2.0,
                self.project.board.height / 2.0,
            );
            self.pcb.zoom = (700.0 / self.project.board.width.max(self.project.board.height))
                .clamp(1.0, 60.0) as f32;
        } else {
            let (mut xmin, mut ymin, mut xmax, mut ymax) = (
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            );
            for c in self
                .project
                .components
                .iter()
                .flat_map(|c| c.schematic_views())
            {
                for point in c.drawing_points() {
                    let point = c.position.offset(point.rotate(-c.rotation));
                    xmin = xmin.min(point.x - 4.0);
                    xmax = xmax.max(point.x + 4.0);
                    ymin = ymin.min(point.y - 4.0);
                    ymax = ymax.max(point.y + 4.0);
                }
            }
            if xmin.is_finite() {
                self.schematic.center = Point::new((xmin + xmax) / 2.0, (ymin + ymax) / 2.0);
                self.schematic.zoom = (650.0 / (xmax - xmin).max((ymax - ymin) * 1.5).max(10.0))
                    .clamp(2.0, 35.0) as f32;
            }
        }
    }
    fn browser(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("browser")
            .default_size(210.0)
            .min_size(170.0)
            .show(ui, |ui| {
                let lang = self.preferences.language;
                let muted = self.muted();
                ui.add_space(12.0);
                i18n::rich_label(ui, lang, "PROJECT", |r| r.size(10.0).color(muted));
                ui.label(egui::RichText::new(&self.project.name).strong());
                ui.add_space(12.0);
                if self.palette {
                    i18n::rich_label(ui, lang, "Add symbol", |r| r.strong());
                    if i18n::button(ui, lang, "Browse KiCad libraries →").clicked() {
                        self.change_tab(Tab::Libraries);
                        self.palette = false;
                    }
                    for t in TEMPLATES {
                        if i18n::button(ui, lang, t.label).clicked() {
                            self.change_tab(Tab::Schematic);
                            self.tool = Tool::Place(t.kind.into());
                            self.palette = false;
                        }
                    }
                    ui.separator();
                }
                i18n::rich_label(ui, lang, "COMPONENTS", |r| r.size(10.0).color(muted));
                for c in self.project.components.clone() {
                    let id = if self.tab == Tab::Pcb {
                        self.project
                            .board
                            .footprints
                            .iter()
                            .find(|f| f.component == c.id)
                            .map(|f| f.id)
                            .unwrap_or(c.id)
                    } else {
                        c.id
                    };
                    if ui
                        .selectable_label(
                            self.selected == Some(id),
                            format!("{}   {}", c.reference, c.value),
                        )
                        .clicked()
                    {
                        self.select(Some(id));
                    }
                }
                if self.project.components.is_empty() {
                    i18n::rich_label(ui, lang, "Press A to place your first symbol", |r| {
                        r.small().color(muted)
                    });
                }
                ui.add_space(20.0);
                i18n::rich_label(ui, lang, "NETS", |r| r.size(10.0).color(muted));
                for net in &self.project.nets {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("*").color(self.accent()));
                        ui.label(&net.name);
                    });
                }
                ui.add_space(20.0);
                i18n::rich_label(ui, lang, "BOARD", |r| r.size(10.0).color(muted));
                let bw = self.project.board.width.to_string();
                let bh = self.project.board.height.to_string();
                i18n::label_fmt(ui, lang, "{} × {} mm", &[&bw, &bh]);
                i18n::label(ui, lang, "2 copper layers · 1.6 mm");
                let fp_count = self.project.board.footprints.len().to_string();
                let tr_count = self.project.board.tracks.len().to_string();
                i18n::label_fmt(
                    ui,
                    lang,
                    "{} footprints · {} segments",
                    &[&fp_count, &tr_count],
                );
                ui.add_space(20.0);
                ui.separator();
                i18n::rich_label(ui, lang, "One project. One window.", |r| {
                    r.small().color(muted)
                });
                i18n::rich_label(ui, lang, "Scroll to zoom · middle-drag to pan", |r| {
                    r.small().color(muted)
                });
            });
    }
    fn inspector(&mut self, ui: &mut egui::Ui) {
        egui::Panel::right("inspector")
            .default_size(250.0)
            .min_size(220.0)
            .show(ui, |ui| {
                let lang = self.preferences.language;
                let muted = self.muted();
                ui.add_space(12.0);
                if self.appearance {
                    i18n::heading(ui, lang, "Appearance");
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        i18n::selectable_value(ui, lang, &mut self.preferences.dark, true, "Dark");
                        i18n::selectable_value(
                            ui,
                            lang,
                            &mut self.preferences.dark,
                            false,
                            "Light",
                        );
                    });
                    i18n::checkbox(ui, lang, &mut self.preferences.grid, "Show grid");
                    i18n::label(ui, lang, "Accent color");
                    ui.color_edit_button_srgb(&mut self.preferences.accent);
                    ui.add_space(10.0);
                    i18n::label(ui, lang, "Language");
                    ui.horizontal(|ui| {
                        let before = self.preferences.language;
                        for choice in i18n::Lang::ALL {
                            ui.selectable_value(
                                &mut self.preferences.language,
                                choice,
                                choice.display_name(),
                            );
                        }
                        if self.preferences.language != before {
                            self.set_status_t(
                                "Ready · A add · W wire · X route · M move · R rotate · E properties",
                            );
                        }
                    });
                    ui.add_space(16.0);
                    i18n::wrapped_label(ui, self.preferences.language, "Appearance is saved automatically.");
                    return;
                }
                i18n::rich_label(ui, lang, "PROPERTIES", |r| r.size(10.0).color(muted));
                if let Some(id) = self.selected {
                    let c = self.project.component(id).cloned().or_else(|| {
                        self.project
                            .footprint(id)
                            .and_then(|f| self.project.component(f.component))
                            .cloned()
                    });
                    if let Some(c) = c {
                        ui.heading(&c.reference);
                        if !c.units.is_empty() && self.project.component(id).is_some() {
                            let before = self.selected_unit;
                            let unit_s = self.selected_unit.to_string();
                            egui::ComboBox::from_id_salt("selected-symbol-unit")
                                .selected_text(i18n::tf(lang, "Unit {}", &[&unit_s]))
                                .show_ui(ui, |ui| {
                                    for unit in
                                        std::iter::once(1).chain(c.units.iter().map(|u| u.unit))
                                    {
                                        let u_s = unit.to_string();
                                        i18n::selectable_value_fmt(
                                            ui,
                                            lang,
                                            &mut self.selected_unit,
                                            unit,
                                            "Unit {}",
                                            &[&u_s],
                                        );
                                    }
                                });
                            if before != self.selected_unit {
                                self.load_properties();
                            }
                        }
                        ui.label(&c.kind);
                        let id_s = id.to_string();
                        i18n::rich_label_fmt(ui, lang, "Stable ID {}", &[&id_s], |r| {
                            r.small().color(muted)
                        });
                        ui.add_space(10.0);
                        i18n::label(ui, lang, "Value");
                        ui.text_edit_singleline(&mut self.value);
                        if i18n::button(ui, lang, "Apply value").clicked() {
                            self.run("component.value", json!({"id":c.id,"value":self.value}));
                        }
                        ui.add_space(12.0);
                        i18n::label(ui, lang, "Position · mm");
                        ui.horizontal(|ui| {
                            ui.label("X");
                            ui.add(egui::DragValue::new(&mut self.x).speed(0.1));
                            ui.label("Y");
                            ui.add(egui::DragValue::new(&mut self.y).speed(0.1));
                        });
                        if i18n::button(ui, lang, "Apply position").clicked() {
                            let mut params = json!({"id":id,"position":{"x":self.x,"y":self.y}});
                            if self.project.component(id).is_some() {
                                params["unit"] = json!(self.selected_unit);
                            }
                            self.run(
                                if self.project.footprint(id).is_some() {
                                    "footprint.move"
                                } else {
                                    "component.move"
                                },
                                params,
                            );
                        }
                        if i18n::button(ui, lang, "Rotate 90°  R").clicked() {
                            self.rotate();
                        }
                        if let Some(f) = c.library_footprint.as_ref() {
                            i18n::label_fmt(ui, lang, "Footprint: {}", &[&f.definition.name]);
                        } else if c.library_symbol.is_some() {
                            i18n::label(ui, lang, "Footprint: unassigned");
                        } else {
                            i18n::label(ui, lang, "Footprint: starter package");
                        }
                        if i18n::button(ui, lang, "Assign footprint in Libraries →").clicked() {
                            self.change_tab(Tab::Libraries);
                            self.library.kind = true;
                            self.library.pending = None;
                            self.library.path.clear();
                            self.library.results = None;
                            self.library.preview = None;
                            self.library.query.clear();
                        }
                        ui.add_space(12.0);
                        i18n::label(ui, lang, "Pin / net");
                        let unassigned = self.tr("unassigned");
                        for pin in &c.pins {
                            ui.label(format!(
                                "{} · {}",
                                pin.number,
                                pin.net
                                    .map(|n| self.project.net_name(n))
                                    .unwrap_or(&unassigned)
                            ));
                        }
                    } else {
                        i18n::heading(ui, lang, "Selected object");
                        let id_s = id.to_string();
                        i18n::label_fmt(ui, lang, "Stable ID {}", &[&id_s]);
                    }
                    ui.add_space(10.0);
                    if i18n::button(ui, lang, "Delete  Del").clicked() {
                        self.run("object.delete", json!({"id":id}));
                        self.select(None);
                    }
                    ui.separator();
                } else {
                    i18n::heading(ui, lang, "Project settings");
                    i18n::wrapped_label(ui, self.preferences.language, "Select an item to inspect and edit it.");
                    ui.add_space(12.0);
                }
                i18n::rich_label(ui, lang, "BOARD GEOMETRY", |r| r.size(10.0).color(muted));
                let mm_suffix = self.tr(" mm");
                ui.horizontal(|ui| {
                    i18n::label(ui, lang, "W");
                    ui.add(
                        egui::DragValue::new(&mut self.width)
                            .speed(0.5)
                            .suffix(mm_suffix.clone()),
                    );
                });
                ui.horizontal(|ui| {
                    i18n::label(ui, lang, "H");
                    ui.add(
                        egui::DragValue::new(&mut self.height)
                            .speed(0.5)
                            .suffix(mm_suffix.clone()),
                    );
                });
                if i18n::button(ui, lang, "Apply board dimensions").clicked() {
                    self.run(
                        "board.resize",
                        json!({"width":self.width,"height":self.height}),
                    );
                }
                ui.horizontal(|ui| {
                    i18n::label(ui, lang, "Cutout radius");
                    ui.add(
                        egui::DragValue::new(&mut self.cutout_radius)
                            .speed(0.1)
                            .suffix(mm_suffix),
                    );
                });
                ui.add_space(12.0);
                i18n::rich_label(ui, lang, "CHECKS", |r| r.size(10.0).color(muted));
                let erc = self
                    .checks
                    .get("erc")
                    .and_then(Value::as_array)
                    .map(Vec::len)
                    .unwrap_or(0);
                let drc = self
                    .checks
                    .get("drc")
                    .and_then(Value::as_array)
                    .map(Vec::len)
                    .unwrap_or(0);
                let erc_s = erc.to_string();
                let drc_s = drc.to_string();
                if i18n::button_fmt(ui, lang, "{} electrical · {} board >", &[&erc_s, &drc_s])
                    .clicked()
                {
                    self.change_tab(Tab::Checks);
                }
                i18n::rich_label(ui, lang, "Initial checks; full ERC/DRC is in development.", |r| {
                    r.small().color(muted)
                });
            });
    }
    fn footer(&mut self, ui: &mut egui::Ui) {
        egui::Panel::bottom("status").show(ui, |ui| {
            let lang = self.preferences.language;
            let muted = self.muted();
            ui.horizontal(|ui| {
                let response = ui.label(egui::RichText::new(&self.message).small().color(muted));
                i18n::a11y_label(response, egui::WidgetType::Label, &self.message_a11y);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let rev_s = self.revision.to_string();
                    i18n::rich_label_fmt(ui, lang, "rev {}", &[&rev_s], |r| r.small().color(muted));
                    if let Some(p) = self.cursor {
                        let px = format!("{:.2}", p.x);
                        let py = format!("{:.2}", p.y);
                        i18n::rich_label_fmt(ui, lang, "{}, {} mm", &[&px, &py], |r| {
                            r.small().color(muted)
                        });
                    }
                });
            });
        });
        egui::Panel::bottom("files").show(ui, |ui| {
            let lang = self.preferences.language;
            ui.horizontal(|ui| {
                i18n::label(ui, lang, "Project file");
                ui.add(egui::TextEdit::singleline(&mut self.path).desired_width(260.0));
                if i18n::button(ui, lang, "Open").clicked() {
                    self.tool_call("open", json!({"path":self.path}));
                }
                if i18n::button(ui, lang, "Save").clicked() {
                    self.tool_call("save", json!({"path":self.path}));
                }
                if i18n::button(ui, lang, "Export KiCad board").clicked() {
                    let path = std::path::Path::new(&self.path)
                        .with_extension("kicad_pcb")
                        .to_string_lossy()
                        .into_owned();
                    self.tool_call("export", json!({"path":path,"format":"kicad_pcb"}));
                }
                if i18n::button(ui, lang, "LED example").clicked() {
                    self.tool_call("sample_design", json!({}));
                    self.fit();
                }
                if i18n::button(ui, lang, "New project").clicked() {
                    self.tool_call("new_design", json!({}));
                    self.select(None);
                }
            });
        });
        if self.command_open {
            egui::Panel::bottom("commands")
                .resizable(true)
                .default_size(130.0)
                .show(ui, |ui| {
                    let lang = self.preferences.language;
                    let accent = self.accent();
                    ui.horizontal(|ui| {
                        i18n::rich_label(ui, lang, "ENGINE COMMAND", |r| r.small().color(accent));
                        ui.text_edit_singleline(&mut self.command);
                        ui.add(egui::TextEdit::singleline(&mut self.params).desired_width(500.0));
                        if i18n::button(ui, lang, "Execute").clicked() {
                            match serde_json::from_str(&self.params) {
                                Ok(v) => self.run(&self.command.clone(), v),
                                Err(e) => self.set_status_raw(e.to_string()),
                            }
                        }
                    });
                    egui::ScrollArea::vertical()
                        .max_height(85.0)
                        .show(ui, |ui| {
                            for spec in pcbcraft_engine::commands() {
                                if ui
                                    .selectable_label(
                                        self.command == spec.id,
                                        format!("{}   {}", spec.id, spec.description),
                                    )
                                    .clicked()
                                {
                                    self.command = spec.id.into();
                                    self.params = "{}".into();
                                }
                            }
                        });
                });
        }
    }
    fn library(&mut self, ui: &mut egui::Ui) {
        self.library_workspaces(ui);
        let lang = self.preferences.language;
        i18n::collapsing(ui, lang, "Original starter symbols", |ui| {
            for t in TEMPLATES {
                egui::Frame::group(ui.style())
                    .inner_margin(18.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                i18n::rich_label(ui, lang, t.label, |r| r.size(18.0).strong());
                                i18n::label_fmt(ui, lang, "{} · {} · 2 pins", &[t.prefix, t.value]);
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if i18n::button(ui, lang, "Place in schematic >").clicked() {
                                        self.change_tab(Tab::Schematic);
                                        self.tool = Tool::Place(t.kind.into());
                                    }
                                },
                            );
                        });
                    });
                ui.add_space(10.0);
            }
        });
    }
    fn checks_view(&mut self, ui: &mut egui::Ui) {
        let lang = self.preferences.language;
        let accent = self.accent();
        ui.add_space(24.0);
        i18n::heading(ui, lang, "Design checks");
        i18n::wrapped_label(
            ui,
            lang,
            "Select a finding to inspect its affected object in the editor.",
        );
        ui.add_space(16.0);
        let checks = self.checks.clone();
        for (key, label_key) in [("erc", "Electrical"), ("drc", "Board")] {
            i18n::rich_label(ui, lang, label_key, |r| r.size(18.0).strong());
            if let Some(findings) = checks.get(key).and_then(Value::as_array) {
                if findings.is_empty() {
                    i18n::rich_label(ui, lang, "No findings in the implemented checks", |r| {
                        r.color(accent)
                    });
                }
                let default_finding = self.tr("finding");
                for f in findings {
                    let text = format!(
                        "{}   {}",
                        f.get("code")
                            .and_then(Value::as_str)
                            .unwrap_or(&default_finding),
                        f.get("message").and_then(Value::as_str).unwrap_or("")
                    );
                    if ui.button(text).clicked()
                        && let Some(id) = f.pointer("/objects/0").and_then(Value::as_u64)
                    {
                        self.change_tab(if key == "erc" {
                            Tab::Schematic
                        } else {
                            Tab::Pcb
                        });
                        self.select(Some(id));
                    }
                }
            }
            ui.add_space(20.0);
        }
        ui.separator();
        ui.label(
            egui::RichText::new(checks.get("scope").and_then(Value::as_str).unwrap_or(""))
                .small()
                .color(self.muted()),
        );
    }
    fn capture(&mut self, ctx: &egui::Context) {
        self.frames = self.frames.saturating_add(1);
        let library_ready = self.tab != Tab::Libraries
            || self.library.editor.mode != 0
            || (self.library.catalog.is_some()
                && (self.library.results.is_some() || self.library.path.is_empty())
                && self.library.pending.is_none());
        if self.capture.is_some() && self.frames >= 5 && library_ready {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        if let Some(path) = self.capture.clone() {
            let images = ctx.input(|i| {
                i.events
                    .iter()
                    .filter_map(|e| {
                        if let egui::Event::Screenshot { image, .. } = e {
                            Some(image.clone())
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>()
            });
            for image in images {
                let bytes: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
                if let Err(e) = image::save_buffer(
                    &path,
                    &bytes,
                    image.size[0] as u32,
                    image.size[1] as u32,
                    image::ColorType::Rgba8,
                ) {
                    self.set_status_raw(format!("capture failed: {e}"));
                    eprintln!("{}", self.message);
                }
                self.capture = None;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            ctx.request_repaint();
        }
    }
}
impl App {
    fn show(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.refresh();
        self.ensure_fonts(&ctx);
        self.style(&ctx);
        self.shortcuts(&ctx);
        self.header(ui);
        self.footer(ui);
        self.browser(ui);
        self.inspector(ui);
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(self.surface()))
            .show(ui, |ui| match self.tab {
                Tab::Schematic | Tab::Pcb => self.canvas(ui),
                Tab::Libraries => {
                    egui::ScrollArea::vertical()
                        .show(ui, |ui| self.library(ui))
                        .inner
                }
                Tab::Checks => {
                    egui::ScrollArea::vertical()
                        .show(ui, |ui| self.checks_view(ui))
                        .inner
                }
            });
        self.capture(&ctx);
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }
}
impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.show(ui);
    }
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, "preferences", &self.preferences);
        if let Ok(session) = self.session.lock()
            && let Ok(text) = serde_json::to_string(&session.project)
            && text.len() <= pcbcraft_io_limit()
        {
            storage.set_string("recovery", text);
        }
    }
}
#[cfg(any(not(target_arch = "wasm32"), has_hebrew_craft_font))]
const MAX_FONT_BYTES: u64 = 64 << 20;

#[cfg(any(not(target_arch = "wasm32"), has_hebrew_craft_font))]
fn is_sfnt(bytes: &[u8]) -> bool {
    matches!(
        bytes.get(..4),
        Some(b"\0\x01\0\0" | b"OTTO" | b"true" | b"ttcf")
    )
}

#[cfg(any(not(target_arch = "wasm32"), has_hebrew_craft_font))]
const HEBREW_ALPHABET: &str = "אבגדהוזחטיךכלםמןנסעףפץצקרשת";

#[cfg(any(not(target_arch = "wasm32"), has_hebrew_craft_font))]
fn is_valid_font_data(font: &std::sync::Arc<egui::FontData>) -> bool {
    let bytes = font.font.as_ref();
    if bytes.is_empty() || !is_sfnt(bytes) {
        return false;
    }
    let candidate = std::sync::Arc::clone(font);
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut defs = egui::FontDefinitions::empty();
        defs.font_data.insert("candidate".into(), candidate);
        defs.families
            .insert(egui::FontFamily::Proportional, vec!["candidate".into()]);
        let ctx = egui::Context::default();
        ctx.set_fonts(defs);
        let mut output = ctx.run_ui(egui::RawInput::default(), |_| {});
        output.textures_delta.clear();
        let font_id = egui::FontId::proportional(13.0);
        ctx.fonts_mut(|f| f.has_glyphs(&font_id, HEBREW_ALPHABET))
    }))
    .unwrap_or(false)
}

#[cfg(any(not(target_arch = "wasm32"), has_hebrew_craft_font))]
fn try_insert_validated_font(
    fonts: &mut egui::FontDefinitions,
    name: &str,
    bytes: Vec<u8>,
) -> bool {
    let font = std::sync::Arc::new(egui::FontData::from_owned(bytes));
    if !is_valid_font_data(&font) {
        return false;
    }
    fonts.font_data.insert(name.to_owned(), font);
    append_hebrew_fallback(fonts, name);
    true
}

fn append_hebrew_fallback(fonts: &mut egui::FontDefinitions, name: &str) {
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        if let Some(list) = fonts.families.get_mut(&family)
            && !list.iter().any(|existing| existing == name)
        {
            list.push(name.to_owned());
        }
    }
}
fn pcbcraft_io_limit() -> usize {
    8 * 1024 * 1024
}

#[cfg(test)]
mod tests {
    use super::*;
    fn frame(
        ctx: &egui::Context,
        app: &mut App,
        mut events: Vec<egui::Event>,
        modifiers: egui::Modifiers,
    ) -> egui::FullOutput {
        events.insert(0, egui::Event::ModifiersChanged(modifiers));
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1440.0, 940.0),
                )),
                events,
                ..Default::default()
            },
            |ui| app.show(ui),
        );
        // This input test has no GPU renderer; intentionally discard texture uploads.
        output.textures_delta.clear();
        output
    }
    #[test]
    fn tab_click_preserves_component_identity_and_rotation_undo_works() -> Result<(), String> {
        let session =
            pcbcraft_mcp::shared(pcbcraft_engine::Session::sample().map_err(|e| e.to_string())?);
        let mut app = App::create(session, Preferences::default(), None, None);
        app.refresh();
        app.select(Some(2));
        let ctx = egui::Context::default();
        let output = frame(&ctx, &mut app, vec![], egui::Modifiers::NONE);
        assert_eq!(
            output.viewport_output.len(),
            1,
            "editor must have only its root window"
        );
        let pos = egui::Pos2::new(220.0, 64.0);
        for pressed in [true, false] {
            frame(
                &ctx,
                &mut app,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                egui::Modifiers::NONE,
            );
        }
        assert!(matches!(app.tab, Tab::Pcb));
        assert_eq!(app.selected, Some(11));
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        frame(
            &ctx,
            &mut app,
            vec![key(egui::Key::R, egui::Modifiers::NONE)],
            egui::Modifiers::NONE,
        );
        assert_eq!(app.project.footprint(11).map(|f| f.rotation), Some(90.0));
        let ctrl = egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        frame(&ctx, &mut app, vec![key(egui::Key::Z, ctrl)], ctrl);
        assert_eq!(app.project.footprint(11).map(|f| f.rotation), Some(0.0));
        Ok(())
    }
    #[test]
    fn library_placement_uses_shared_engine_and_single_viewport() -> Result<(), String> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../library/tests/fixtures/device.kicad_sym")
            .to_string_lossy()
            .into_owned();
        let def = pcbcraft_engine::library::symbol(std::path::Path::new(&path), "R")?;
        let shared = pcbcraft_mcp::shared(pcbcraft_engine::Session::default());
        let mut app = App::create(shared.clone(), Preferences::default(), None, None);
        app.refresh();
        app.tool = Tool::LibraryPlace(path, "R".into(), Box::new(def));
        let ctx = egui::Context::default();
        frame(&ctx, &mut app, vec![], egui::Modifiers::NONE);
        let pos = egui::Pos2::new(680.0, 360.0);
        for pressed in [true, false] {
            frame(
                &ctx,
                &mut app,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                egui::Modifiers::NONE,
            );
        }
        let project = shared
            .lock()
            .map_err(|_| "session unavailable")?
            .project
            .clone();
        assert_eq!(project.components.len(), 1);
        assert!(
            project
                .components
                .first()
                .is_some_and(|c| c.library_symbol.is_some())
        );
        app.change_tab(Tab::Libraries);
        assert_eq!(app.selected, project.components.first().map(|c| c.id));
        let output = frame(&ctx, &mut app, vec![], egui::Modifiers::NONE);
        assert_eq!(output.viewport_output.len(), 1);
        Ok(())
    }
    #[test]
    fn selecting_units_and_new_placement_preserves_correct_target() -> Result<(), String> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../library/tests/fixtures/lm358.kicad_sym")
            .to_string_lossy()
            .into_owned();
        let shared = pcbcraft_mcp::shared(pcbcraft_engine::Session::default());
        let mut app = App::create(shared, Preferences::default(), None, None);
        app.refresh();
        app.run(
            "component.place_library",
            json!({"path":path,"symbol":"LM358","position":{"x":20,"y":15}}),
        );
        let pos = app
            .project
            .component(1)
            .and_then(|c| c.unit_placement(2))
            .ok_or("missing unit")?
            .0;
        app.select_at(pos, 11.0);
        assert_eq!(app.selected, Some(1));
        assert_eq!(app.selected_unit, 2);
        app.rotate();
        assert_eq!(
            app.project
                .component(1)
                .and_then(|c| c.unit_placement(2))
                .map(|p| p.1),
            Some(90.0)
        );
        assert_eq!(app.project.component(1).map(|c| c.rotation), Some(0.0));
        app.run(
            "component.add",
            json!({"kind":"resistor","position":{"x":60,"y":40}}),
        );
        assert_eq!(app.selected_unit, 1);
        app.rotate();
        assert_eq!(app.project.component(2).map(|c| c.rotation), Some(90.0));
        Ok(())
    }
    #[test]
    fn agent_changes_refresh_the_displayed_document() -> Result<(), String> {
        let shared =
            pcbcraft_mcp::shared(pcbcraft_engine::Session::sample().map_err(|e| e.to_string())?);
        let mut app = App::create(shared.clone(), Preferences::default(), None, None);
        app.refresh();
        let result =
            pcbcraft_mcp::call_tool(&shared, "component.value", &json!({"id":2,"value":"470 Ω"}));
        assert_eq!(result.get("isError"), Some(&json!(false)));
        app.refresh();
        assert_eq!(
            app.project.component(2).map(|c| c.value.as_str()),
            Some("470 Ω")
        );
        Ok(())
    }
    #[test]
    fn preferences_preserve_legacy_defaults_and_hebrew_round_trip() -> Result<(), String> {
        let legacy: Preferences =
            serde_json::from_str(r#"{"dark":false,"grid":true,"accent":[1,2,3]}"#)
                .map_err(|e| e.to_string())?;
        assert_eq!(legacy.language, i18n::Lang::English);
        let iw: Preferences =
            serde_json::from_str(r#"{"dark":true,"grid":true,"accent":[1,2,3],"language":"iw"}"#)
                .map_err(|e| e.to_string())?;
        assert_eq!(iw.language, i18n::Lang::Hebrew);
        let priv_use: Preferences =
            serde_json::from_str(r#"{"dark":true,"grid":true,"accent":[1,2,3],"language":"x-he"}"#)
                .map_err(|e| e.to_string())?;
        assert_eq!(priv_use.language, i18n::Lang::English);
        let he = Preferences {
            language: i18n::Lang::Hebrew,
            ..Preferences::default()
        };
        let decoded: Preferences =
            serde_json::from_str(&serde_json::to_string(&he).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        assert_eq!(decoded.language, i18n::Lang::Hebrew);
        Ok(())
    }
    #[test]
    fn hebrew_ui_renders_rtl_labels_across_tabs() -> Result<(), String> {
        let shared =
            pcbcraft_mcp::shared(pcbcraft_engine::Session::sample().map_err(|e| e.to_string())?);
        let prefs = Preferences {
            language: i18n::Lang::Hebrew,
            ..Preferences::default()
        };
        let mut app = App::create(shared, prefs, None, None);
        app.refresh();
        app.appearance = true;
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let output = frame(&ctx, &mut app, vec![], egui::Modifiers::NONE);
        let accesskit_texts: Vec<String> = output
            .platform_output
            .accesskit_update
            .as_ref()
            .into_iter()
            .flat_map(|u| u.nodes.iter())
            .filter_map(|(_, node)| node.label().or_else(|| node.value()).map(str::to_owned))
            .collect();
        assert!(
            accesskit_texts.iter().any(|l| l == "הוספת סמל  A"),
            "expected logical AccessKit label for Add symbol button, got {accesskit_texts:?}"
        );
        assert!(
            !accesskit_texts.iter().any(|l| l == "A  סמל הוספת"),
            "AccessKit label must stay logical, not visually reversed: {accesskit_texts:?}"
        );
        let painted: String = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            painted.contains("סכמה"),
            "missing Hebrew Schematic tab: {painted}"
        );
        assert!(
            painted.contains("PCB פריסת"),
            "missing visual RTL PCB Layout tab: {painted}"
        );
        assert!(
            painted.contains("שפה"),
            "missing Language label in Appearance panel: {painted}"
        );
        assert!(
            painted.contains("עברית"),
            "missing עברית button in Appearance panel: {painted}"
        );
        let grid_label = i18n::t_logical(i18n::Lang::Hebrew, "Show grid");
        let grid_node = output
            .platform_output
            .accesskit_update
            .as_ref()
            .and_then(|u| {
                u.nodes
                    .iter()
                    .find(|(_, node)| node.label() == Some(grid_label))
            })
            .map(|(_, node)| node);
        assert!(
            grid_node.is_some_and(|node| node.toggled() == Some(egui::accesskit::Toggled::True)),
            "expected checked AccessKit state on Hebrew Show grid checkbox"
        );
        assert_eq!(
            app.message_a11y,
            i18n::t_logical(
                i18n::Lang::Hebrew,
                "Ready · A add · W wire · X route · M move · R rotate · E properties",
            )
        );
        assert!(
            accesskit_texts.iter().any(|l| l == &app.message_a11y),
            "expected logical footer status AccessKit text {:?}, got {accesskit_texts:?}",
            app.message_a11y
        );
        assert!(
            !accesskit_texts.iter().any(|l| l == &app.message),
            "footer AccessKit text must stay logical, not visually reversed: {:?}",
            app.message
        );

        app.tab = Tab::Libraries;
        app.library.catalog = Some(json!({}));
        app.library.error = "Installed library browsing is available in the desktop build.".into();
        let lib_output = frame(&ctx, &mut app, vec![], egui::Modifiers::NONE);
        let expected_lib_err = i18n::t_logical(
            i18n::Lang::Hebrew,
            "Installed library browsing is available in the desktop build.",
        );
        let lib_texts: Vec<String> = lib_output
            .platform_output
            .accesskit_update
            .as_ref()
            .into_iter()
            .flat_map(|u| u.nodes.iter())
            .filter_map(|(_, node)| node.label().or_else(|| node.value()).map(str::to_owned))
            .collect();
        assert!(
            lib_texts.iter().any(|l| l == expected_lib_err),
            "expected logical library error AccessKit text {expected_lib_err:?}, got {lib_texts:?}"
        );
        Ok(())
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn invalid_or_empty_font_bytes_are_rejected_without_panic() {
        let mut fonts = egui::FontDefinitions::default();
        let baseline_count = fonts.font_data.len();
        assert!(!try_insert_validated_font(
            &mut fonts,
            "User Empty",
            Vec::new()
        ));
        assert!(!try_insert_validated_font(
            &mut fonts,
            "User Garbage",
            b"not a font".to_vec()
        ));
        assert!(!try_insert_validated_font(
            &mut fonts,
            "User Truncated SFNT",
            b"\0\x01\0\0truncated".to_vec()
        ));
        if let Some(latin_only) = fonts.font_data.get("Ubuntu-Light") {
            assert!(!is_valid_font_data(latin_only));
        }
        assert_eq!(fonts.font_data.len(), baseline_count);
    }
}
