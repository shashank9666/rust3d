//! Searchable Add menu and Place Actors palette shared by click and viewport drop.
use super::*;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(super) enum AddItem {
    ImportContent,
    Fab,
    ContentBrowser,
    PlaceActorsPanel,
    EmptyActor,
    PlayerStart,
    BoxTrigger,
    SphereTrigger,
    DirectionalLight,
    PointLight,
    SpotLight,
    RectLight,
    SkyLight,
    Cube,
    Sphere,
    Cylinder,
    Cone,
    Plane,
    CameraActor,
    CineCameraActor,
    CameraShakeSourceActor,
    CameraRigCrane,
    CameraRigRail,
    CineCameraRigRail,
    LevelSequenceActor,
    MediaPlate,
    ExponentialHeightFog,
    LocalFogVolume,
    SkyAtmosphere,
    VolumetricCloud,
    WaterLake,
    PostProcessVolume,
    ParticleEmitter,
    BoxBrush,
    CylinderBrush,
    ConeBrush,
    SphereBrush,
    PlaneBrush,
    BoundsVolume,
    BlockingVolume,
}

impl AddItem {
    const GET: [Self; 3] = [Self::ImportContent, Self::Fab, Self::ContentBrowser];

    pub(super) fn label(self) -> &'static str {
        use AddItem::*;
        match self {
            ImportContent => "Import Content…",
            Fab => "Fab",
            ContentBrowser => "Content Browser",
            PlaceActorsPanel => "Place Actors Panel",
            EmptyActor => "Empty Actor",
            PlayerStart => "Player Start",
            BoxTrigger => "Box Trigger",
            SphereTrigger => "Sphere Trigger",
            DirectionalLight => "Directional Light",
            PointLight => "Point Light",
            SpotLight => "Spot Light",
            RectLight => "Rect Light",
            SkyLight => "Sky Light",
            Cube => "Cube",
            Sphere => "Sphere",
            Cylinder => "Cylinder",
            Cone => "Cone",
            Plane => "Plane",
            CameraActor => "Camera Actor",
            CineCameraActor => "Cine Camera Actor",
            CameraShakeSourceActor => "Camera Shake Source Actor",
            CameraRigCrane => "Camera Rig Crane",
            CameraRigRail => "Camera Rig Rail",
            CineCameraRigRail => "Cine Camera Rig Rail",
            LevelSequenceActor => "Level Sequence Actor",
            MediaPlate => "Media Plate",
            ExponentialHeightFog => "Exponential Height Fog",
            LocalFogVolume => "Local Fog Volume",
            SkyAtmosphere => "Sky Atmosphere",
            VolumetricCloud => "Volumetric Cloud",
            WaterLake => "Water Body Lake",
            PostProcessVolume => "Post Process Volume",
            ParticleEmitter => "Particle Emitter",
            BoxBrush => "Box Brush",
            CylinderBrush => "Cylinder Brush",
            ConeBrush => "Cone Brush",
            SphereBrush => "Sphere Brush",
            PlaneBrush => "Plane Brush",
            BoundsVolume => "Bounds Volume",
            BlockingVolume => "Blocking Volume",
        }
    }

    fn icon(self) -> Icon {
        use AddItem::*;
        match self {
            ImportContent => Icon::Import,
            Fab | CameraRigCrane | CameraRigRail | CineCameraRigRail => Icon::Focus,
            ContentBrowser => Icon::Folder,
            PlaceActorsPanel => Icon::Scene,
            LevelSequenceActor | MediaPlate => Icon::Slate,
            DirectionalLight => Icon::Sun,
            PointLight => Icon::Bulb,
            SpotLight => Icon::Spotlight,
            RectLight => Icon::AreaLight,
            SkyLight => Icon::SkyLight,
            CameraActor | CameraShakeSourceActor => Icon::Camera,
            CineCameraActor => Icon::CineCamera,
            SkyAtmosphere => Icon::Atmosphere,
            VolumetricCloud => Icon::Cloud,
            WaterLake => Icon::Volume,
            LocalFogVolume | ExponentialHeightFog => Icon::Fog,
            ParticleEmitter => Icon::Particle,
            BoundsVolume | BlockingVolume | PostProcessVolume => Icon::Volume,
            _ => Icon::Mesh,
        }
    }

    fn unavailable_reason(self) -> &'static str {
        use AddItem::*;
        match self {
            PlayerStart | BoxTrigger | SphereTrigger | BlockingVolume => {
                "Gameplay and collision actors are outside the animation editor scope."
            }
            DirectionalLight | PointLight | SpotLight | RectLight | SkyLight => {
                "This renderer does not support this scene light yet."
            }
            CameraActor
            | CineCameraActor
            | CameraShakeSourceActor
            | CameraRigCrane
            | CameraRigRail
            | CineCameraRigRail => "This camera tool is not available in this build.",
            MediaPlate => "Video playback and media textures are not available yet.",
            WaterLake => "This graphics backend cannot render lakes. On Windows use DirectX 12.",
            ExponentialHeightFog | LocalFogVolume | SkyAtmosphere | VolumetricCloud
            | PostProcessVolume => "This per-actor rendering effect is not available yet.",
            _ => "This actor is not available in this build.",
        }
    }

    fn is_actor(self) -> bool {
        !matches!(
            self,
            Self::ImportContent | Self::Fab | Self::ContentBrowser | Self::PlaceActorsPanel
        )
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum AddCategory {
    Basic,
    Lights,
    Shapes,
    Cinematic,
    MediaPlate,
    VisualEffects,
    Geometry,
    Volumes,
    #[default]
    All,
}

impl AddCategory {
    const ALL: [Self; 9] = [
        Self::Basic,
        Self::Lights,
        Self::Shapes,
        Self::Cinematic,
        Self::MediaPlate,
        Self::VisualEffects,
        Self::Geometry,
        Self::Volumes,
        Self::All,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Basic => "Basic",
            Self::Lights => "Lights",
            Self::Shapes => "Shapes",
            Self::Cinematic => "Cinematic",
            Self::MediaPlate => "Media Plate",
            Self::VisualEffects => "Visual Effects",
            Self::Geometry => "Geometry",
            Self::Volumes => "Volumes",
            Self::All => "All",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Basic => Icon::Cursor,
            Self::Lights => Icon::Light,
            Self::Shapes => Icon::Mesh,
            Self::Cinematic => Icon::Camera,
            Self::MediaPlate => Icon::Slate,
            Self::VisualEffects => Icon::Eye,
            Self::Geometry => Icon::Scale,
            Self::Volumes => Icon::Focus,
            Self::All => Icon::Scene,
        }
    }

    fn entries(self) -> &'static [AddItem] {
        use AddItem::*;
        match self {
            Self::Basic => &[
                EmptyActor,
                CameraActor,
                PlayerStart,
                BoxTrigger,
                SphereTrigger,
            ],
            Self::Lights => &[DirectionalLight, PointLight, SpotLight, RectLight, SkyLight],
            Self::Shapes => &[Cube, Sphere, Cylinder, Cone, Plane],
            Self::Cinematic => &[
                CameraShakeSourceActor,
                CineCameraActor,
                CameraRigCrane,
                CameraRigRail,
                LevelSequenceActor,
                CineCameraRigRail,
            ],
            Self::MediaPlate => &[MediaPlate],
            Self::VisualEffects => &[
                ParticleEmitter,
                ExponentialHeightFog,
                LocalFogVolume,
                SkyAtmosphere,
                VolumetricCloud,
                WaterLake,
                PostProcessVolume,
            ],
            Self::Geometry => &[BoxBrush, CylinderBrush, ConeBrush, SphereBrush, PlaneBrush],
            Self::Volumes => &[
                BoundsVolume,
                BlockingVolume,
                LocalFogVolume,
                PostProcessVolume,
            ],
            Self::All => &[],
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Recent {
    Actor(AddItem),
    Mesh(usize),
}

#[derive(Default)]
pub(super) struct AddMenu {
    pub(super) popup_open_last: bool,
    query: String,
    panel_query: String,
    panel_category: AddCategory,
    pub(super) panel_open: bool,
    recent: VecDeque<Recent>,
    // A placed stock primitive may materialize a new mesh; keep one recent row.
    in_actor_action: bool,
}

#[derive(Clone, Copy)]
pub(super) struct PlaceDrag(pub(super) AddItem);

impl AddMenu {
    fn record(&mut self, entry: Recent) {
        self.recent.retain(|&old| old != entry);
        self.recent.push_front(entry);
        self.recent.truncate(5);
    }

    pub(super) fn record_placed_asset(&mut self, asset: usize) {
        if !self.in_actor_action {
            self.record(Recent::Mesh(asset));
        }
    }
}

impl Editor {
    pub(super) fn execute_add_item(&mut self, item: AddItem, at: Option<Vec3>) -> bool {
        if !self.add_item_available(item) {
            return false;
        }
        let was_actor_action = self.add_menu.in_actor_action;
        self.add_menu.in_actor_action = item.is_actor();
        let success = self.place_add_item(item, at);
        self.add_menu.in_actor_action = was_actor_action;
        if success && item.is_actor() {
            self.add_menu.record(Recent::Actor(item));
        }
        success
    }

    fn choose_add_item(&mut self, ui: &mut egui::Ui, item: AddItem) {
        match item {
            AddItem::Fab => ui
                .ctx()
                .open_url(egui::OpenUrl::new_tab("https://www.fab.com/")),
            AddItem::PlaceActorsPanel => self.add_menu.panel_open = true,
            _ => {
                self.execute_add_item(item, None);
            }
        }
        self.add_menu.query.clear();
        ui.close_menu();
    }

    pub(super) fn add_menu_popup(&mut self, ui: &mut egui::Ui, request_focus: bool) {
        ui.set_width(247.);
        ui.spacing_mut().item_spacing.y = 5.;
        ui.spacing_mut().interact_size.y = 26.;
        paint_search(
            ui,
            &mut self.add_menu.query,
            "add-popup-query",
            request_focus,
        );
        ui.add_space(4.);
        let words = self
            .add_menu
            .query
            .split_whitespace()
            .map(str::to_lowercase)
            .collect::<Vec<_>>();
        if !words.is_empty() {
            menu_section(ui, "SEARCH RESULTS");
            let mut matches: Vec<_> = AddItem::GET
                .into_iter()
                .chain([AddItem::PlaceActorsPanel])
                .filter(|item| matches_words(item.label(), &words))
                .collect();
            for item in filtered_items(AddCategory::All, &words) {
                if !matches.contains(&item) {
                    matches.push(item);
                }
            }
            let clicked = egui::ScrollArea::vertical()
                .id_salt("add-popup-results")
                .max_height(350.)
                .show(ui, |ui| {
                    matches
                        .iter()
                        .copied()
                        .find(|&item| self.paint_item(ui, item, false).clicked())
                        .or_else(|| {
                            if matches.is_empty() {
                                ui.label(RichText::new("No matching items").color(DIM));
                            }
                            None
                        })
                })
                .inner;
            if let Some(item) = clicked {
                self.choose_add_item(ui, item);
            } else if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                if let Some(item) = matches.into_iter().find(|&item| self.enabled(item)) {
                    self.choose_add_item(ui, item);
                }
            }
            return;
        }
        menu_section(ui, "GET CONTENT");
        for item in AddItem::GET {
            if item == AddItem::ContentBrowser {
                let r = ui.menu_button("      Content Browser", |ui| {
                    ui.set_width(206.);
                    let r = row(ui, "Content Browser 1", Icon::Folder, true, false);
                    if r.clicked() {
                        self.choose_add_item(ui, AddItem::ContentBrowser);
                    }
                });
                decorate_submenu(
                    ui,
                    &r.response,
                    item.label(),
                    item.icon(),
                    r.inner.is_some(),
                );
            } else if self.paint_item(ui, item, false).clicked() {
                self.choose_add_item(ui, item);
                return;
            }
        }
        ui.separator();
        menu_section(ui, "PLACE ACTORS");
        for category in AddCategory::ALL {
            let r = ui.menu_button(format!("      {}", category.label()), |ui| {
                ui.set_width(218.);
                ui.spacing_mut().item_spacing.y = 5.;
                let items = filtered_items(category, &[]);
                let chosen = egui::ScrollArea::vertical()
                    .id_salt(("add-submenu", category.label()))
                    .max_height(330.)
                    .show(ui, |ui| {
                        if category==AddCategory::Volumes {
                            ui.set_min_width(304.);
                            for &(label,native) in VOLUME_REFERENCE {
                                if let Some(item)=native {
                                    if self.paint_item(ui,item,false).clicked() { return Some(item); }
                                } else {
                                    ui.add_enabled(false,egui::Button::new(label).frame(false))
                                        .on_disabled_hover_text("Reference only. This volume is not implemented in Rust3D.");
                                }
                            }
                            None
                        } else {
                            items.into_iter().find(|&item| self.paint_item(ui, item, false).clicked())
                        }
                    })
                    .inner;
                if let Some(item) = chosen {
                    self.choose_add_item(ui, item);
                }
            });
            decorate_submenu(
                ui,
                &r.response,
                category.label(),
                category.icon(),
                r.inner.is_some(),
            );
            test_rect(ui, ("test-add-category", category.label()), &r.response);
        }
        if self
            .paint_item(ui, AddItem::PlaceActorsPanel, false)
            .clicked()
        {
            self.choose_add_item(ui, AddItem::PlaceActorsPanel);
            return;
        }
        ui.separator();
        menu_section(ui, "RECENT");
        if self.add_menu.recent.is_empty() {
            ui.label(
                RichText::new("No recently placed actors")
                    .color(DIM)
                    .small(),
            );
            return;
        }
        for entry in self.add_menu.recent.clone() {
            let handled = match entry {
                Recent::Actor(item) => {
                    let r = self.paint_item(ui, item, false);
                    test_rect(ui, ("test-add-recent", item.label()), &r);
                    r.clicked() && self.execute_add_item(item, None)
                }
                Recent::Mesh(asset) => self.mesh_entry(ui, asset, false),
            };
            if handled {
                ui.close_menu();
                break;
            }
        }
    }

    fn enabled(&self, item: AddItem) -> bool {
        matches!(item, AddItem::Fab | AddItem::PlaceActorsPanel) || self.add_item_available(item)
    }

    fn paint_item(&self, ui: &mut egui::Ui, item: AddItem, from_panel: bool) -> egui::Response {
        let enabled = self.enabled(item);
        let draggable = enabled && item.is_actor();
        let r = row(ui, item.label(), item.icon(), enabled, draggable);
        test_rect(ui, ("test-add-leaf", item.label()), &r);
        if draggable {
            r.dnd_set_drag_payload(PlaceDrag(item));
            if !from_panel && r.drag_started() {
                ui.close_menu();
            }
        }
        if !enabled {
            r.on_hover_text(item.unavailable_reason())
        } else if item == AddItem::Fab {
            r.on_hover_text("Open Fab in your browser")
        } else if item == AddItem::MediaPlate {
            r.on_hover_text("Choose a still image (PNG or JPEG). Video playback is not supported.")
        } else if draggable {
            r.on_hover_text("Click to place or drag into the viewport")
        } else {
            r
        }
    }

    fn mesh_entry(&mut self, ui: &mut egui::Ui, asset: usize, from_panel: bool) -> bool {
        let Some(name) = self.project.assets.get(asset).map(|a| a.name.as_str()) else {
            return false;
        };
        let r = row(ui, name, Icon::Mesh, true, true);
        r.dnd_set_drag_payload(MeshDrag(asset));
        if !from_panel && r.drag_started() {
            ui.close_menu();
        }
        if r.clicked() {
            self.place_asset(asset, None);
            return self.status.0;
        }
        false
    }

    pub(super) fn draw_place_actors(&mut self, ctx: &egui::Context) {
        let mut open = self.add_menu.panel_open;
        if !open {
            return;
        }
        egui::Window::new("Place Actors")
            .id(egui::Id::new("place_actor_panel_window"))
            .default_pos(Pos2::new(8., 119.))
            .default_size(Vec2::new(300., 394.))
            .min_width(238.)
            .collapsible(false)
            .open(&mut open)
            .show(ctx, |ui| {
                paint_search(ui, &mut self.add_menu.panel_query, "add-panel-query", false);
                ui.add_space(6.);
                egui::ScrollArea::horizontal()
                    .id_salt("place-categories")
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for category in std::iter::once(AddCategory::All)
                                .chain(AddCategory::ALL[..8].iter().copied())
                            {
                                if ui
                                    .selectable_label(
                                        self.add_menu.panel_category == category,
                                        category.label(),
                                    )
                                    .clicked()
                                {
                                    self.add_menu.panel_category = category;
                                }
                            }
                        });
                    });
                ui.separator();
                ui.label(
                    RichText::new("Click a row or drag it into the viewport.")
                        .small()
                        .color(DIM),
                );
                let words = self
                    .add_menu
                    .panel_query
                    .split_whitespace()
                    .map(str::to_lowercase)
                    .collect::<Vec<_>>();
                let items = filtered_items(self.add_menu.panel_category, &words);
                egui::ScrollArea::vertical()
                    .id_salt("place-actor-panel-list")
                    .auto_shrink([false, false])
                    .max_height(438.)
                    .show(ui, |ui| {
                        if words.is_empty()
                            && self.add_menu.panel_category == AddCategory::All
                            && !self.add_menu.recent.is_empty()
                        {
                            menu_section(ui, "RECENT");
                            for entry in self.add_menu.recent.clone() {
                                match entry {
                                    Recent::Actor(item) => {
                                        let r = self.paint_item(ui, item, true);
                                        if r.clicked() {
                                            self.execute_add_item(item, None);
                                        }
                                    }
                                    Recent::Mesh(asset) => {
                                        self.mesh_entry(ui, asset, true);
                                    }
                                }
                            }
                            ui.separator();
                        }
                        if items.is_empty() {
                            ui.label(RichText::new("No matching actors").color(DIM));
                        }
                        for item in items {
                            let r = self.paint_item(ui, item, true);
                            test_rect(ui, ("test-place-actor-row", item.label()), &r);
                            if r.clicked() {
                                self.execute_add_item(item, None);
                            }
                        }
                    });
            });
        self.add_menu.panel_open = open;
    }
}

