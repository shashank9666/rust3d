use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Action {
    New,
    Open,
    Save,
    Import,
    ExportModel,
    Undo,
    Redo,
    History,
    Cut,
    Copy,
    Paste,
    Duplicate,
    Delete,
    Preferences,
    Shortcuts,
    ProjectSettings,
    Drawer,
    Frame,
    Immersive,
    GameView,
    SeqToggle,
    SeqPlay,
    SeqPause,
    SeqStart,
    SeqEnd,
    SeqPrev,
    SeqNext,
    SeqJumpBack,
    SeqJumpForward,
    SeqShuttleBack,
    SeqShuttleForward,
    SeqPrevEdit,
    SeqNextEdit,
    SeqKey,
    SeqInsertKey,
    SeqEnterKey,
    SeqSplit,
    SeqTrimLeft,
    SeqTrimRight,
    SeqSearch,
    LevelNew,
    LevelOpen,
    AssetOpen,
    SaveAs,
    SaveAll,
    ChooseSave,
    ExportAll,
    ZipProject,
    ProjectDirectory,
    ViewportToolbar,
    NativeFullscreen,
    ExportUsd,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Binding {
    key: String,
    command: bool,
    alt: bool,
    shift: bool,
}
impl Binding {
    fn new(key: egui::Key, command: bool, alt: bool, shift: bool) -> Self {
        Self {
            key: key.name().into(),
            command,
            alt,
            shift,
        }
    }
    fn pattern(&self) -> egui::Modifiers {
        let mut m = if self.command {
            egui::Modifiers::COMMAND
        } else {
            egui::Modifiers::NONE
        };
        m.alt = self.alt;
        m.shift = self.shift;
        m
    }
    fn label(&self) -> String {
        format!(
            "{}{}{}{}",
            if self.command {
                if cfg!(target_os = "macos") {
                    "Cmd+"
                } else {
                    "Ctrl+"
                }
            } else {
                ""
            },
            if self.alt { "Alt+" } else { "" },
            if self.shift { "Shift+" } else { "" },
            self.key
        )
    }
    fn allowable_custom(&self, action: Action) -> bool {
        use egui::Key::*;
        let Some(key) = egui::Key::from_name(&self.key) else {
            return false;
        };
        if action == Action::SeqInsertKey && key == I && !self.command && !self.alt && !self.shift {
            return true;
        }
        if action.sequencer() && !self.alt && matches!(key, ArrowUp | ArrowDown | ArrowLeft | ArrowRight | Space | Enter | Comma | Period | Slash) {
            return true;
        }
        if action == Action::NativeFullscreen && key == F11 && self.shift && !self.command && !self.alt {
            return true;
        }
        if self.command {
            !matches!(key, C | V | X)
                && key.name().len() == 1
                && key.name().as_bytes()[0].is_ascii_uppercase()
        } else {
            !self.alt
                && !self.shift
                && matches!(
                    key,
                    F2 | F3 | F4 | F5 | F6 | F7 | F8 | F9 | F10 | F11 | F12 | Delete
                )
        }
    }
}
impl Action {
    const ALL: [Self; 52] = [
        Self::New,
        Self::Open,
        Self::Save,
        Self::Import,
        Self::ExportModel,
        Self::Undo,
        Self::Redo,
        Self::History,
        Self::Cut,
        Self::Copy,
        Self::Paste,
        Self::Duplicate,
        Self::Delete,
        Self::Preferences,
        Self::Shortcuts,
        Self::ProjectSettings,
        Self::Drawer,
        Self::Frame,
        Self::Immersive,
        Self::GameView,
        Self::SeqToggle,
        Self::SeqPlay,
        Self::SeqPause,
        Self::SeqStart,
        Self::SeqEnd,
        Self::SeqPrev,
        Self::SeqNext,
        Self::SeqJumpBack,
        Self::SeqJumpForward,
        Self::SeqShuttleBack,
        Self::SeqShuttleForward,
        Self::SeqPrevEdit,
        Self::SeqNextEdit,
        Self::SeqKey,
        Self::SeqInsertKey,
        Self::SeqEnterKey,
        Self::SeqSplit,
        Self::SeqTrimLeft,
        Self::SeqTrimRight,
        Self::SeqSearch,
        Self::LevelNew,
        Self::LevelOpen,
        Self::AssetOpen,
        Self::SaveAs,
        Self::SaveAll,
        Self::ChooseSave,
        Self::ExportAll,
        Self::ExportUsd,
        Self::ZipProject,
        Self::ProjectDirectory,
        Self::ViewportToolbar,
        Self::NativeFullscreen,
    ];
    pub(super) fn sequencer(self) -> bool {
        matches!(self,
            Self::SeqToggle | Self::SeqPlay | Self::SeqPause | Self::SeqStart | Self::SeqEnd | Self::SeqPrev | Self::SeqNext | Self::SeqJumpBack | Self::SeqJumpForward | Self::SeqShuttleBack | Self::SeqShuttleForward | Self::SeqPrevEdit | Self::SeqNextEdit | Self::SeqKey | Self::SeqInsertKey | Self::SeqEnterKey | Self::SeqSplit | Self::SeqTrimLeft | Self::SeqTrimRight | Self::SeqSearch)
    }
    fn qualified_label(self) -> String {
        if self.sequencer() { format!("Sequencer: {}", self.label()) } else { self.label().into() }
    }
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::New => "New Project…",
            Self::Open => "Open Project…",
            Self::Save => "Save Current Level",
            Self::Import => "Import Into Level…",
            Self::ExportModel => "Export Selected Model…",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::History => "Undo History",
            Self::Cut => "Cut",
            Self::Copy => "Copy",
            Self::Paste => "Paste",
            Self::Duplicate => "Duplicate",
            Self::Delete => "Delete",
            Self::Preferences => "Editor Preferences…",
            Self::Shortcuts => "Keyboard Shortcuts…",
            Self::ProjectSettings => "Project Settings…",
            Self::Drawer => "Toggle Content Drawer",
            Self::Frame => "Frame Selected",
            Self::GameView => "Game View",
            Self::Immersive => "Immersive View",
            Self::SeqToggle => "Play / Pause",
            Self::SeqPlay => "Play Forward",
            Self::SeqPause => "Pause",
            Self::SeqStart => "Go to Start",
            Self::SeqEnd => "Go to End",
            Self::SeqPrev => "Previous Frame",
            Self::SeqNext => "Next Frame",
            Self::SeqJumpBack => "Jump Back 10 Frames",
            Self::SeqJumpForward => "Jump Forward 10 Frames",
            Self::SeqShuttleBack => "Shuttle Backward",
            Self::SeqShuttleForward => "Shuttle Forward",
            Self::SeqPrevEdit => "Previous Key or Section Edge",
            Self::SeqNextEdit => "Next Key or Section Edge",
            Self::SeqInsertKey => "Insert Transform Key (Viewport or Sequencer)",
            Self::SeqKey => "Key Selected Transform",
            Self::SeqEnterKey => "Key Selected Transform (alternate)",
            Self::SeqSplit => "Split Selected Section at Playhead",
            Self::SeqTrimLeft => "Trim Left Edge to Playhead",
            Self::SeqTrimRight => "Trim Right Edge to Playhead",
            Self::LevelNew => "New Level...",
            Self::LevelOpen => "Open Level...",
            Self::AssetOpen => "Open Asset...",
            Self::SaveAs => "Save Current Level As...",
            Self::SaveAll => "Save All",
            Self::ChooseSave => "Choose Files to Save...",
            Self::ExportAll => "Export All...",
            Self::ExportUsd => "Export Scene to USD...",
            Self::ZipProject => "Zip Project...",
            Self::ProjectDirectory => "Open Current Project Directory",
            Self::ViewportToolbar => "Show Viewport Toolbar",
            Self::NativeFullscreen => "Enable Fullscreen",
            Self::SeqSearch => "Search Tracks",
        }
    }
    fn default_key(self) -> Option<Binding> {
        use egui::Key::*;
        match self {
            Self::SeqToggle => return Some(Binding::new(Space, false, false, false)),
            Self::SeqPlay => return Some(Binding::new(ArrowDown, false, false, false)),
            Self::SeqPause => return Some(Binding::new(K, false, false, false)),
            Self::SeqStart => return Some(Binding::new(ArrowUp, false, false, false)),
            Self::SeqEnd => return Some(Binding::new(ArrowUp, true, false, false)),
            Self::SeqPrev => return Some(Binding::new(ArrowLeft, false, false, false)),
            Self::SeqNext => return Some(Binding::new(ArrowRight, false, false, false)),
            Self::SeqJumpBack => return Some(Binding::new(ArrowLeft, false, false, true)),
            Self::SeqJumpForward => return Some(Binding::new(ArrowRight, false, false, true)),
            Self::SeqShuttleBack => return Some(Binding::new(J, false, false, false)),
            Self::SeqShuttleForward => return Some(Binding::new(L, false, false, false)),
            Self::SeqPrevEdit => return Some(Binding::new(Comma, false, false, false)),
            Self::SeqNextEdit => return Some(Binding::new(Period, false, false, false)),
            Self::SeqInsertKey => return Some(Binding::new(I, false, false, false)),
            Self::SeqKey => return Some(Binding::new(S, false, false, false)),
            Self::SeqEnterKey => return Some(Binding::new(Enter, false, false, false)),
            Self::SeqSplit => return Some(Binding::new(Slash, true, false, false)),
            Self::SeqTrimLeft => return Some(Binding::new(Comma, true, false, false)),
            Self::SeqTrimRight => return Some(Binding::new(Period, true, false, false)),
            Self::SeqSearch => return Some(Binding::new(F, true, false, false)),
            _ => {}
        }
        let (key, cmd, alt) = match self {
            Self::LevelNew => (N, true, false),
            Self::LevelOpen => (O, true, false),
            Self::AssetOpen => (P, true, false),
            Self::SaveAs => (S, true, true),
            Self::SaveAll => return Some(Binding::new(S, true, false, true)),
            Self::ChooseSave => return Some(Binding::new(S, true, true, true)),
            Self::ViewportToolbar => return Some(Binding::new(T, true, false, true)),
            Self::NativeFullscreen => return Some(Binding::new(F11, false, false, true)),
            Self::Save => (S, true, false),
            Self::Undo => (Z, true, false),
            Self::Redo => (Y, true, false),
            Self::Cut => (X, true, false),
            Self::Copy => (C, true, false),
            Self::Paste => (V, true, false),
            Self::Duplicate => (D, true, false),
            Self::Delete => (Delete, false, false),
            Self::Preferences => (E, true, true),
            Self::Shortcuts => (K, true, true),
            Self::ProjectSettings => (P, true, true),
            Self::Drawer => (Space, true, false),
            Self::Frame => (F, false, false),
            Self::GameView => (G, false, false),
            Self::Immersive => (F11, false, false),
            _ => return None,
        };
        Some(Binding::new(key, cmd, alt, false))
    }
}

