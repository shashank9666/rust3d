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
pub(super) struct DetailState {
    page: DetailPage,
    search: String,
    favorites_only: bool,
    favorites: std::collections::BTreeSet<String>,
}

const ACTIVE_DETAIL_ROOT: &str = "details-active-root";

fn detail_state_id(root: &std::path::Path) -> egui::Id {
    egui::Id::new(("details-tabs", root))
}

fn load_detail_state(ctx: &egui::Context, root: &std::path::Path) -> DetailState {
    ctx.data(|d| d.get_temp::<DetailState>(detail_state_id(root)))
        .unwrap_or_default()
}

pub(super) fn favorites_only(ctx: &egui::Context, root: &std::path::Path) -> bool {
    load_detail_state(ctx, root).favorites_only
}

pub(super) fn has_any_favorite(ctx: &egui::Context, root: &std::path::Path, keys: &[&str]) -> bool {
    let state = load_detail_state(ctx, root);
    keys.iter().any(|k| state.favorites.contains(*k))
}

pub(super) fn toggle_favorite(ctx: &egui::Context, root: &std::path::Path, key: &str) {
    let id = detail_state_id(root);
    let mut state = load_detail_state(ctx, root);
    if !state.favorites.remove(key) {
        state.favorites.insert(key.to_owned());
    }
    ctx.data_mut(|d| d.insert_temp(id, state));
}

pub(super) fn star_button_for_root(
    ui: &mut egui::Ui,
    root: &std::path::Path,
    key: &str,
) -> egui::Response {
    let starred = load_detail_state(ui.ctx(), root).favorites.contains(key);
    let glyph = if starred { "★" } else { "☆" };
    let color = if starred {
        C::from_rgb(245, 197, 66)
    } else {
        DIM
    };
    let response = ui
        .add_sized(
            [16., 18.],
            egui::Button::new(RichText::new(glyph).size(12.).color(color)).frame(false),
        )
        .on_hover_text(if starred {
            "Unpin from Details Favorites"
        } else {
            "Pin to Details Favorites"
        });
    #[cfg(test)]
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            egui::Id::new(("test-details-favorite", key.to_owned())),
            response.rect,
        )
    });
    if response.clicked() {
        toggle_favorite(ui.ctx(), root, key);
    }
    response
}