fn matches_words(text: &str, words: &[String]) -> bool {
    let text = text.to_lowercase();
    words.iter().all(|word| text.contains(word))
}

const VOLUME_REFERENCE: &[(&str, Option<AddItem>)] = &[
    ("Nav Mesh Bounds Volume", None),
    ("Nav Modifier Volume", None),
    ("Hierarchical LOD Volume", None),
    ("Precomputed Visibility Override Volume", None),
    ("Audio Volume", None),
    ("Blocking Volume", Some(AddItem::BlockingVolume)),
    ("Camera Blocking Volume", None),
    ("Cull Distance Volume", None),
    ("Physics Volume", None),
    ("Kill Z Volume", None),
    ("Level Streaming Volume", None),
    ("Lightmass Character Indirect Detail Volume", None),
    ("Lightmass Importance Volume", None),
    ("Location Volume", None),
    ("Mesh Merge Culling Volume", None),
    ("Pain Causing Volume", None),
    ("Post Process Volume", Some(AddItem::PostProcessVolume)),
    ("Precomputed Visibility Volume", None),
    ("Trigger Volume", None),
    ("Visual Logger Filter Volume", None),
    ("Volumetric Lightmap Density Volume", None),
    ("World Partition Mini Map Volume", None),
    ("Water Body Exclusion Volume", None),
    ("PCG Builder Volume", None),
    ("PCG Volume", None),
    ("Bounds Volume", Some(AddItem::BoundsVolume)),
    ("Local Fog Volume", Some(AddItem::LocalFogVolume)),
];

