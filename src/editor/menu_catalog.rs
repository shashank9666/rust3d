use super::{commands::Action, *};
use anyhow::{ensure, Context as _, Result};

pub(super) fn search(ui: &mut egui::Ui, name: &str) -> String {
    let id = ui.make_persistent_id(name);
    let mut query = ui
        .data(|data| data.get_temp::<String>(id))
        .unwrap_or_default();
    ui.set_min_width(285.);
    ui.add(
        egui::TextEdit::singleline(&mut query)
            .id(id.with("input"))
            .hint_text("Start typing to search")
            .desired_width(270.),
    );
    let normalized = query.trim().to_lowercase();
    ui.data_mut(|data| data.insert_temp(id, query));
    normalized
}

pub(super) fn matches(query: &str, section: &str, label: &str) -> bool {
    section.to_lowercase().contains(query) || label.to_lowercase().contains(query)
}

pub(super) fn reference(ui: &mut egui::Ui, q: &str, section: &str, rows: &[&str]) {
    if rows.iter().any(|row| matches(q, section, row)) {
        menu_section(ui, section);
        for row in rows.iter().filter(|row| matches(q, section, row)) {
            ui.add_enabled(false, egui::Button::new(*row))
                .on_disabled_hover_text("This build operation is not available in Rust3D.");
        }
    }
}

pub(super) fn validate_geometry(project: &Project) -> Result<(usize, usize)> {
    let mut checked = std::collections::HashSet::new();
    let mut instances = 0;
    let mut triangles = 0;
    for actor in project
        .actors
        .iter()
        .filter(|a| a.visible && a.scene.is_none())
    {
        let asset = project
            .assets
            .get(actor.asset)
            .with_context(|| format!("{} has a missing mesh", actor.name))?;
        let vertices = &asset.mesh.vertices;
        if checked.insert(actor.asset) {
            ensure!(
                !vertices.is_empty() && vertices.len() % 3 == 0,
                "{} does not contain complete triangles",
                asset.name
            );
            ensure!(
                vertices
                    .iter()
                    .all(|v| v.position.iter().all(|x| x.is_finite())),
                "{} contains non-finite positions",
                asset.name
            );
        }
        instances += 1;
        triangles += vertices.len() / 3;
    }
    Ok((instances, triangles))
}

impl Editor {
    fn selected_actor_mesh_asset(&self) -> Option<usize> {
        if self.selected_landscape_proxy().is_some() {
            return None;
        }
        let actor = self.project.actors.get(self.selected_actor?)?;
        (actor.scene.is_none() && self.project.assets.get(actor.asset).is_some())
            .then_some(actor.asset)
    }

    fn browse_actor_asset(&mut self, index: usize) {
        use crate::project::Builtin;
        let path = match self.project.assets[index].builtin {
            Some(Builtin::Landscape) => ContentPath::Landscape,
            Some(_) => ContentPath::Root,
            None => ContentPath::Model(index, ContentKind::Meshes),
        };
        self.navigate_content(path);
        self.selected_asset = Some(index);
        self.show_content = true;
        self.drawer_open = false;
    }

    pub(super) fn actor_menu(&mut self, ui: &mut egui::Ui) {
        let menu = ui.menu_button("Actor", |ui| {
            let q = search(ui, "actor-search");
            let asset = self.selected_actor_mesh_asset();
            let section = "ASSET OPTIONS";
            let browse = "Browse to Asset";
            let edit = "Edit Selected Mesh";
            if matches(&q, section, browse) || matches(&q, section, edit) {
                menu_section(ui, section);
                if matches(&q, section, browse) {
                    let response = ui.add_enabled(asset.is_some(), egui::Button::new(browse));
                    #[cfg(test)]
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(egui::Id::new("test-actor-browse"), response.rect)
                    });
                    if response.clicked() {
                        if let Some(index) = asset {
                            self.browse_actor_asset(index);
                        }
                        ui.close_menu();
                    }
                }
                if matches(&q, section, edit)
                    && ui
                        .add_enabled(
                            asset.is_some_and(|i| self.project.assets[i].builtin.is_none()),
                            egui::Button::new(edit),
                        )
                        .clicked()
                {
                    if let Some(index) = asset {
                        self.open_mesh_editor(index);
                    }
                    ui.close_menu();
                }
            }
            if matches(&q, "VIEW OPTIONS", Action::Frame.label()) {
                menu_section(ui, "VIEW OPTIONS");
                ui.add_enabled_ui(self.selected_actor.is_some(), |ui| {
                    self.menu_action(ui, Action::Frame)
                });
            }
            if [Action::Duplicate, Action::Delete]
                .iter()
                .any(|a| matches(&q, "ACTOR OPTIONS", a.label()))
            {
                menu_section(ui, "ACTOR OPTIONS");
                for action in [Action::Duplicate, Action::Delete] {
                    if matches(&q, "ACTOR OPTIONS", action.label()) {
                        self.menu_action(ui, action);
                    }
                }
            }
        });
        #[cfg(test)]
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new("test-actor-menu"), menu.response.rect));
        #[cfg(not(test))]
        let _ = menu;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_search_matches_section_and_operation() {
        assert!(matches("geometry", "GEOMETRY", "Validate Scene Geometry"));
        assert!(matches("shadow", "LIGHTING", "Bake Directional Shadows"));
        assert!(!matches("volumes", "LIGHTING", "Bake Directional Shadows"));
    }

    #[test]
    fn geometry_validation_counts_plain_meshes_and_rejects_bad_data() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut project =
            Project::create_with_starter(dir.path(), "Geometry", crate::project::Starter::Outdoor)?;
        let (instances, triangles) = validate_geometry(&project)?;
        assert!(instances >= 1 && triangles > 0);
        let terrain = project.terrain_actor().context("missing landscape")?;
        let index = project.actors[terrain].asset;
        project.assets[index].mesh.vertices[0].position[0] = f32::NAN;
        assert!(validate_geometry(&project)
            .unwrap_err()
            .to_string()
            .contains("non-finite"));
        project.actors[terrain].visible = false;
        assert_eq!(validate_geometry(&project)?.0, instances - 1);
        project.actors[terrain].visible = true;
        project.actors[terrain].asset = usize::MAX;
        assert!(validate_geometry(&project)
            .unwrap_err()
            .to_string()
            .contains("missing mesh"));
        Ok(())
    }
}