pub(super) fn active_detail_star(ui: &mut egui::Ui, key: &str) {
    let root = ui
        .ctx()
        .data(|d| d.get_temp::<std::path::PathBuf>(egui::Id::new(ACTIVE_DETAIL_ROOT)));
    if let Some(root) = root {
        star_button_for_root(ui, &root, key);
    }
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

pub(super) fn matches(filter: &str, name: &str) -> bool {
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
    section_inner(ui, None, id, heading, filter, rows, open);
}

fn detail_section(
    ui: &mut egui::Ui,
    root: &std::path::Path,
    id: &str,
    heading: &str,
    filter: &str,
    rows: &[(&str, Value)],
    open: bool,
) {
    section_inner(ui, Some(root), id, heading, filter, rows, open);
}

fn section_inner(
    ui: &mut egui::Ui,
    fav_root: Option<&std::path::Path>,
    id: &str,
    heading: &str,
    filter: &str,
    rows: &[(&str, Value)],
    open: bool,
) {
    let state = fav_root.map(|root| load_detail_state(ui.ctx(), root));
    let fav_only = state.as_ref().is_some_and(|s| s.favorites_only);
    let group = !fav_only && matches(filter, heading) && !filter.is_empty();
    let row_visible = |name: &str| {
        (group || matches(filter, name))
            && (!fav_only || state.as_ref().is_some_and(|s| s.favorites.contains(name)))
    };
    if !rows.iter().any(|(name, _)| row_visible(name)) {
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
                .open((!filter.is_empty() || fav_only).then_some(true))
                .show(ui, |ui| {
                    egui::Grid::new(id)
                        .num_columns(2)
                        .striped(true)
                        .spacing([5., 3.])
                        .show(ui, |ui| {
                            for &(label, value) in rows {
                                if !row_visible(label) {
                                    continue;
                                }
                                if let Some(root) = fav_root {
                                    ui.allocate_ui(egui::vec2(width, 19.), |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 2.;
                                            star_button_for_root(ui, root, label);
                                            ui.add(
                                                egui::Label::new(label)
                                                    .truncate()
                                                    .halign(egui::Align::LEFT),
                                            )
                                            .on_hover_text(label);
                                        });
                                    });
                                } else {
                                    ui.add_sized(
                                        [width, 19.],
                                        egui::Label::new(label)
                                            .truncate()
                                            .halign(egui::Align::LEFT),
                                    )
                                    .on_hover_text(label);
                                }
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
        ui.horizontal(|ui| {
            let reserve = if search.is_empty() { 0. } else { 28. };
            ui.add(
                egui::TextEdit::singleline(&mut search)
                    .hint_text("Search")
                    .desired_width((ui.available_width() - reserve).max(60.)),
            );
            if !search.is_empty()
                && ui
                    .add_sized([22., 22.], egui::Button::new("×"))
                    .on_hover_text("Clear search filter")
                    .clicked()
            {
                search.clear();
            }
        });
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
                if matches(&filter, "World Partition Streaming OFPA") {
                    egui::CollapsingHeader::new("World Partition & OFPA (Live)")
                        .default_open(true)
                        .show(ui, |ui| {
                            let mut wp = self.project.world.partition.enabled;
                            if ui.checkbox(&mut wp, "Enable World Partition Streaming").changed() {
                                self.project.world.partition.enabled = wp;
                                self.dirty = true;
                            }
                            if ui.small_button("Open World Partition Window...").clicked() {
                                self.large_worlds.partition_open = true;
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
        let id = detail_state_id(&self.project.root);
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                egui::Id::new(ACTIVE_DETAIL_ROOT),
                self.project.root.clone(),
            )
        });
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
        ui.horizontal(|ui| {
            let reserve = if state.search.is_empty() { 30. } else { 58. };
            ui.add(
                egui::TextEdit::singleline(&mut state.search)
                    .hint_text("Search (or space-separated words)")
                    .desired_width((ui.available_width() - reserve).max(60.)),
            );
            if !state.search.is_empty() {
                let clear = ui
                    .add_sized([22., 22.], egui::Button::new("×"))
                    .on_hover_text("Clear search filter");
                #[cfg(test)]
                ui.ctx().data_mut(|d| {
                    d.insert_temp(egui::Id::new("test-details-search-clear"), clear.rect)
                });
                if clear.clicked() {
                    state.search.clear();
                }
            }
            let star = ui
                .add_sized(
                    [24., 22.],
                    egui::Button::new(
                        RichText::new(if state.favorites_only { "★" } else { "☆" }).color(
                            if state.favorites_only {
                                C::from_rgb(245, 197, 66)
                            } else {
                                TEXT
                            },
                        ),
                    )
                    .fill(if state.favorites_only { BLUE } else { TOOL }),
                )
                .on_hover_text("Favorites only (click ☆ next to any property to pin it)");
            #[cfg(test)]
            ui.ctx().data_mut(|d| {
                d.insert_temp(egui::Id::new("test-details-favorites-toggle"), star.rect)
            });
            if star.clicked() {
                state.favorites_only = !state.favorites_only;
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(4., 4.);
            for (page, label) in DetailPage::TABS {
                let active = !state.favorites_only && state.page == page;
                let response =
                    ui.add(egui::Button::new(label).fill(if active { BLUE } else { TOOL }));
                #[cfg(test)]
                ui.ctx().data_mut(|d| {
                    d.insert_temp(
                        egui::Id::new(("test-details-category", label)),
                        response.rect,
                    )
                });
                if response.clicked() {
                    state.page = page;
                    state.favorites_only = false;
                }
            }
        });
        ui.separator();
        let effective_page = if state.favorites_only {
            DetailPage::All
        } else {
            state.page
        };
        let view = (effective_page, state.search.trim().to_lowercase());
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
        let root = self.project.root.clone();
        let state = load_detail_state(ui.ctx(), &root);
        let fav_only = state.favorites_only;
        if fav_only && state.favorites.is_empty() {
            ui.add_space(6.);
            ui.weak("No favorite properties pinned yet. Click ☆ beside any property to pin it.");
            if ui.button("Show All Properties").clicked() {
                let id = detail_state_id(&root);
                let mut next = state;
                next.favorites_only = false;
                ui.ctx().data_mut(|d| d.insert_temp(id, next));
            }
            return;
        }
        let show = |expected| page == expected || page == DetailPage::All;
        if show(DetailPage::Rendering)
            && matches!(
                actor.scene,
                Some(crate::project::SceneActor::DirectionalLight(_))
            )
        {
            directional_reference(ui, &root, filter);
        }
        if show(DetailPage::Actor) {
            detail_section(ui, &root, "inspect-actor", "Actor", filter, ACTOR, true);
        }
        if show(DetailPage::Lod) {
            detail_section(ui, &root, "inspect-lod", "LOD", filter, LOD, true);
            detail_section(ui, &root, "inspect-hlod", "HLOD", filter, HLOD, true);
        }
        if show(DetailPage::Misc) {
            detail_section(ui, &root, "inspect-misc", "Misc", filter, MISC, true);
        }
        if show(DetailPage::Physics) {
            if actor.scene.is_none()
                && self.project.assets[actor.asset].builtin.is_none()
                && (filter.is_empty() || matches(filter, "Physics Collider"))
                && (!fav_only || state.favorites.contains("Physics"))
            {
                ui.horizontal(|ui| {
                    star_button_for_root(ui, &root, "Physics");
                    self.physics_controls(ui, actor);
                });
            }
            detail_section(
                ui,
                &root,
                "inspect-physics",
                "Physics Body",
                filter,
                PHYSICS,
                true,
            );
            detail_section(
                ui,
                &root,
                "inspect-collision",
                "Collision",
                filter,
                COLLISION,
                true,
            );
            detail_section(
                ui,
                &root,
                "inspect-collision-advanced",
                "Advanced Collision",
                filter,
                COLLISION_ADVANCED,
                false,
            );
        }
        if show(DetailPage::Streaming) {
            if !fav_only && matches(filter, "Streaming Spatially Loaded Data Layers") {
                egui::CollapsingHeader::new("Streaming & Data Layers (Live)")
                    .id_salt("inspect-live-streaming-layers")
                    .default_open(true)
                    .show(ui, |ui| {
                        let mut spatially = actor.world.spatially_loaded.unwrap_or(true);
                        if ui.checkbox(&mut spatially, "Is Spatially Loaded").changed() {
                            actor.world.spatially_loaded = Some(spatially);
                        }
                        if self.project.world.layers.is_empty() {
                            ui.weak("No Data Layers created. Open Window > Layers to create layers.");
                        } else {
                            for layer in &self.project.world.layers {
                                let mut member = actor.world.layer_ids.contains(&layer.id);
                                if ui.checkbox(&mut member, &layer.name).changed() {
                                    if member {
                                        if !actor.world.layer_ids.contains(&layer.id) {
                                            actor.world.layer_ids.push(layer.id);
                                        }
                                    } else {
                                        actor.world.layer_ids.retain(|&id| id != layer.id);
                                    }
                                }
                            }
                        }
                        ui.horizontal(|ui| {
                            if ui.small_button("Layers...").clicked() {
                                self.large_worlds.layers_open = true;
                            }
                            if ui.small_button("World Partition...").clicked() {
                                self.large_worlds.partition_open = true;
                            }
                        });
                    });
            }
            detail_section(
                ui,
                &root,
                "inspect-stream-hlod",
                "HLOD",
                filter,
                ACTOR_HLOD,
                true,
            );
            detail_section(
                ui,
                &root,
                "inspect-stream-partition",
                "World Partition",
                filter,
                ACTOR_PARTITION,
                true,
            );
            detail_section(
                ui,
                &root,
                "inspect-stream-data",
                "Data Layers",
                filter,
                ACTOR_DATA,
                true,
            );
        }
        if show(DetailPage::Rendering) {
            if matches(filter, "Materials Element")
                && (!fav_only || state.favorites.contains("Materials"))
            {
                ui.horizontal(|ui| {
                    star_button_for_root(ui, &root, "Materials");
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
                });
            }
            detail_section(ui, &root, "inspect-lighting", "Lighting", filter, LIGHTING, true);
            detail_section(
                ui,
                &root,
                "inspect-lighting-advanced",
                "Advanced Lighting",
                filter,
                LIGHT_ADVANCED,
                false,
            );
            detail_section(
                ui,
                &root,
                "inspect-mesh-paint",
                "Mesh Painting",
                filter,
                MESH_PAINT,
                true,
            );
            if matches(filter, "Visible") && (!fav_only || state.favorites.contains("Visible")) {
                ui.horizontal(|ui| {
                    star_button_for_root(ui, &root, "Visible");
                    let visible = ui.checkbox(&mut actor.visible, "Visible");
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(egui::Id::new("test-details-render-visible"), visible.rect)
                    });
                    #[cfg(not(test))]
                    let _ = visible;
                });
            }
            detail_section(
                ui,
                &root,
                "inspect-render",
                "Rendering",
                filter,
                RENDERING,
                true,
            );
            detail_section(
                ui,
                &root,
                "inspect-vt",
                "Virtual Texture",
                filter,
                VIRTUAL_TEXTURE,
                true,
            );
            detail_section(
                ui,
                &root,
                "inspect-vt-advanced",
                "Advanced Virtual Texture",
                filter,
                VIRTUAL_ADVANCED,
                false,
            );
            detail_section(
                ui,
                &root,
                "inspect-ray",
                "Ray Tracing",
                filter,
                RAY_TRACING,
                false,
            );
            detail_section(
                ui,
                &root,
                "inspect-render-stream",
                "Texture Streaming",
                filter,
                STREAMING,
                false,
            );
            detail_section(
                ui,
                &root,
                "inspect-param",
                "Material Parameters",
                filter,
                MATERIAL_PARAMETERS,
                false,
            );
            detail_section(ui, &root, "inspect-mobile", "Mobile", filter, MOBILE, false);
        } else if show(DetailPage::Streaming) {
            detail_section(
                ui,
                &root,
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
                    ..Default::default()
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

    #[test]
    fn details_multi_term_search_and_favorites_state() {
        assert!(matches("loc rot", "Transform Location Position Rotation Scale"));
        assert!(!matches("loc vis", "Transform Location Position Rotation Scale"));

        let ctx = egui::Context::default();
        let root_a = std::path::PathBuf::from("project_a");
        let root_b = std::path::PathBuf::from("project_b");
        assert!(!favorites_only(&ctx, &root_a));
        toggle_favorite(&ctx, &root_a, "Location");
        toggle_favorite(&ctx, &root_a, "Visible");
        assert!(has_any_favorite(&ctx, &root_a, &["Mobility", "Location"]));
        assert!(!has_any_favorite(&ctx, &root_b, &["Location"]));

        toggle_favorite(&ctx, &root_a, "Location");
        assert!(!has_any_favorite(&ctx, &root_a, &["Location"]));
        assert!(has_any_favorite(&ctx, &root_a, &["Visible"]));

        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            ctx.data_mut(|d| {
                d.insert_temp(egui::Id::new(ACTIVE_DETAIL_ROOT), root_a.clone());
            });
            egui::CentralPanel::default().show(ctx, |ui| {
                active_detail_star(ui, "Cast Shadows");
            });
        });
        let p = ctx
            .data(|d| d.get_temp::<Rect>(egui::Id::new(("test-details-favorite", "Cast Shadows".to_owned()))))
            .expect("star toggle rendered")
            .center();
        for pressed in [true, false] {
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![
                        egui::Event::PointerMoved(p),
                        egui::Event::PointerButton {
                            pos: p,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        active_detail_star(ui, "Cast Shadows");
                    });
                },
            );
        }
        assert!(has_any_favorite(&ctx, &root_a, &["Cast Shadows"]));
    }

    #[test]
    #[ignore = "requires a native wgpu adapter; exercises Details favorites filter across categories"]
    fn details_panel_favorites_filter_across_categories() -> anyhow::Result<()> {
        let state = super::super::tests::offscreen_gpu()?;
        let ctx = egui::Context::default();
        super::super::theme(&ctx);
        let dir = tempfile::tempdir()?;
        let mut project = Project::create(dir.path(), "Favorites Studio")?;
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
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
            frame(app, vec![]);
        };
        for _ in 0..2 {
            frame(&mut app, vec![]);
        }
        toggle_favorite(&ctx, &app.project.root, "Visible");
        click(&mut app, egui::Id::new("test-details-favorites-toggle"));
        assert!(favorites_only(&ctx, &app.project.root));
        assert!(app.project.actors[actor].visible);
        click(&mut app, egui::Id::new("test-details-render-visible"));
        assert!(!app.project.actors[actor].visible);
        Ok(())
    }
}

fn directional_reference(ui: &mut egui::Ui, root: &std::path::Path, filter: &str) {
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
                ("Volumetric Scattering", Text("Height Fog > Volumetric Sun")),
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
            detail_section(ui, root, id, title, filter, rows, false);
        }
    }
}