pub(crate) fn valid_bindings(bindings: &BTreeMap<Action, Binding>) -> bool {
    let mut used = Vec::new();
    for action in Action::ALL {
        if let Some(binding) = bindings
            .get(&action)
            .cloned()
            .or_else(|| action.default_key())
        {
            if (bindings.contains_key(&action) && !binding.allowable_custom(action))
                || binding == Binding::new(egui::Key::Z, true, false, true)
                || used.contains(&binding)
            {
                return false;
            }
            used.push(binding);
        }
    }
    true
}

const MAX_SNAPSHOT: usize = 1024 * 1024;
const MAX_EDITS: usize = 16;
pub(super) const BLUEPRINT_EDIT: &str = "Edit Scene Blueprint";
const WIDGET_EDIT: &str = "Edit Widget Blueprint";
const ANIMATION_SECTION_EDIT: &str = "Edit Animation Section";
pub(super) const MOUTH_CUE_IMPORT: &str = "Import Mouth Cues";
pub(super) struct Snapshot {
    data: Vec<u8>,
    selected: Option<usize>,
    clip: Option<(usize, crate::rig::Section)>,
    clip_group: Option<(usize, Vec<crate::rig::Section>)>,
}
struct EditEntry {
    title: &'static str,
    before: Snapshot,
    after: Snapshot,
}
#[derive(Default)]
pub(super) struct CommandUi {
    edit_query: String,
    shortcut_query: String,
    pub(super) shortcuts_open: bool,
    capture: Option<Action>,
    shortcut_error: Option<String>,
    history_open: bool,
    clipboard: Option<crate::project::Actor>,
    clipboard_marker: String,
    undo: VecDeque<EditEntry>,
    redo: Vec<EditEntry>,
}
fn section_matches(query: &str, actions: &[Action]) -> bool {
    actions
        .iter()
        .any(|a| a.label().to_lowercase().contains(query))
}

impl Editor {
    pub(super) fn history_snapshot(&self) -> Option<Snapshot> {
        self.history_snapshot_with_graph(&self.project.blueprint)
    }

    pub(super) fn history_snapshot_with_graph(
        &self,
        graph: &crate::blueprint::Blueprint,
    ) -> Option<Snapshot> {
        self.history_snapshot_with_documents(graph, &self.project.widget_blueprint)
    }

    pub(super) fn history_snapshot_with_widgets(
        &self,
        widgets: &crate::widget_blueprint::WidgetBlueprint,
    ) -> Option<Snapshot> {
        self.history_snapshot_with_documents(&self.project.blueprint, widgets)
    }