fn filtered_items(category: AddCategory, words: &[String]) -> Vec<AddItem> {
    let mut out = Vec::new();
    for c in AddCategory::ALL
        .into_iter()
        .filter(|&c| c != AddCategory::All && (category == AddCategory::All || c == category))
    {
        for &item in c.entries() {
            if !out.contains(&item)
                && matches_words(&format!("{} {}", item.label(), c.label()), words)
            {
                out.push(item);
            }
        }
    }
    out
}

fn paint_search(ui: &mut egui::Ui, text: &mut String, id: &'static str, focus: bool) {
    let r = ui.add(
        egui::TextEdit::singleline(text)
            .id_salt(id)
            .hint_text("Search")
            .desired_width(ui.available_width())
            .margin(egui::Margin::symmetric(23, 3)),
    );
    let rect = Rect::from_center_size(
        egui::pos2(r.rect.left() - 12., r.rect.center().y),
        Vec2::splat(12.),
    );
    paint_glyph(ui.painter(), rect, Icon::Search, DIM);
    if focus {
        r.request_focus();
    }
    test_rect(ui, ("test-add-query", id), &r);
}

fn row(
    ui: &mut egui::Ui,
    label: &str,
    icon: Icon,
    enabled: bool,
    draggable: bool,
) -> egui::Response {
    let sense = if !enabled {
        Sense::hover()
    } else if draggable {
        Sense::click_and_drag()
    } else {
        Sense::click()
    };
    let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.), sense);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    if enabled && (r.hovered() || r.has_focus()) {
        ui.painter().rect_filled(rect, 2., BLUE);
    }
    let ink = if enabled {
        TEXT
    } else {
        DIM.gamma_multiply(0.72)
    };
    let icon_rect = Rect::from_center_size(
        egui::pos2(rect.left() + 12., rect.center().y),
        Vec2::splat(14.),
    );
    paint_glyph(ui.painter(), icon_rect, icon, ink);
    let bounds = Rect::from_min_max(
        rect.left_top() + egui::vec2(25., 0.),
        rect.right_bottom() - egui::vec2(if draggable { 18. } else { 5. }, 0.),
    );
    let p = ui.painter();
    p.with_clip_rect(bounds).text(
        bounds.left_center(),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(13.),
        ink,
    );
    if draggable {
        for x in [8., 11.] {
            for y in [-3., 0., 3.] {
                p.circle_filled(
                    rect.right_center() + egui::vec2(-x, y),
                    0.9,
                    if r.hovered() { TEXT } else { DIM },
                );
            }
        }
    }
    r
}

