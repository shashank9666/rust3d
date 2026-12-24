//! Reference-shaped detail categories. Unsupported renderer settings are visible but inert.
use super::*;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum DetailPage {
    #[default]
    General,
    Actor,
    Lod,
    Misc,
    Physics,
    Rendering,
    Streaming,
    All,
}
impl DetailPage {
    const TABS: [(Self, &'static str); 8] = [
        (Self::General, "General"),
        (Self::Actor, "Actor"),
        (Self::Lod, "LOD"),
        (Self::Misc, "Misc"),
        (Self::Physics, "Physics"),
        (Self::Rendering, "Rendering"),
        (Self::Streaming, "Streaming"),
        (Self::All, "All"),
    ];
}

#[derive(Clone, Default)]
struct DetailState {
    page: DetailPage,
    search: String,
}

#[derive(Clone, Copy)]
enum Value {
    Check(bool),
    Text(&'static str),
    Choice(&'static str),
    Channels,
    Responses,
}
use Value::*;

const LIGHTING: &[(&str, Value)] = &[
    ("Overridden Light Map Res", Check(false)),
    ("Lightmass Settings", Text("Advanced")),
    ("Cast Shadow", Check(true)),
];
const LIGHT_ADVANCED: &[(&str, Value)] = &[
    ("Distance Field Indirect Shadow", Check(false)),
    ("Override Distance Field Self Shadow Bias", Check(false)),
    ("Sort Triangles", Check(false)),
    ("Reverse Culling", Check(false)),
    ("Distance Field Indirect Shadow Min Visibility", Text("0.1")),
    ("Distance Field Self Shadow Bias", Text("0.0")),
    ("Indirect Lighting Cache Quality", Choice("ILCQ Point")),
    ("Lightmap Type", Choice("Default")),
    ("Shadow Cache Invalidation Behavior", Choice("Auto")),
    ("Emissive Light Source", Check(false)),
    ("Affect Dynamic Indirect Lighting", Check(true)),
    ("Affect Indirect Lighting While Hidden", Check(false)),
    ("Affect Distance Field Lighting", Check(true)),
    ("Contact Shadow", Check(true)),
    ("Self Shadow Only", Check(false)),
    ("Far Shadow", Check(false)),
    ("Dynamic Inset Shadow", Check(false)),
    ("Cast Cinematic Shadow", Check(false)),
    ("Hidden Shadow", Check(false)),
    ("Shadow Two Sided", Check(false)),
    ("Light Attachments as Group", Check(false)),
    ("Exclude from Light Attachment Group", Check(false)),
    ("Single Sample Shadow from Stationary Lights", Check(false)),
    ("Static When Not Moveable", Check(true)),
    ("Lighting Channels", Channels),
];
const MESH_PAINT: &[(&str, Value)] = &[
    ("Enable Vertex Color Mesh Painting", Check(true)),
    ("Enable Texture Color Mesh Painting", Check(true)),
    ("Mesh Paint Texture", Choice("None")),
];
const RENDERING: &[(&str, Value)] = &[
    ("Custom Primitive Data Defaults", Text("0 Array elements")),
    ("Actor Hidden In Game", Check(false)),
];
const VIRTUAL_TEXTURE: &[(&str, Value)] = &[
    ("Draw in Virtual Textures", Text("0 Array elements")),
    ("Draw in Main Pass", Choice("Never")),
];
const VIRTUAL_ADVANCED: &[(&str, Value)] = &[
    ("Virtual Texture LOD Bias", Text("0")),
    ("Virtual Texture Skip Mips", Text("0")),
    ("Virtual Texture Min Coverage", Text("0")),
];
const RAY_TRACING: &[(&str, Value)] = &[
    (
        "Evaluate World Position Offset in Ray Tracing",
        Check(false),
    ),
    ("Ray Tracing Far Field", Check(false)),
    ("Ray Tracing Group Id", Text("-1")),
    ("Ray Tracing Group Culling Priority", Choice("4 - Default")),
];
const STREAMING: &[(&str, Value)] = &[
    ("Ignore Instance for Texture Streaming", Check(false)),
    ("Streaming Distance Multiplier", Text("1.0")),
    ("Force Mip Streaming", Check(false)),
];
const MATERIAL_PARAMETERS: &[(&str, Value)] =
    &[("Enable Material Parameter Caching", Check(false))];
const MOBILE: &[(&str, Value)] = &[("Receive CSM Shadows", Check(true))];
const PHYSICS: &[(&str, Value)] = &[
    ("One Way Interaction", Check(false)),
    ("Override Solver Async Delta Time", Check(false)),
    ("Solver Async Delta Time", Text("0.016667")),
    ("Max Depenetration Velocity", Text("0.0")),
    ("Inertia Tensor Scale", Text("1.0   1.0   1.0")),
    ("Custom Sleep Threshold Multiplier", Text("1.0")),
    ("Stabilization Threshold Multiplier", Text("1.0")),
    ("Generate Wake Events", Check(false)),
    ("Update Mass when Scale Changes", Check(true)),
    ("Should Update Physics Volume", Check(false)),
];
const COLLISION: &[(&str, Value)] = &[
    ("Simulation Generates Hit Events", Check(false)),
    ("Phys Material Override", Choice("None")),
    ("Generate Overlap Events", Check(false)),
    ("Can Character Step Up On", Choice("Yes")),
    ("Collision Presets", Choice("NoCollision")),
    ("Collision Enabled", Choice("No Collision")),
    ("Object Type", Choice("WorldStatic")),
    ("Collision Responses", Responses),
    (
        "Generate Overlap Events During Level Streaming",
        Check(false),
    ),
    (
        "Update Overlaps Method During Level Streaming",
        Choice("Use Config Default"),
    ),
    (
        "Default Update Overlaps Method During Level Streaming",
        Choice("Only Update Movable"),
    ),
];
const COLLISION_ADVANCED: &[(&str, Value)] = &[
    ("Use CCD", Check(false)),
    ("Use MACD", Check(false)),
    ("Ignore Analytic Collisions", Check(false)),
    ("Smooth Edge Collisions", Check(false)),
    ("Always Create Physics State", Check(false)),
    ("Multi Body Overlap", Check(false)),
    ("Trace Complex on Move", Check(false)),
    ("Return Material on Move", Check(false)),
    ("Consider for Actor Placement when Hidden", Check(false)),
    ("Relevant for Level Bounds", Check(true)),
];
const ACTOR: &[(&str, Value)] = &[
    ("Actor Guid", Text("Managed by project")),
    ("1 selected in", Text("Current Scene")),
    ("Convert Actor", Choice("Select a Type")),
    ("Can be Damaged", Check(false)),
    ("Initial Life Span", Text("0.0")),
    (
        "Spawn Collision Handling Method",
        Choice("Always Spawn, Ignore Collisions"),
    ),
    ("Find Camera Component when View Target", Check(true)),
    ("Ignores Origin Shifting", Check(false)),
    ("Can be in Cluster", Check(false)),
    ("Migrating Asset", Check(false)),
    ("Pivot Offset", Text("0.0   0.0   0.0")),
    ("Layers", Text("0 Array elements")),
    ("Tags", Text("0 Array elements")),
];
const LOD: &[(&str, Value)] = &[("Max LODLevel", Text("-1"))];
const HLOD: &[(&str, Value)] = &[
    (
        "Use Landscape for Culling Invisible HLOD Vertices",
        Check(false),
    ),
    ("HLOD Texture Size Policy", Choice("Specific Size")),
    ("HLOD Texture Size", Text("64")),
    ("HLOD Material Override", Choice("None")),
    ("HLOD Mesh Source LOD Policy", Choice("Specific LOD")),
    ("HLOD Mesh Source LOD", Text("3")),
    ("Include Actor in HLOD", Check(true)),
    ("HLOD Layer", Choice("None")),
];
const MISC: &[(&str, Value)] = &[
    ("Used for Navigation", Check(true)),
    ("Fill Collision Under Landscape for Navmesh", Check(false)),
    ("Navigation Geometry Gathering Mode", Choice("Default")),
    ("Net Load on Client", Check(true)),
    ("Auto Receive Input", Choice("Disabled")),
    ("Input Priority", Text("0")),
    ("Is Editor Only Actor", Check(false)),
];

const ACTOR_HLOD: &[(&str, Value)] = &[
    ("Include Component in HLOD", Check(false)),
    ("Include Actor in HLOD", Check(false)),
    ("HLOD Layer", Choice("None")),
];
const ACTOR_PARTITION: &[(&str, Value)] = &[
    ("Runtime Grid", Text("None")),
    ("Is Spatially Loaded", Check(false)),
];
const ACTOR_DATA: &[(&str, Value)] = &[
    ("Data Layer Assets", Text("0 Array elements")),
    ("External Data Layer Asset", Choice("None")),
];

const WORLD_GROUPS: &[(&str, &str, &[(&str, Value)])] = &[
    (
        "partition-setup",
        "World Partition Setup",
        &[
            ("Enable Streaming", Check(false)),
            ("Runtime Hash Class", Choice("WorldPartitionRuntimeHashSet")),
        ],
    ),
    (
        "runtime",
        "Runtime Settings",
        &[
            ("Runtime Partitions", Text("1 Array element")),
            ("Runtime Cells Transformer Stack", Text("0 Array elements")),
            ("Default HLOD Layer", Choice("None")),
        ],
    ),
    (
        "game",
        "Game Mode",
        &[
            ("GameMode Override", Choice("None")),
            ("Selected GameMode", Text("None")),
        ],
    ),
    (
        "physics",
        "Physics",
        &[
            ("Override World Gravity", Check(false)),
            ("Global Gravity Z", Text("0.0")),
            ("Async Physics Tick Enabled", Check(false)),
            (
                "Default Physics Volume Class",
                Choice("DefaultPhysicsVolume"),
            ),
            ("Physics Collision Handler Class", Choice("None")),
        ],
    ),
    (
        "lightmass",
        "Lightmass",
        &[("Lightmass Settings", Text("Not available"))],
    ),
    (
        "world",
        "World",
        &[
            ("Use Client Side Level Streaming Volumes", Check(false)),
            ("Kill Z", Text("-1048575.0")),
        ],
    ),
    ("vr", "VR", &[("World to Meters", Text("100.0"))]),
    (
        "lightmass-volume",
        "Lightmass Volume Lighting",
        &[("Volumetric Lightmap Loading Range", Text("6400.0"))],
    ),
    (
        "visibility",
        "Precomputed Visibility",
        &[("Precompute Visibility", Check(false))],
    ),
    (
        "broadphase",
        "Broadphase",
        &[
            ("Override Default Broadphase Settings", Check(false)),
            ("Broadphase Settings", Text("Not available")),
        ],
    ),
    (
        "net",
        "Network",
        &[("Reuse Address and Port", Check(false))],
    ),
    (
        "foliage",
        "Foliage",
        &[
            ("Instanced Foliage Grid Size", Text("25600")),
            ("Show Instanced Foliage Grid", Check(false)),
        ],
    ),
    (
        "terrain",
        "Landscape",
        &[("Landscape Spline Meshes Grid Size", Text("25600"))],
    ),
    (
        "navigation",
        "Navigation",
        &[
            ("Navigation Data Chunk Grid Size", Text("102400")),
            ("Navigation Data Builder Loading Cell Size", Text("409600")),
            ("Base Navmesh Data Layers", Text("0 Array elements")),
        ],
    ),
    (
        "render",
        "Rendering",
        &[
            (
                "Default Max DistanceField Occlusion Distance",
                Text("600.0"),
            ),
            ("Global DistanceField View Distance", Text("20000.0")),
            (
                "Dynamic Indirect Shadows Self Shadowing Intensity",
                Text("0.8"),
            ),
        ],
    ),
    (
        "nanite",
        "Nanite",
        &[("Nanite Settings", Text("Out of scope"))],
    ),
    (
        "audio",
        "Audio",
        &[
            ("Default Reverb Settings", Text("Not available")),
            ("Default Ambient Zone Settings", Text("Not available")),
            ("Default Base Sound Mix", Choice("None")),
        ],
    ),
    (
        "tick",
        "Tick",
        &[("Allow Tick Before Begin Play", Check(true))],
    ),
    (
        "bookmark",
        "Bookmark",
        &[("Default Bookmark", Choice("None"))],
    ),
    (
        "networking",
        "Networking",
        &[
            ("Remote Role", Choice("Simulated Proxy")),
            ("Role", Choice("Authority")),
        ],
    ),
    ("ai", "AI", &[("AI Settings", Text("Out of scope"))]),
    (
        "partition",
        "World Partition",
        &[("Default World Partition Settings", Text("Not available"))],
    ),
    (
        "userdata",
        "Asset User Data",
        &[
            ("Asset User Data", Text("0 Array elements")),
            ("Asset User Data Editor Only", Text("0 Array elements")),
        ],
    ),
    (
        "cook",
        "Cooking",
        &[("Cooking Settings", Text("Out of scope"))],
    ),
];

fn matches(filter: &str, name: &str) -> bool {
    filter
        .split_whitespace()
        .all(|part| name.to_lowercase().contains(part))
}

fn section(
    ui: &mut egui::Ui,
    id: &str,
    heading: &str,
    filter: &str,
    rows: &[(&str, Value)],
    open: bool,
) {
    let group = matches(filter, heading) && !filter.is_empty();
    if !group && !rows.iter().any(|(name, _)| matches(filter, name)) {
        return;
    }
    let width = (ui.available_width() * 0.47).clamp(90., 345.);
    egui::Frame::new()
        .fill(C::from_gray(37))
        .inner_margin(3)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            egui::CollapsingHeader::new(heading)
                .id_salt(id)
                .default_open(open)
                .open((!filter.is_empty()).then_some(true))
                .show(ui, |ui| {
                    egui::Grid::new(id)
                        .num_columns(2)
                        .striped(true)
                        .spacing([5., 3.])
                        .show(ui, |ui| {
                            for &(label, value) in rows {
                                if !group && !matches(filter, label) {
                                    continue;
                                }
                                ui.add_sized(
                                    [width, 19.],
                                    egui::Label::new(label).truncate().halign(egui::Align::LEFT),
                                )
                                .on_hover_text(label);
                                ui.add_enabled_ui(false, |ui| match value {
                                    Check(mut checked) => {
                                        ui.checkbox(&mut checked, "");
                                    }
                                    Text(text) => {
                                        let mut s = text.to_owned();
                                        ui.add(
                                            egui::TextEdit::singleline(&mut s).desired_width(110.),
                                        );
                                    }
                                    Choice(option) => {
                                        egui::ComboBox::from_id_salt(label)
                                            .selected_text(option)
                                            .show_ui(ui, |_| {});
                                    }
                                    Channels => {
                                        ui.horizontal(|ui| {
                                            for n in 0..3 {
                                                let _ = ui.selectable_label(n == 0, n.to_string());
                                            }
                                        });
                                    }
                                    Responses => {
                                        egui::Grid::new("details-collision-response-matrix").show(
                                            ui,
                                            |ui| {
                                                for heading in
                                                    ["Channel", "Ignore", "Overlap", "Block"]
                                                {
                                                    ui.label(heading);
                                                }
                                                ui.end_row();
                                                for (i, name) in [
                                                    "Visibility",
                                                    "Camera",
                                                    "WorldStatic",
                                                    "WorldDynamic",
                                                    "Pawn",
                                                    "PhysicsBody",
                                                    "Vehicle",
                                                ]
                                                .into_iter()
                                                .enumerate()
                                                {
                                                    ui.label(name);
                                                    for column in 0..3 {
                                                        let mut checked =
                                                            column == if i < 2 { 0 } else { 2 };
                                                        ui.checkbox(&mut checked, "");
                                                    }
                                                    ui.end_row();
                                                }
                                            },
                                        );
                                    }
                                })
                                .response
                                .on_disabled_hover_text(
                                    "Reference setting. This control is not implemented in Rust3D.",
                                );
                                ui.end_row();
                            }
                        });
                });
        });
}

impl Editor {
    pub(super) fn world_settings_details(&mut self, ui: &mut egui::Ui) {
        let id = egui::Id::new(("world-settings-search", &self.project.root));
        let mut search = ui
            .ctx()
            .data(|d| d.get_temp::<String>(id))
            .unwrap_or_default();
        ui.add(
            egui::TextEdit::singleline(&mut search)
                .hint_text("Search")
                .desired_width(f32::INFINITY),
        );
        ui.ctx().data_mut(|d| d.insert_temp(id, search.clone()));
        let filter = search.trim().to_lowercase();
        egui::ScrollArea::vertical()
            .id_salt("world-settings-categories")
            .show(ui, |ui| {
                if matches(&filter, "Animation Sequence display rate") {
                    egui::CollapsingHeader::new("Animation")
                        .default_open(true)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label("Sequence display rate");
                                egui::ComboBox::from_id_salt("world_fps")
                                    .selected_text(format!("{} fps", self.project.sequence.fps))
                                    .show_ui(ui, |ui| {
                                        for rate in crate::sequence::RATES {
                                            self.dirty |= ui
                                                .selectable_value(
                                                    &mut self.project.sequence.fps,
                                                    rate,
                                                    format!("{rate} fps"),
                                                )
                                                .changed();
                                        }
                                    });
                            });
                            if ui.button("Viewport Preferences").clicked() {
                                self.open_preferences();
                            }
                        });
                }
                for &(id, title, rows) in WORLD_GROUPS {
                    section(ui, id, title, &filter, rows, false);
                }
            });
    }

    pub(super) fn detail_chrome(
        &mut self,
        ui: &mut egui::Ui,
        index: usize,
    ) -> (DetailPage, String) {
        let id = egui::Id::new(("details-tabs", &self.project.root));
        let mut state = ui
            .ctx()
            .data(|d| d.get_temp::<DetailState>(id))
            .unwrap_or_default();
        let actor = &self.project.actors[index];
        let asset = actor.asset;
        let name = actor.name.clone();
        let has_mesh = actor.scene.is_none() && self.project.assets[asset].builtin.is_none();
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::Label::new(RichText::new(name).strong()).wrap());
            if ui
                .add_enabled(has_mesh, egui::Button::new("Asset Editor"))
                .clicked()
            {
                self.open_mesh_editor(asset);
            }
        });
        ui.add(
            egui::TextEdit::singleline(&mut state.search)
                .hint_text("Search")
                .desired_width(f32::INFINITY),
        );
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(5., 5.);
            for (page, label) in DetailPage::TABS {
                let response = ui.add(egui::Button::new(label).fill(if state.page == page {
                    BLUE
                } else {
                    TOOL
                }));
                #[cfg(test)]
                ui.ctx().data_mut(|d| {
                    d.insert_temp(
                        egui::Id::new(("test-details-category", label)),
                        response.rect,
                    )
                });
                if response.clicked() {
                    state.page = page;
                }
            }
        });
        ui.separator();
        let view = (state.page, state.search.trim().to_lowercase());
        ui.ctx().data_mut(|d| d.insert_temp(id, state));
        view
    }

    pub(super) fn show_detail_category(
        &mut self,
        ui: &mut egui::Ui,
        actor: &mut crate::project::Actor,
        page: DetailPage,
        filter: &str,
    ) {
        let show = |expected| page == expected || page == DetailPage::All;
        if show(DetailPage::Rendering)
            && matches!(
                actor.scene,
                Some(crate::project::SceneActor::DirectionalLight(_))
            )
        {
            directional_reference(ui, filter);
        }
        if show(DetailPage::Actor) {
            section(ui, "inspect-actor", "Actor", filter, ACTOR, true);
        }
        if show(DetailPage::Lod) {
            section(ui, "inspect-lod", "LOD", filter, LOD, true);
            section(ui, "inspect-hlod", "HLOD", filter, HLOD, true);
        }
        if show(DetailPage::Misc) {
            section(ui, "inspect-misc", "Misc", filter, MISC, true);
        }
        if show(DetailPage::Physics) {
            if actor.scene.is_none()
                && self.project.assets[actor.asset].builtin.is_none()
                && filter.is_empty()
            {
                self.physics_controls(ui, actor);
            }
            section(ui, "inspect-physics", "Physics Body", filter, PHYSICS, true);
            section(
                ui,
                "inspect-collision",
                "Collision",
                filter,
                COLLISION,
                true,
            );
            section(
                ui,
                "inspect-collision-advanced",
                "Advanced Collision",
                filter,
                COLLISION_ADVANCED,
                false,
            );
        }
        if show(DetailPage::Streaming) {
            section(ui, "inspect-stream-hlod", "HLOD", filter, ACTOR_HLOD, true);
            section(
                ui,
                "inspect-stream-partition",
                "World Partition",
                filter,
                ACTOR_PARTITION,
                true,
            );
            section(
                ui,
                "inspect-stream-data",
                "Data Layers",
                filter,
                ACTOR_DATA,
                true,
            );
        }
        if show(DetailPage::Rendering) {
            if matches(filter, "Materials Element") {
                egui::CollapsingHeader::new("Materials")
                    .default_open(true)
                    .show(ui, |ui| {
                        let slots: Vec<_> = self.project.assets[actor.asset]
                            .mesh
                            .materials
                            .iter()
                            .enumerate()
                            .map(|(slot, m)| (slot, m.name.clone()))
                            .collect();
                        if slots.is_empty() {
                            ui.weak("No assigned material slots.");
                        }
                        for (slot, name) in slots {
                            ui.horizontal(|ui| {
                                ui.label(format!("Element {slot}"));
                                let r = ui.button(name).on_hover_text("Open Material Editor");
                                if r.clicked() {
                                    self.open_material_editor(actor.asset, slot);
                                }
                            });
                        }
                        ui.add_enabled(false, egui::Button::new("Bake Materials"))
                            .on_disabled_hover_text("Material baking is not implemented.");
                    });
            }
            section(ui, "inspect-lighting", "Lighting", filter, LIGHTING, true);
            section(
                ui,
                "inspect-lighting-advanced",
                "Advanced Lighting",
                filter,
                LIGHT_ADVANCED,
                false,
            );
            section(
                ui,
                "inspect-mesh-paint",
                "Mesh Painting",
                filter,
                MESH_PAINT,
                true,
            );
            if matches(filter, "Visible") {
                let visible = ui.checkbox(&mut actor.visible, "Visible");
                #[cfg(test)]
                ui.ctx().data_mut(|d| {
                    d.insert_temp(egui::Id::new("test-details-render-visible"), visible.rect)
                });
                #[cfg(not(test))]
                let _ = visible;
            }
            section(ui, "inspect-render", "Rendering", filter, RENDERING, true);
            section(
                ui,
                "inspect-vt",
                "Virtual Texture",
                filter,
                VIRTUAL_TEXTURE,
                true,
            );
            section(
                ui,
                "inspect-vt-advanced",
                "Advanced Virtual Texture",
                filter,
                VIRTUAL_ADVANCED,
                false,
            );
            section(ui, "inspect-ray", "Ray Tracing", filter, RAY_TRACING, false);
            section(
                ui,
                "inspect-render-stream",
                "Texture Streaming",
                filter,
                STREAMING,
                false,
            );
            section(
                ui,
                "inspect-param",
                "Material Parameters",
                filter,
                MATERIAL_PARAMETERS,
                false,
            );
            section(ui, "inspect-mobile", "Mobile", filter, MOBILE, false);
        } else if show(DetailPage::Streaming) {
            section(
                ui,
                "inspect-stream",
                "Texture Streaming",
                filter,
                STREAMING,
                true,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires a native wgpu adapter; exercises Details through actual clicks"]
    fn details_panel_rendering_search_and_visibility_update_the_scene() -> anyhow::Result<()> {
        let state = super::super::tests::offscreen_gpu()?;
        let ctx = egui::Context::default();
        super::super::theme(&ctx);
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Details Studio")?;
        let actor = project.create_terrain()?;
        let mut app = Editor::from_project(Viewport::new(&state), project)?;
        app.select_actor(actor);
        let frame = |app: &mut Editor, events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1560., 950.))),
                    events,
                    ..Default::default()
                },
                |ctx| app.draw(ctx),
            );
        };
        let click = |app: &mut Editor, id| {
            let p = ctx
                .data(|d| d.get_temp::<Rect>(id))
                .expect("Details control is rendered")
                .center();
            for pressed in [true, false] {
                frame(
                    app,
                    vec![
                        egui::Event::PointerMoved(p),
                        egui::Event::PointerButton {
                            pos: p,
                            pressed,
                            button: egui::PointerButton::Primary,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        for _ in 0..2 {
            frame(&mut app, vec![]);
        }
        click(
            &mut app,
            egui::Id::new(("test-details-category", "Rendering")),
        );
        let id = egui::Id::new(("details-tabs", &app.project.root));
        assert!(ctx
            .data(|d| d.get_temp::<DetailState>(id))
            .is_some_and(|s| s.page == DetailPage::Rendering));
        ctx.data_mut(|d| {
            d.insert_temp(
                id,
                DetailState {
                    page: DetailPage::Rendering,
                    search: "visible".into(),
                },
            )
        });
        frame(&mut app, vec![]);
        assert!(app.project.actors[actor].visible);
        click(&mut app, egui::Id::new("test-details-render-visible"));
        assert!(!app.project.actors[actor].visible);
        app.project.save()?;
        assert!(!Project::open(&app.project.root)?.actors[actor].visible);
        Ok(())
    }

    #[test]
    fn rendering_reference_catalog_covers_tail_sections() {
        assert_eq!(RAY_TRACING.len(), 4);
        assert_eq!(STREAMING.len(), 3);
        assert_eq!(VIRTUAL_TEXTURE.len() + VIRTUAL_ADVANCED.len(), 5);
        assert!(LIGHT_ADVANCED
            .iter()
            .any(|(name, _)| matches("contact shadow", name)));
        assert!(!matches("dynamic inset", "Far Shadow"));
    }
}

fn directional_reference(ui: &mut egui::Ui, filter: &str) {
    use Value::{Check, Choice, Text};
    let groups: &[(&str, &str, &[(&str, Value)])] = &[
        (
            "sun-light",
            "Light",
            &[
                ("Source Angle", Text("0.7357")),
                ("Source Soft Angle", Text("0.0")),
                ("Affects World", Check(true)),
                ("Cast Shadows", Check(true)),
                ("Indirect Lighting Intensity", Text("1.0")),
                ("Volumetric Scattering Intensity", Text("1.0")),
                ("Editor Billboard Scale", Text("1.0")),
            ],
        ),
        (
            "sun-lightmass",
            "Lightmass",
            &[
                ("Light Source Angle", Text("1.0")),
                ("Indirect Lighting Saturation", Text("1.0")),
                ("Shadow Exponent", Text("2.0")),
                ("Use Area Shadows for Stationary Light", Check(false)),
            ],
        ),
        (
            "sun-shafts",
            "Light Shafts",
            &[
                ("Light Shaft Occlusion", Check(true)),
                ("Occlusion Mask Darkness", Text("0.05")),
                ("Occlusion Depth Range", Text("100000.0")),
                ("Light Shaft Bloom", Check(false)),
                ("Bloom Scale", Text("0.2")),
                ("Bloom Threshold", Text("0.0")),
                ("Bloom Max Brightness", Text("100.0")),
                ("Bloom Tint", Text("White")),
            ],
        ),
        (
            "sun-csm",
            "Cascaded Shadow Maps",
            &[
                ("Dynamic Shadow Distance", Text("20000.0")),
                ("Num Dynamic Shadow Cascades", Text("4")),
                ("Distribution Exponent", Text("3.0")),
                ("Transition Fraction", Text("0.1")),
                ("Distance Fadeout Fraction", Text("0.1")),
            ],
        ),
        (
            "sun-df",
            "Distance Field Shadows",
            &[
                ("DistanceField Shadow Distance", Text("30000.0")),
                ("Distance Field Shadows", Check(false)),
            ],
        ),
        (
            "sun-ray",
            "Ray Tracing",
            &[
                ("Shadow Source Angle Factor", Text("1.0")),
                ("Samples Per Pixel", Text("1")),
            ],
        ),
        (
            "sun-cloud",
            "Atmosphere and Cloud",
            &[
                ("Cast Shadows on Clouds", Check(true)),
                ("Cast Shadows on Atmosphere", Check(true)),
                ("Cast Cloud Shadows", Check(false)),
                ("Cloud Scattered Luminance Scale", Text("White")),
            ],
        ),
        (
            "sun-performance",
            "Performance",
            &[
                ("Max Draw Distance", Text("0.0")),
                ("Max Distance Fade Range", Text("0.0")),
            ],
        ),
        (
            "sun-lightfn",
            "Light Function",
            &[
                ("Light Function Material", Choice("None")),
                ("Light Function Scale", Text("4235.453613")),
                ("Fade Distance", Text("77466.1875")),
                ("Disabled Brightness", Text("0.696")),
            ],
        ),
        (
            "sun-tags",
            "Tags",
            &[("Component Tags", Text("0 Array elements"))],
        ),
        (
            "sun-cooking",
            "Cooking",
            &[("Is Editor Only", Check(false))],
        ),
        (
            "sun-network",
            "Networking",
            &[
                ("Remote Role", Choice("None")),
                ("Role", Choice("Authority")),
            ],
        ),
        ("sun-users", "Asset User Data", &[]),
        ("sun-nav", "Navigation", &[]),
        ("sun-instance", "Level Instance", &[]),
    ];
    for &(id, title, rows) in groups {
        if rows.is_empty() {
            if filter.is_empty() || title.to_lowercase().contains(filter) {
                egui::CollapsingHeader::new(title)
                    .id_salt(id)
                    .show(ui, |ui| {
                        ui.weak("Reference only");
                    });
            }
        } else {
            section(ui, id, title, filter, rows, false);
        }
    }
}