    fn history_snapshot_with_documents(
        &self,
        graph: &crate::blueprint::Blueprint,
        widgets: &crate::widget_blueprint::WidgetBlueprint,
    ) -> Option<Snapshot> {
        let data = serde_json::to_vec(&(
            &self.project.actors,
            &self.project.sequence,
            graph,
            &self.project.outliner_folders,
            widgets,
            &self.project.pose_library,
            &self.project.world.classes,
        ))
        .ok()?;
        (data.len() <= MAX_SNAPSHOT).then_some(Snapshot {
            data,
            selected: self.selected_actor,
            clip: self.selected_animation_section,
            clip_group: self.selected_animation_group.clone(),
        })
    }
    pub(super) fn record_edit(&mut self, title: &'static str, before: Option<Snapshot>) {
        self.record_scene_edit(title, before, false);
    }

    pub(super) fn record_blueprint_edit(&mut self, before: Option<Snapshot>, merge: bool) -> bool {
        self.record_scene_edit(BLUEPRINT_EDIT, before, merge)
    }

    pub(super) fn record_widget_edit(&mut self, before: Option<Snapshot>, merge: bool) -> bool {
        self.record_scene_edit(WIDGET_EDIT, before, merge)
    }

    pub(super) fn record_probe_edit(&mut self, before: Option<Snapshot>, merge: bool) {
        self.record_scene_edit("Edit HDRI",before,merge);
    }

    pub(super) fn record_weather_edit(&mut self, before: Option<Snapshot>, merge: bool) -> bool {
        self.record_scene_edit("Edit Weather", before, merge)
    }

    pub(super) fn record_pose_panel_edit(&mut self, before: Option<Snapshot>, merge: bool) -> bool {
        self.record_scene_edit("Edit Pose and Expressions", before, merge)
    }

    pub(super) fn record_eye_settings_edit(&mut self, before: Option<Snapshot>, merge: bool) -> bool {
        self.record_scene_edit("Edit Eye Settings", before, merge)
    }

    pub(super) fn record_face_bone_edit(&mut self, before: Option<Snapshot>, merge: bool) -> bool {
        self.record_scene_edit("Edit Eye or Jaw Key", before, merge)
    }

    pub(super) fn record_animation_section_edit(&mut self, before: Snapshot, after: Snapshot, merge: bool) -> bool {
        self.record_scene_snapshots(ANIMATION_SECTION_EDIT, before, after, merge)
    }

    pub(super) fn record_pilot_edit(&mut self, before: Option<Snapshot>, merge: bool) -> bool {
        self.record_scene_edit("Pilot Actor", before, merge)
    }

    pub(super) fn record_bulk_edit(&mut self, before: Option<Snapshot>, merge: bool) -> bool {
        self.record_scene_edit("Bulk Edit Properties", before, merge)
    }

    fn record_scene_edit(&mut self, title: &'static str, before: Option<Snapshot>, merge: bool) -> bool {
        let Some((before, after)) = before.zip(self.history_snapshot()) else {
            self.command_ui.undo.clear();
            self.command_ui.redo.clear();
            return false;
        };
        self.record_scene_snapshots(title, before, after, merge)
    }

    fn record_scene_snapshots(&mut self, title: &'static str, before: Snapshot, after: Snapshot, merge: bool) -> bool {
        if before.data == after.data {
            return merge;
        }
        if self
            .command_ui
            .undo
            .back()
            .is_some_and(|e| e.after.data != before.data)
        {
            self.command_ui.undo.clear();
        }
        self.command_ui.redo.clear();
        if merge {
            if let Some(previous) = self.command_ui.undo.back_mut().filter(|e| e.title == title) {
                previous.after = after;
                if previous.before.data == previous.after.data {
                    self.command_ui.undo.pop_back();
                    return false;
                }
                return true;
            }
        }
        self.command_ui.undo.push_back(EditEntry {
            title,
            before,
            after,
        });
        if self.command_ui.undo.len() > MAX_EDITS {
            self.command_ui.undo.pop_front();
        }
        true
    }
    pub(super) fn scene_history(&mut self, redo: bool) {
        let current = self.command_ui.undo.len();
        let target = if redo { current.checked_add(1) } else { current.checked_sub(1) };
        if let Some(target) = target {
            self.jump_scene_history(target);
        }
    }