fn decorate_submenu(ui: &egui::Ui, r: &egui::Response, label: &str, icon: Icon, open: bool) {
    let rect = r.rect;
    let hot = open || r.hovered() || r.has_focus();
    let color = if hot { TEXT } else { C::from_gray(206) };
    let p = ui.painter();
    // Native egui handles submenu hover/cascade; draw the UE-style row and
    // chevron ourselves, without relying on platform fonts for arrow glyphs.
    p.rect_filled(
        rect,
        2.,
        if hot {
            BLUE
        } else {
            ui.visuals().window_fill()
        },
    );
    let icon_rect = Rect::from_center_size(
        egui::pos2(rect.left() + 12., rect.center().y),
        Vec2::splat(14.),
    );
    paint_glyph(p, icon_rect, icon, color);
    p.text(
        rect.left_center() + egui::vec2(25., 0.),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(13.),
        color,
    );
    let end = rect.right_center() - egui::vec2(8., 0.);
    p.add(egui::Shape::convex_polygon(
        vec![
            end + egui::vec2(-1.5, -3.5),
            end + egui::vec2(2.5, 0.),
            end + egui::vec2(-1.5, 3.5),
        ],
        color,
        Stroke::NONE,
    ));
}

fn test_rect(_ui: &egui::Ui, _id: impl std::hash::Hash, _r: &egui::Response) {
    #[cfg(test)]
    _ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(_id), _r.rect));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::tests::{offscreen_gpu, snapshot};

    #[test]
    fn catalog_order_search_and_recents_match_menu_intent() {
        assert_eq!(
            AddCategory::ALL.map(AddCategory::label),
            [
                "Basic",
                "Lights",
                "Shapes",
                "Cinematic",
                "Media Plate",
                "Visual Effects",
                "Geometry",
                "Volumes",
                "All"
            ]
        );
        assert_eq!(
            filtered_items(AddCategory::Cinematic, &[]),
            [
                AddItem::CameraShakeSourceActor,
                AddItem::CineCameraActor,
                AddItem::CameraRigCrane,
                AddItem::CameraRigRail,
                AddItem::LevelSequenceActor,
                AddItem::CineCameraRigRail
            ]
        );
        assert_eq!(
            filtered_items(AddCategory::All, &["lighting".to_owned()]),
            []
        );
        assert_eq!(
            filtered_items(AddCategory::All, &["lights".to_owned(), "spot".to_owned()]),
            [AddItem::SpotLight]
        );
        let all = filtered_items(AddCategory::All, &[]);
        assert_eq!(
            all.iter()
                .filter(|&&it| it == AddItem::LocalFogVolume)
                .count(),
            1
        );
        let mut menu = AddMenu::default();
        for n in 0..6 {
            menu.record_placed_asset(n);
        }
        menu.record_placed_asset(3);
        assert_eq!(
            menu.recent,
            VecDeque::from([
                Recent::Mesh(3),
                Recent::Mesh(5),
                Recent::Mesh(4),
                Recent::Mesh(2),
                Recent::Mesh(1)
            ])
        );
        menu.in_actor_action = true;
        menu.record_placed_asset(6);
        assert_eq!(menu.recent.front(), Some(&Recent::Mesh(3)));
    }

    #[test]
    #[ignore = "native wgpu adapter required; RE5_ADD_CAPTURE optionally writes a screenshot"]
    fn workspace_add_popup_cascade_search_recent_and_palette_place() -> anyhow::Result<()> {
        let state = offscreen_gpu()?;
        let ctx = egui::Context::default();
        theme(&ctx);
        ctx.style_mut(|style| style.animation_time = 0.);
        let work = tempfile::tempdir()?;
        let project = Project::create(work.path(), "Add Menu Studio")?;
        let mut app = Editor::from_project(Viewport::new(&state), project)?;
        let size = [1350, 850];
        let textures = std::cell::RefCell::new(egui::TexturesDelta::default());
        let frame = |app: &mut Editor, events| {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        Pos2::ZERO,
                        egui::vec2(size[0] as f32, size[1] as f32),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| app.draw(ctx),
            );
            textures.borrow_mut().append(out.textures_delta);
            out.shapes
        };
        let rect = |key| {
            ctx.data(|d| d.get_temp::<Rect>(key))
                .expect("expected visible widget")
        };
        let pointer = |app: &mut Editor, pos, pressed| {
            frame(
                app,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            )
        };
        let click = |app: &mut Editor, id| {
            let p = rect(id).center();
            pointer(app, p, true);
            pointer(app, p, false);
        };
        let ready = |app: &mut Editor| {
            for _ in 0..3 {
                frame(app, vec![]);
            }
        };
        let add = egui::Id::new("test-workspace-add");
        ready(&mut app);
        click(&mut app, add);
        ready(&mut app);

        let cinematic = egui::Id::new(("test-add-category", "Cinematic"));
        frame(
            &mut app,
            vec![egui::Event::PointerMoved(rect(cinematic).center())],
        );
        ready(&mut app);
        let camera = egui::Id::new(("test-add-leaf", "Cine Camera Actor"));
        let camera_rect = rect(camera);
        assert!(
            camera_rect.left() > rect(cinematic).right(),
            "expected right-opening menu"
        );
        frame(
            &mut app,
            vec![egui::Event::PointerMoved(camera_rect.center())],
        );
        ready(&mut app);
        click(&mut app, camera);
        assert!(app
            .project
            .actors
            .iter()
            .any(|actor| actor.name.contains("Camera")));
        assert_eq!(
            app.add_menu.recent.front(),
            Some(&Recent::Actor(AddItem::CineCameraActor))
        );

        ready(&mut app);
        click(&mut app, add);
        ready(&mut app);
        assert!(ctx
            .data(|d| d.get_temp::<Rect>(egui::Id::new(("test-add-recent", "Cine Camera Actor"))))
            .is_some());
        let search = egui::Id::new(("test-add-query", "add-popup-query"));
        click(&mut app, search);
        frame(&mut app, vec![egui::Event::Text("cube".into())]);
        ready(&mut app);
        assert_eq!(app.add_menu.query, "cube");
        click(&mut app, egui::Id::new(("test-add-leaf", "Cube")));
        assert_eq!(app.project.actors.len(), 2);
        assert_eq!(
            app.add_menu.recent.front(),
            Some(&Recent::Actor(AddItem::Cube))
        );

        ready(&mut app);
        click(&mut app, add);
        ready(&mut app);
        click(
            &mut app,
            egui::Id::new(("test-add-leaf", "Place Actors Panel")),
        );
        assert!(app.add_menu.panel_open);
        let panel_search = egui::Id::new(("test-add-query", "add-panel-query"));
        ready(&mut app);
        click(&mut app, panel_search);
        frame(&mut app, vec![egui::Event::Text("point light".into())]);
        ready(&mut app);
        let point = rect(egui::Id::new(("test-place-actor-row", "Point Light"))).center();
        let viewport = rect(egui::Id::new("test-viewport-rect"));
        let drop = Pos2::new(viewport.right() - 80., viewport.center().y + 55.);
        assert!(drop.x > point.x + 250.);
        pointer(&mut app, point, true);
        frame(
            &mut app,
            vec![egui::Event::PointerMoved(point + egui::vec2(26., 1.))],
        );
        frame(&mut app, vec![egui::Event::PointerMoved(drop)]);
        pointer(&mut app, drop, false);
        assert_eq!(
            app.project.actors.len(),
            3,
            "panel drag should place an actor: {}",
            app.status.1
        );
        assert_eq!(
            app.add_menu.recent.front(),
            Some(&Recent::Actor(AddItem::PointLight))
        );
        assert!(app
            .project
            .actors
            .last()
            .unwrap()
            .name
            .contains("Point Light"));
        app.add_menu.panel_open = false;
        ready(&mut app);
        click(&mut app, add);
        ready(&mut app);
        let shapes = egui::Id::new(("test-add-category", "Shapes"));
        frame(
            &mut app,
            vec![egui::Event::PointerMoved(rect(shapes).center())],
        );
        ready(&mut app);
        let sphere = rect(egui::Id::new(("test-add-leaf", "Sphere"))).center();
        pointer(&mut app, sphere, true);
        frame(
            &mut app,
            vec![egui::Event::PointerMoved(sphere + egui::vec2(25., 0.))],
        );
        frame(&mut app, vec![egui::Event::PointerMoved(drop)]);
        pointer(&mut app, drop, false);
        assert_eq!(
            app.project.actors.len(),
            4,
            "popup drag should place an actor: {}",
            app.status.1
        );
        assert_eq!(
            app.add_menu.recent.front(),
            Some(&Recent::Actor(AddItem::Sphere))
        );
        if let Some(path) = std::env::var_os("RE5_ADD_CAPTURE") {
            app.frame_selected();
            ready(&mut app);
            click(&mut app, add);
            ready(&mut app);
            let lights = egui::Id::new(("test-add-category", "Lights"));
            frame(
                &mut app,
                vec![egui::Event::PointerMoved(rect(lights).center())],
            );
            ready(&mut app);
            let directional = egui::Id::new(("test-add-leaf", "Directional Light"));
            frame(
                &mut app,
                vec![egui::Event::PointerMoved(rect(directional).center())],
            );
            ready(&mut app);
            let shapes = frame(&mut app, vec![]);
            snapshot(&state, &ctx, shapes, textures.borrow().clone(), size, path)?;
        }
        assert!(app.save());
        assert_eq!(Project::open(&app.project.root)?.actors.len(), 4);
        Ok(())
    }
}