    // A state number is the count of recorded transactions currently applied.
    // Validate the entire path and decode its endpoint before changing the project
    // or either stack, then restore once without replaying intermediate side effects.
    fn jump_scene_history(&mut self, target: usize) {
        let current = self.command_ui.undo.len();
        let steps = target.abs_diff(current);
        let redo = target > current;
        if steps == 0 || target > current + self.command_ui.redo.len() {
            return;
        }
        let entries: Vec<&EditEntry> = if redo {
            self.command_ui.redo.iter().rev().take(steps).collect()
        } else {
            self.command_ui.undo.iter().rev().take(steps).collect()
        };
        let initial = self.history_snapshot();
        let mut cursor = initial.as_ref();
        let mut restore_scene = false;
        let mut restore_animation = false;
        for item in &entries {
            let (expected, goal) = if redo {
                (&item.before, &item.after)
            } else {
                (&item.after, &item.before)
            };
            if cursor.is_none_or(|snapshot| snapshot.data != expected.data) {
                self.command_ui.undo.clear();
                self.command_ui.redo.clear();
                self.status = (
                    false,
                    "Scene changed outside this history. Nothing was overwritten.".into(),
                );
                return;
            }
            cursor = Some(goal);
            match item.title {
                ANIMATION_SECTION_EDIT | MOUTH_CUE_IMPORT => restore_animation = true,
                BLUEPRINT_EDIT | WIDGET_EDIT => {}
                _ => restore_scene = true,
            }
        }
        let goal = cursor.expect("nonempty transaction path");
        let Ok((actors, sequence, blueprint, folders, widgets, pose_library, classes)) =
            serde_json::from_slice(&goal.data) else {
            self.status = (false, "Could not restore that history state.".into());
            return;
        };
        let title = entries[steps - 1].title;
        let selected = goal.selected;
        let clip = goal.clip;
        let group = goal.clip_group.clone();
        if self.project.blueprint != blueprint {
            self.blueprint_ui.reset_after_history();
        }
        self.project.blueprint = blueprint;
        if self.project.widget_blueprint != widgets { self.widget_ui.reset_after_history(); }
        self.project.widget_blueprint = widgets;
        self.project.pose_library = pose_library;
        self.project.world.classes = classes;
        self.posed_meshes.clear();
        self.physics_preview = Default::default();
        if restore_animation {
            self.transport.playing = false;
        }
        if restore_scene {
            // Scene history can replace/reorder actors; a slot is not a stable identity.
            let previous_actor_count = self.project.actors.len();
            self.project.actors = actors;
            if self.project.actors.len() != previous_actor_count {
                self.clear_details_lock();
            }
            let previous_end = self.project.sequence.last_frame();
            self.project.sequence = sequence;
            self.sync_sequence_end(previous_end);
            self.project.outliner_folders = folders;
            self.selected_actor = None;
            self.selected_asset = None;
            self.pilot_camera = None;
            self.focus_pick_camera = None;
            self.pose_draft = None;
            self.follow_camera_cuts = false;
            self.reveal_outliner = None;
            self.chrome.clear_group_selection();
            if let Some(index) = selected.filter(|&i| i < self.project.actors.len()) {
                self.select_actor(index);
            }
        } else if restore_animation {
            self.project.actors = actors;
        }
        if restore_scene || restore_animation {
            let has_clip = |actor: usize, section: &crate::rig::Section| {
                self.selected_actor == Some(actor)
                    && self.project.actors.get(actor).is_some_and(|a| a.animation_sections.contains(section))
            };
            self.selected_animation_section = clip.filter(|(actor, section)| has_clip(*actor, section));
            self.selected_animation_group = group.filter(|(actor, clips)| {
                clips.len() > 1 && clips.iter().all(|s| has_clip(*actor, s))
            });
        }
        for _ in 0..steps {
            if redo {
                self.command_ui.undo.push_back(self.command_ui.redo.pop().unwrap());
            } else {
                self.command_ui.redo.push(self.command_ui.undo.pop_back().unwrap());
            }
        }
        self.dirty = true;
        self.status = (
            true,
            if steps == 1 {
                format!("{} {title}", if redo { "Redid" } else { "Undid" })
            } else {
                format!("Restored scene history state {target} ({steps} edits {}).",
                    if redo { "redone" } else { "undone" })
            },
        );
    }
    fn active_actor(&self) -> Option<&crate::project::Actor> {
        self.selected_actor
            .filter(|_| self.selected_landscape_proxy().is_none())
            .and_then(|i| self.project.actors.get(i))
    }
    fn can_copy(&self) -> bool {
        self.active_actor().is_some_and(|a| {
            self.project
                .assets
                .get(a.asset)
                .is_some_and(|asset| asset.builtin != Some(crate::project::Builtin::Landscape))
        })
    }
    fn copy_actor(&mut self, ctx: &egui::Context) {
        if !self.can_copy() {
            return;
        }
        let mut actor = self.active_actor().unwrap().clone();
        use crate::project::SceneActor::*;
        if let Some(Camera(ref mut c) | CineCamera(ref mut c)) = actor.scene {
            c.look_at = None;
            c.focus_tracking = None;
        }
        self.status = (
            true,
            format!("Copied {} to the scene clipboard", actor.name),
        );
        self.command_ui.clipboard = Some(actor);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        self.command_ui.clipboard_marker = format!(
            "Rust3D actor clipboard {}-{}",
            std::process::id(),
            now.as_nanos()
        );
        ctx.copy_text(self.command_ui.clipboard_marker.clone());
    }
    fn paste_actor(&mut self) {
        let Some(actor) = self.command_ui.clipboard.clone() else {
            return;
        };
        let before = self.history_snapshot();
        if self.insert_actor_copy(actor) {
            self.record_edit("Paste Actor", before);
        }
    }
    fn command_export_asset(&self) -> Option<usize> {
        self.selected_asset
            .or_else(|| {
                self.active_actor()
                    .filter(|a| a.scene.is_none())
                    .map(|a| a.asset)
            })
            .filter(|&i| {
                self.project
                    .assets
                    .get(i)
                    .is_some_and(|a| !a.mesh.vertices.is_empty())
            })
    }

    fn uses_terrain_history(&self) -> bool {
        self.modes.active == modes::EditorMode::Landscape && !self.blueprint_ui.is_open()
    }

    fn command_enabled(&self, action: Action) -> bool {
        match action {
            Action::ExportModel => self.command_export_asset().is_some(),
            Action::ExportAll => self.project.actors.iter().any(|a| a.scene.is_none() && self.project.assets.get(a.asset).is_some()),
            Action::Copy | Action::Cut | Action::Duplicate => self.can_copy(),
            Action::Delete => self.active_actor().is_some(),
            Action::Paste => self.command_ui.clipboard.is_some(),
            Action::Undo | Action::Redo if self.uses_terrain_history() => {
                self.terrain_history_available(action == Action::Redo)
            }
            Action::Undo => !self.command_ui.undo.is_empty(),
            Action::Redo => !self.command_ui.redo.is_empty(),
            _ => true,
        }
    }

    pub(super) fn run_command(&mut self, ctx: &egui::Context, action: Action) {
        if !self.command_enabled(action) {
            return;
        }
        match action {
            Action::New => self.leave_for(Page::New),
            Action::Open => self.leave_for(Page::Recent),
            Action::Save | Action::SaveAll => {
                self.save();
            }
            Action::Import => self.open_import(true),
            Action::ViewportToolbar => self.toggle_viewport_toolbar(),
            Action::NativeFullscreen => self.toggle_native_fullscreen(ctx),
            Action::LevelNew | Action::LevelOpen | Action::AssetOpen | Action::SaveAs
            | Action::ChooseSave | Action::ExportAll | Action::ExportUsd | Action::ZipProject | Action::ProjectDirectory => self.file_command(action),
            Action::ExportModel => {
                if let Some(i) = self.command_export_asset() {
                    self.open_model_export(i);
                }
            }
            Action::Undo | Action::Redo => {
                if self.uses_terrain_history() {
                    self.terrain_history(action == Action::Redo);
                } else {
                    self.scene_history(action == Action::Redo);
                }
            }
            Action::History => self.command_ui.history_open = true,
            Action::Cut => {
                self.copy_actor(ctx);
                self.remove_selected_as("Cut Actor");
            }
            Action::Copy => self.copy_actor(ctx),
            Action::Paste => self.paste_actor(),
            Action::Duplicate => self.duplicate_selected(),
            Action::Delete => self.remove_selected(),
            Action::Preferences => self.open_preferences(),
            Action::Shortcuts => self.command_ui.shortcuts_open = true,
            Action::ProjectSettings => self.open_project_settings(),
            Action::Drawer => self.toggle_drawer(),
            Action::Frame => {
                if !ctx.input(|i| i.pointer.secondary_down()) {
                    self.frame_selection_in_free_view();
                }
            }
            a @ (Action::SeqToggle | Action::SeqPlay | Action::SeqPause | Action::SeqStart | Action::SeqEnd | Action::SeqPrev | Action::SeqNext | Action::SeqJumpBack | Action::SeqJumpForward | Action::SeqShuttleBack | Action::SeqShuttleForward | Action::SeqPrevEdit | Action::SeqNextEdit | Action::SeqKey | Action::SeqInsertKey | Action::SeqEnterKey | Action::SeqSplit | Action::SeqTrimLeft | Action::SeqTrimRight | Action::SeqSearch) => self.run_sequence_shortcut(a),
            Action::GameView => self.game_view = !self.game_view,
            Action::Immersive => {
                self.chrome.immersive = !self.chrome.immersive;
                self.drawer_open = false;
            }
        }
    }

    pub(super) fn shortcut_display(&self, a: Action) -> String {
        self.binding(a).map_or_else(String::new, |b| b.label())
    }

    fn binding(&self, a: Action) -> Option<Binding> {
        self.settings
            .shortcuts
            .get(&a)
            .cloned()
            .or_else(|| a.default_key())
    }

    pub(super) fn sequencer_command_shortcuts(&mut self, ui: &egui::Ui) {
        let ctx = ui.ctx();
        let editing_text = ctx.memory(|m| m.focused())
            .is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some());
        if self.class_panel.is_some() || self.mission_setup.is_some() || self.command_ui.shortcuts_open || self.blueprint_ui.is_open() || self.widget_ui.open
            || self.movie.is_open() || self.show_import || self.exit_prompt
            || self.project_prompt.is_some() || self.model_export.is_some() || self.file_ui.modal_open()
            || self.project_settings.open || self.preferences.is_some()
            || editing_text || ctx.memory(|m| m.any_popup_open())
            || !ui.rect_contains_pointer(ui.max_rect())
            || ctx.input(|i| i.pointer.secondary_down())
        {
            return;
        }
        for action in Action::ALL.into_iter().filter(|a| a.sequencer()) {
            let Some(binding) = self.binding(action) else { continue; };
            let Some(key) = egui::Key::from_name(&binding.key) else { continue; };
            if ctx.input_mut(|i| {
                let mut hit = false;
                i.events.retain(|event| {
                    let matches = matches!(event, egui::Event::Key {
                        key: pressed, pressed: true, repeat, modifiers, ..
                    } if *pressed == key && modifiers.matches_exact(binding.pattern())
                        && (!*repeat || matches!(action, Action::SeqPrev | Action::SeqNext | Action::SeqJumpBack | Action::SeqJumpForward)));
                    hit |= matches;
                    !matches
                });
                hit
            }) {
                self.run_sequence_shortcut(action);
            }
        }
    }

    pub(super) fn viewport_insert_key_shortcut(&mut self, ctx: &egui::Context) {
        if !self.show_sequencer || self.selected_actor.is_none() || self.drawer_open
            || self.command_ui.shortcuts_open || ctx.memory(|m| m.any_popup_open())
            || ctx.input(|i| i.pointer.primary_down() || i.pointer.secondary_down())
            || ctx.memory(|m| m.focused())
                .is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some())
        {
            return;
        }
        let Some(binding) = self.binding(Action::SeqInsertKey) else { return; };
        let Some(key) = egui::Key::from_name(&binding.key) else { return; };
        if ctx.input_mut(|i| {
            let mut hit = false;
            i.events.retain(|event| {
                let matches = matches!(event, egui::Event::Key {
                    key: pressed, pressed: true, repeat: false, modifiers, ..
                } if *pressed == key && modifiers.matches_exact(binding.pattern()));
                hit |= matches;
                !matches
            });
            hit
        }) {
            self.run_sequence_shortcut(Action::SeqInsertKey);
        }
    }

    pub(super) fn command_shortcuts(&mut self, ctx: &egui::Context) {
        if self.command_ui.shortcuts_open {
            return;
        }
        let graph_open = self.blueprint_ui.is_open() || self.widget_ui.open;
        let mut bindings: Vec<_> = Action::ALL
            .into_iter()
            .filter(|a| !a.sequencer() && (!graph_open || matches!(a, Action::Undo | Action::Redo)))
            .filter_map(|action| {
                self.binding(action).and_then(|bind| {
                    egui::Key::from_name(&bind.key).map(|key| (action, bind.pattern(), key))
                })
            })
            .collect();
        if !self.settings.shortcuts.contains_key(&Action::Redo) {
            bindings.push((
                Action::Redo,
                egui::Modifiers::COMMAND.plus(egui::Modifiers::SHIFT),
                egui::Key::Z,
            ));
        }
        let marker = self.command_ui.clipboard_marker.clone();
        let standard = |a| !graph_open && !self.settings.shortcuts.contains_key(&a);
        let mut actions = Vec::new();
        ctx.input_mut(|i| {
            i.events.retain(|event| {
                // egui-winit consumes the native Ctrl+X/C/V keypress before it
                // reaches the app. Respect text field focus at the caller.
                let clipboard_action = match event {
                    egui::Event::Copy if standard(Action::Copy) => Some(Action::Copy),
                    egui::Event::Cut if standard(Action::Cut) => Some(Action::Cut),
                    egui::Event::Paste(text)
                        if standard(Action::Paste) && !marker.is_empty() && *text == marker =>
                    {
                        Some(Action::Paste)
                    }
                    _ => None,
                };
                if let Some(action) = clipboard_action {
                    actions.push(action);
                    return false;
                }
                let egui::Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } = event
                else {
                    return true;
                };
                let Some((action, _, _)) = bindings
                    .iter()
                    .find(|(_, pattern, k)| k == key && modifiers.matches_exact(*pattern))
                else {
                    return true;
                };
                actions.push(*action);
                false
            })
        });
        for action in actions {
            self.run_command(ctx, action);
        }
    }

    pub(super) fn menu_action(&mut self, ui: &mut egui::Ui, action: Action) {
        let mut title = action.label().to_owned();
        if !self.uses_terrain_history() {
            let previous = match action {
                Action::Undo => self.command_ui.undo.back(),
                Action::Redo => self.command_ui.redo.last(),
                _ => None,
            };
            if let Some(e) = previous {
                title.push(' ');
                title.push_str(e.title);
            }
        }
        let icon = match action {
            Action::LevelNew | Action::New => Some(Icon::Add),
            Action::LevelOpen | Action::Open | Action::ProjectDirectory => Some(Icon::Folder),
            Action::AssetOpen => Some(Icon::Mesh),
            Action::Save | Action::SaveAs | Action::SaveAll | Action::ChooseSave => Some(Icon::Save),
            Action::Import | Action::ExportAll | Action::ExportModel | Action::ExportUsd => Some(Icon::Import),
            Action::ZipProject => Some(Icon::Scene),
            _ => None,
        };
        let mut button = egui::Button::new(if icon.is_some() { format!("     {title}") } else { title });
        if let Some(binding) = self.binding(action) {
            button = button.shortcut_text(binding.label());
        }
        let enabled = self.command_enabled(action);
        let response = ui.add_enabled(enabled, button);
        if let Some(icon) = icon {
            let icon_rect = Rect::from_center_size(
                Pos2::new(response.rect.left() + 10., response.rect.center().y),
                Vec2::splat(13.),
            );
            paint_glyph(ui.painter(), icon_rect, icon, if enabled { DIM } else { LINE });
        }
        #[cfg(test)]
        ui.ctx().data_mut(|d| {
            d.insert_temp(egui::Id::new(("command-menu", action as u8)), response.rect)
        });
        if response.clicked() {
            ui.close_menu();
            self.run_command(ui.ctx(), action);
        }
    }

    pub(super) fn file_edit_menus(&mut self, ui: &mut egui::Ui) {
        let file = ui.menu_button("File", |ui| self.render_file_menu(ui));
        let edit = ui.menu_button("Edit", |ui| {
            ui.set_min_width(300.);
            ui.add(
                egui::TextEdit::singleline(&mut self.command_ui.edit_query)
                    .hint_text("Start typing to search")
                    .desired_width(290.),
            );
            let q = self.command_ui.edit_query.trim().to_lowercase();
            for (section, actions) in [
                (
                    "HISTORY",
                    &[Action::Undo, Action::Redo, Action::History][..],
                ),
                (
                    "EDIT",
                    &[
                        Action::Cut,
                        Action::Copy,
                        Action::Paste,
                        Action::Duplicate,
                        Action::Delete,
                    ],
                ),
                (
                    "CONFIGURATION",
                    &[
                        Action::Preferences,
                        Action::Shortcuts,
                        Action::ProjectSettings,
                    ],
                ),
            ] {
                if !section_matches(&q, actions) {
                    continue;
                }
                menu_section(ui, section);
                for &action in actions {
                    if action.label().to_lowercase().contains(&q) {
                        self.menu_action(ui, action);
                    }
                }
            }
        });
        #[cfg(test)]
        ui.ctx().data_mut(|d| {
            d.insert_temp(egui::Id::new("file-command-menu"), file.response.rect);
            d.insert_temp(egui::Id::new("edit-command-menu"), edit.response.rect);
        });
        #[cfg(not(test))]
        let _ = (file, edit);
    }

    fn save_shortcuts(&mut self, bindings: BTreeMap<Action, Binding>) {
        let mut draft = self.settings.clone();
        draft.shortcuts = bindings;
        match draft.save(&self.project.root.join("editor-preferences.json")) {
            Ok(()) => {
                self.settings = draft;
                self.command_ui.shortcut_error = None;
            }
            Err(err) => self.command_ui.shortcut_error = Some(format!("{err:#}")),
        }
    }

    pub(super) fn command_windows(&mut self, ctx: &egui::Context) {
        if self.command_ui.shortcuts_open {
            if let Some(action) = self.command_ui.capture {
                let mut chosen = None;
                ctx.input_mut(|i| {
                    i.events.retain(|e| {
                        if let egui::Event::Key {
                            key,
                            pressed: true,
                            repeat: false,
                            modifiers,
                            ..
                        } = e
                        {
                            if chosen.is_none() {
                                chosen = Some((*key, *modifiers));
                            }
                            return false;
                        }
                        true
                    })
                });
                if let Some((key, modifiers)) = chosen {
                    self.command_ui.capture = None;
                    if key != egui::Key::Escape {
                        let mut draft = self.settings.shortcuts.clone();
                        let binding = Binding::new(
                            key,
                            modifiers.command || modifiers.ctrl,
                            modifiers.alt,
                            modifiers.shift,
                        );
                        if Some(binding.clone()) == action.default_key() {
                            draft.remove(&action);
                        } else {
                            draft.insert(action, binding);
                        }
                        if valid_bindings(&draft) {
                            self.save_shortcuts(draft);
                        } else {
                            self.command_ui.shortcut_error=Some("Reserved or already assigned. Try Ctrl + a letter, optionally with Shift/Alt, or an unused F2–F12.".into());
                        }
                    }
                }
            }
            let mut open = true;
            egui::Window::new("Keyboard Shortcuts").id(egui::Id::new("command-shortcuts")).open(&mut open)
                .default_width(475.).show(ctx,|ui|{
                ui.add(egui::TextEdit::singleline(&mut self.command_ui.shortcut_query).hint_text("Search shortcuts"));
                let q=self.command_ui.shortcut_query.to_lowercase();
                if let Some(a)=self.command_ui.capture{ui.strong(format!("Press a shortcut for {} (Esc cancels)",a.label()));}
                if let Some(err)=&self.command_ui.shortcut_error{ui.colored_label(ERROR,err);}
                if ui.button("Restore All Defaults").clicked(){self.command_ui.capture=None; self.save_shortcuts(BTreeMap::new());}
                egui::ScrollArea::vertical().max_height(380.).show(ui,|ui|{
                    egui::Grid::new("command-shortcuts-grid").num_columns(3).striped(true).show(ui,|ui|{
                        for a in Action::ALL {
                            let label = a.qualified_label();
                            let key=self.binding(a).map_or_else(||"Unassigned".into(),|b|b.label());
                            if !label.to_lowercase().contains(&q) && !key.to_lowercase().contains(&q){continue;}
                            ui.label(label);
                            let edit=ui.button(key);
                            #[cfg(test)]
                            ui.ctx().data_mut(|d|d.insert_temp(egui::Id::new(("command-bind",a as u8)),edit.rect));
                            if edit.clicked(){self.command_ui.capture=Some(a);self.command_ui.shortcut_error=None;}
                            if ui.add_enabled(self.settings.shortcuts.contains_key(&a),egui::Button::new("Reset")).clicked(){
                                let mut draft=self.settings.shortcuts.clone();draft.remove(&a);self.save_shortcuts(draft);
                            }
                            ui.end_row();
                        }
                    });
                });
                ui.small("Bindings are saved per project. Sequencer bindings apply when your pointer is over its panel. Tool-specific gestures such as fly movement remain fixed.");
            });
            self.command_ui.shortcuts_open = open;
            if !open {
                self.command_ui.capture = None;
            }
        }
        if self.command_ui.history_open {
            let mut open = true;
            egui::Window::new("Undo History")
                .id(egui::Id::new("actor-edit-history"))
                .open(&mut open)
                .default_width(320.)
                .show(ctx, |ui| {
                    ui.weak("Scene edits recorded this session. Landscape has its own history.");
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                !self.command_ui.undo.is_empty(),
                                egui::Button::new("Undo Scene Edit"),
                            )
                            .clicked()
                        {
                            self.scene_history(false);
                        }
                        if ui
                            .add_enabled(
                                !self.command_ui.redo.is_empty(),
                                egui::Button::new("Redo Scene Edit"),
                            )
                            .clicked()
                        {
                            self.scene_history(true);
                        }
                    });
                    let current = self.command_ui.undo.len();
                    let total = current + self.command_ui.redo.len();
                    if total == 0 {
                        ui.weak("No recorded scene edits.");
                        return;
                    }
                    ui.small("Select a state to restore it. New edits discard later states.");
                    let mut jump = None;
                    egui::ScrollArea::vertical()
                        .max_height(250.)
                        .show(ui, |ui| {
                            let titles = self.command_ui.undo.iter()
                                .chain(self.command_ui.redo.iter().rev())
                                .map(|edit| edit.title)
                                .collect::<Vec<_>>();
                            for index in (0..=total).rev() {
                                let title = if index == 0 {
                                    "Before earliest recorded edit"
                                } else {
                                    titles[index - 1]
                                };
                                let state = match index.cmp(&current) {
                                    std::cmp::Ordering::Less => "",
                                    std::cmp::Ordering::Equal => " (Current)",
                                    std::cmp::Ordering::Greater => " (Later)",
                                };
                                let row = ui.selectable_label(index == current, format!("{index}. {title}{state}"));
                                #[cfg(test)]
                                ctx.data_mut(|d| d.insert_temp(egui::Id::new(("scene-history-state", index)), row.rect));
                                if row.clicked() && index != current {
                                    jump = Some(index);
                                }
                            }
                        });
                    if let Some(target) = jump {
                        self.jump_scene_history(target);
                    }
                });
            self.command_ui.history_open = open;
        }
    }
}

#[test]
fn shortcut_conflicts_rejected_and_binding_persists() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("prefs.json");
    let mut prefs = EditorSettings::default();
    prefs
        .shortcuts
        .insert(Action::Save, Action::Copy.default_key().unwrap());
    assert!(prefs.save(&path).is_err());
    let chord = Binding::new(egui::Key::J, true, true, false);
    prefs.shortcuts.insert(Action::Save, chord.clone());
    prefs.save(&path)?;
    assert_eq!(EditorSettings::load(&path)?.shortcuts[&Action::Save], chord);
    Ok(())
}

#[test]
#[ignore = "native GPU verifies panel context and window shortcuts"]
fn sequencer_shortcuts_scrub_key_and_respect_context() -> anyhow::Result<()> {
    let gpu = tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let project = Project::open(dir.path())?;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    let actor = app.project.place_scene_actor(crate::project::SceneActorKind::Empty, Vec3::ZERO)?;
    app.select_actor(actor);
    app.toggle_sequencer();
    let ctx = egui::Context::default();
    theme(&ctx);
    let draw = |app: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1360., 850.))),
            events,
            ..Default::default()
        }, |ctx| app.draw(ctx));
    };
    for _ in 0..3 { draw(&mut app, vec![]); }
    let ruler = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("test-seq-ruler"))).unwrap().center();
    let key = |app: &mut Editor, pointer, key, mods| {
        draw(app, vec![egui::Event::PointerMoved(pointer), egui::Event::Key {
            key, physical_key: None, pressed: true, repeat: false, modifiers: mods,
        }]);
        draw(app, vec![egui::Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: mods }]);
    };
    use egui::{Key::*, Modifiers as M};
    let viewport = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("test-viewport-rect"))).unwrap().center();
    let original_grid = app.settings.show_grid;
    key(&mut app, viewport, G, M::NONE);
    assert!(app.game_view && !app.gpu.show_grid);
    key(&mut app, viewport, G, M::NONE);
    assert!(!app.game_view);
    assert_eq!(app.settings.show_grid, original_grid);
    key(&mut app, viewport, F11, M::NONE);
    assert!(app.chrome.immersive && !app.gpu.show_grid);
    key(&mut app, viewport, F11, M::NONE);
    assert!(!app.chrome.immersive);
    key(&mut app, viewport, I, M::NONE);
    assert!(app.project.sequence.tracks[&actor].contains_key(&0), "I should create the first track from the viewport");
    key(&mut app, ruler, ArrowRight, M::NONE);
    assert_eq!(app.transport.frame(), 1);
    key(&mut app, ruler, ArrowRight, M::SHIFT);
    assert_eq!(app.transport.frame(), 11);
    key(&mut app, ruler, S, M::NONE);
    assert!(app.project.sequence.tracks[&actor].contains_key(&11));
    key(&mut app, ruler, ArrowUp, M::NONE);
    assert_eq!(app.transport.frame(), 0);
    key(&mut app, ruler, Period, M::NONE);
    assert_eq!(app.transport.frame(), 11);
    key(&mut app, ruler, ArrowUp, M::COMMAND);
    assert_eq!(app.transport.frame(), crate::sequence::DEFAULT_LAST_FRAME);
    key(&mut app, Pos2::new(450., 310.), ArrowLeft, M::NONE);
    assert_eq!(app.transport.frame(), crate::sequence::DEFAULT_LAST_FRAME);
    let custom = Binding::new(F7, false, false, false);
    assert!(valid_bindings(&BTreeMap::from([(Action::SeqPrev, custom.clone())])));
    app.settings.shortcuts.insert(Action::SeqPrev, custom);
    key(&mut app, ruler, ArrowLeft, M::NONE);
    assert_eq!(app.transport.frame(), crate::sequence::DEFAULT_LAST_FRAME);
    key(&mut app, ruler, F7, M::NONE);
    assert_eq!(app.transport.frame(), crate::sequence::DEFAULT_LAST_FRAME - 1);
    key(&mut app, ruler, F, M::COMMAND);
    let input = ctx.data(|d| d.get_temp::<egui::Id>(egui::Id::new("test-seq-search-id"))).unwrap();
    assert!(ctx.memory(|m| m.has_focus(input)));
    let matched = || ctx.data(|d| d.get_temp::<bool>(egui::Id::new("test-track-search-matched"))).unwrap();
    draw(&mut app, vec![egui::Event::Text("not found".into())]);
    assert!(!matched());
    app.track_search = "transform".into();
    draw(&mut app, vec![]);
    assert!(matched());
    Ok(())
}

#[test]
#[ignore = "native GPU verifies window/menu and shortcuts"]
fn edit_menu_clipboard_history_and_rebound_save_share_dispatch() -> anyhow::Result<()> {
    let state = tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let project = Project::create(dir.path(), "Command Studio")?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let mut editor = Editor::from_project(Viewport::new(&state), project)?;
    let actor = editor
        .project
        .place_scene_actor(crate::project::SceneActorKind::Empty, Vec3::new(2., 3., 4.))?;
    editor.select_actor(actor);
    let draw = |editor: &mut Editor, events| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1400., 820.))),
                events,
                ..Default::default()
            },
            |ctx| editor.draw(ctx),
        );
    };
    let click = |editor: &mut Editor, id: egui::Id| {
        let p = ctx
            .data(|d| d.get_temp::<Rect>(id))
            .expect("menu item")
            .center();
        for pressed in [true, false] {
            draw(
                editor,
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
    };
    let key = |editor: &mut Editor, key, modifiers| {
        draw(
            editor,
            [true, false]
                .into_iter()
                .map(|pressed| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                })
                .collect(),
        );
    };
    draw(&mut editor, vec![]);
    draw(&mut editor, vec![]);
    click(&mut editor, egui::Id::new("edit-command-menu"));
    draw(&mut editor, vec![]);
    click(
        &mut editor,
        egui::Id::new(("command-menu", Action::Copy as u8)),
    );
    assert!(editor.command_ui.clipboard.is_some());
    let c = egui::Modifiers::COMMAND;
    draw(
        &mut editor,
        vec![egui::Event::Paste("ordinary text".into())],
    );
    assert_eq!(editor.project.actors.len(), 1);
    let marker = editor.command_ui.clipboard_marker.clone();
    draw(&mut editor, vec![egui::Event::Paste(marker)]);
    assert_eq!(editor.project.actors.len(), 2);
    assert_eq!(editor.project.actors[1].position, Vec3::new(2., 3., 4.));
    key(&mut editor, egui::Key::Z, c);
    assert_eq!(editor.project.actors.len(), 1);
    key(&mut editor, egui::Key::Z, c.plus(egui::Modifiers::SHIFT));
    assert_eq!(editor.project.actors.len(), 2);
    draw(&mut editor, vec![egui::Event::Cut]);
    assert_eq!(editor.project.actors.len(), 1);
    key(&mut editor, egui::Key::Z, c);
    assert_eq!(editor.project.actors.len(), 2);
    key(&mut editor, egui::Key::K, c.plus(egui::Modifiers::ALT));
    assert!(editor.command_ui.shortcuts_open);
    draw(&mut editor, vec![]);
    click(
        &mut editor,
        egui::Id::new(("command-bind", Action::Save as u8)),
    );
    assert_eq!(editor.command_ui.capture, Some(Action::Save));
    key(&mut editor, egui::Key::J, c.plus(egui::Modifiers::ALT));
    assert_eq!(
        editor.settings.shortcuts.get(&Action::Save),
        Some(&Binding::new(egui::Key::J, true, true, false))
    );
    editor.command_ui.shortcuts_open = false;
    key(&mut editor, egui::Key::S, c);
    assert!(editor.dirty);
    key(&mut editor, egui::Key::J, c.plus(egui::Modifiers::ALT));
    assert!(!editor.dirty);
    assert_eq!(Project::open(&editor.project.root)?.actors.len(), 2);
    Ok(())
}

#[test]
#[ignore = "native GPU verifies the interactive history window"]
fn history_panel_jumps_across_multiple_transactions() -> anyhow::Result<()> {
    let state = tests::offscreen_gpu()?;
    let dir = tempfile::tempdir()?;
    let project = Project::create(dir.path(), "History Studio")?;
    let ctx = egui::Context::default();
    theme(&ctx);
    let mut editor = Editor::from_project(Viewport::new(&state), project)?;
    for x in [1., 2., 3.] {
        let before = editor.history_snapshot();
        editor.project.place_scene_actor(crate::project::SceneActorKind::Empty, Vec3::new(x, 0., 0.))?;
        editor.record_edit("Place Actor", before);
    }
    editor.command_ui.history_open = true;
    let draw = |editor: &mut Editor, events| {
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1400., 820.))),
            events,
            ..Default::default()
        }, |ctx| editor.draw(ctx));
    };
    let click = |editor: &mut Editor, index| {
        let pos = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new(("scene-history-state", index))))
            .expect("history row").center();
        for pressed in [true, false] {
            draw(editor, vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
    };
    draw(&mut editor, vec![]);
    draw(&mut editor, vec![]);
    click(&mut editor, 0_usize);
    assert!(editor.project.actors.is_empty());
    assert_eq!(editor.command_ui.redo.len(), 3);
    click(&mut editor, 3_usize);
    assert_eq!(editor.project.actors.len(), 3);
    assert!(editor.command_ui.redo.is_empty());
    editor.scene_history(false);
    assert_eq!(editor.project.actors.len(), 2);
    editor.project.actors[0].position.x = 99.;
    editor.jump_scene_history(0);
    assert_eq!(editor.project.actors.len(), 2);
    assert_eq!(editor.project.actors[0].position.x, 99.);
    assert!(editor.command_ui.undo.is_empty() && editor.command_ui.redo.is_empty());
    Ok(())
}


#[test]
#[ignore = "native wgpu checks equivalent saved data after editor undo, redo and reopen"]
fn reopened_sequence_matches_manifest_and_asset_bytes_after_undo_redo() -> anyhow::Result<()> {
    use crate::project::{Project, SceneActorKind};
    use crate::sequence::Pose;
    use crate::viewport::Viewport;
    use glam::Vec3;
    use std::{fs, path::PathBuf};

    let gpu = crate::editor::tests::offscreen_gpu()?;
    let temp = tempfile::tempdir()?;
    let mut project = Project::create(temp.path(), "Sequence round trip")?;
    let asset = project.import(&PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/import/two-joint-arm.glb"))?;
    let actor = project.place(asset)?;
    let camera = project.place_scene_actor(SceneActorKind::CineCamera, Vec3::new(0., 0., 4.))?;
    project.sequence.set_cut(0, camera, &project.actors)?;
    let leaf = project.assets[asset].file.clone();
    let owned = project.root.join("Content").join(leaf);
    let initial_asset = fs::read(&owned)?;
    let mut app = Editor::from_project(Viewport::new(&gpu), project)?;
    let before = app.history_snapshot();
    let mut pose = Pose::capture(&app.project.actors[actor]);
    app.project.sequence.key(actor, 5, pose)?;
    pose.position.x += 0.5;
    app.project.sequence.key(actor, 12, pose)?;
    app.project.actors[camera].lens_keys.post_bloom.insert(12, 0.65);
    app.project.actors[actor].animation_sections.push(crate::rig::Section {
        playback: crate::rig::Playback::new(0), end: 18,
    });
    app.record_edit("Author timeline test", before);
    assert!(app.save());
    let path = app.project.root.join(Project::MANIFEST);
    let wanted = fs::read(&path)?;
    let ctx = egui::Context::default();
    app.run_command(&ctx, Action::Undo);
    assert!(!app.project.sequence.tracks.contains_key(&actor));
    assert!(app.save());
    assert_ne!(fs::read(&path)?, wanted);
    app.run_command(&ctx, Action::Redo);
    assert!(app.save());
    assert_eq!(fs::read(&path)?, wanted);
    let root = app.project.root.clone();
    drop(app);
    let reopened = Project::open_existing(&root)?;
    assert_eq!(reopened.sequence.sample(actor, 12), Some(pose));
    reopened.save()?;
    assert_eq!(fs::read(path)?, wanted);
    assert_eq!(fs::read(owned)?, initial_asset);
    Ok(())
}
