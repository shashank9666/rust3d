//! Reusable level-local mesh/character classes. Class identity is a name,
//! asset identity is the managed Content file, never a transient actor index.
use crate::{
    mesh::Material,
    project::{Actor, Asset, Project},
    rig::Playback,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const CYCLES: [&str; 3] = ["Idle", "Walk", "Run"];
pub type Look = BTreeMap<usize, Surface>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Surface {
    pub slot: String,
    pub color: [f32; 3],
    pub roughness: f32,
    pub metallic: f32,
}
impl Surface {
    pub fn from_material(m: &Material) -> Self {
        Self {
            slot: m.name.clone(),
            color: [m.base_color[0], m.base_color[1], m.base_color[2]],
            roughness: m.roughness,
            metallic: m.metallic,
        }
    }
    pub fn apply(&self, m: &mut Material) {
        m.base_color[..3].copy_from_slice(&self.color);
        m.roughness = self.roughness;
        m.metallic = self.metallic;
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cycle {
    pub clip: usize,
    pub name: String,
    pub speed: f32,
    pub in_place: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    pub file: String,
    pub cycles: [Option<Cycle>; 3],
    pub default_cycle: usize,
    pub materials: Look,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Binding {
    pub class: String,
    pub cycle: Option<usize>,
    pub rate: Option<f32>,
    pub phase: u32,
    pub materials: Look,
}

fn check_slots(look: &Look, asset: &Asset) -> Result<()> {
    ensure!(
        look.len() <= 32,
        "At most 32 slot overrides per class or instance"
    );
    for (&i, v) in look {
        ensure!(
            asset
                .mesh
                .materials
                .get(i)
                .is_some_and(|m| m.name == v.slot),
            "Material slot {} changed or missing",
            i + 1
        );
        ensure!(
            v.color
                .into_iter()
                .chain([v.roughness, v.metallic])
                .all(|x| (0. ..=1.).contains(&x)),
            "Invalid PBR factors in slot {}",
            i + 1
        );
    }
    Ok(())
}

impl Definition {
    pub fn from_actor(asset: &Asset, actor: Option<&Actor>) -> Self {
        let playback = actor.and_then(|a| a.playback);
        let mut cycles = [None, None, None];
        if let Some(rig) = &asset.mesh.rig {
            if let Some((i, clip)) = rig
                .clips
                .iter()
                .enumerate()
                .find(|(i, _)| Some(*i) == playback.map(|p| p.clip))
                .or_else(|| rig.clips.iter().enumerate().next())
            {
                cycles[0] = Some(Cycle {
                    clip: i,
                    name: clip.name.clone(),
                    speed: playback.map_or(1., |p| p.speed),
                    in_place: playback.is_none_or(|p| p.hips_in_place),
                });
            }
        }
        Self {
            file: asset.file.clone(),
            cycles,
            default_cycle: 0,
            materials: Look::new(),
        }
    }
    pub fn validate(&self, asset: &Asset) -> Result<()> {
        ensure!(
            asset.builtin.is_none()
                && !asset.animation_only()
                && self.file == asset.file
                && !self.file.is_empty(),
            "Choose a placed imported mesh or character"
        );
        ensure!(self.default_cycle < CYCLES.len(), "Invalid default cycle");
        for c in self.cycles.iter().flatten() {
            let clip = asset
                .mesh
                .rig
                .as_ref()
                .and_then(|r| r.clips.get(c.clip))
                .context("Animation clip missing")?;
            ensure!(
                c.name == clip.name && (0.05..=4.).contains(&c.speed),
                "Clip changed or invalid speed: {}",
                c.name
            );
        }
        check_slots(&self.materials, asset)
    }
    pub fn playback(&self, b: &Binding) -> Option<Playback> {
        let c = self
            .cycles
            .get(b.cycle.unwrap_or(self.default_cycle))?
            .as_ref()?;
        Some(Playback {
            repeat: true,
            hips_in_place: c.in_place,
            speed: b.rate.unwrap_or(c.speed),
            phase_frames: b.phase,
            ..Playback::new(c.clip)
        })
    }
}

impl Binding {
    pub fn validate(&self, asset: &Asset, def: &Definition) -> Result<()> {
        ensure!(asset.file == def.file, "Class belongs to a different mesh");
        ensure!(
            self.cycle.is_none_or(|c| c < CYCLES.len())
                && self.rate.is_none_or(|s| (0.05..=4.).contains(&s))
                && self.phase <= crate::sequence::MAX_LAST_FRAME,
            "Invalid cycle, speed or phase"
        );
        check_slots(&self.materials, asset)
    }
}

impl Project {
    pub(crate) fn class_asset(&self, file: &str) -> Result<usize> {
        let mut found = self
            .assets
            .iter()
            .enumerate()
            .filter(|(_, a)| a.builtin.is_none() && a.file == file);
        let (i, _) = found.next().context("Class mesh is missing")?;
        ensure!(found.next().is_none(), "Class mesh file is ambiguous");
        Ok(i)
    }
    pub(crate) fn validate_classes(&self, actors: &[Actor]) -> Result<()> {
        ensure!(
            self.world.classes.len() <= 128,
            "At most 128 classes per level"
        );
        for (key, def) in &self.world.classes {
            ensure!(
                !key.is_empty()
                    && key == key.trim()
                    && key.chars().count() <= 64
                    && !key.chars().any(char::is_control),
                "Invalid class name"
            );
            def.validate(&self.assets[self.class_asset(&def.file)?])?;
        }
        for a in actors {
            if let Some(b) = &a.world.class {
                let d = self
                    .world
                    .classes
                    .get(&b.class)
                    .context("Unknown actor class")?;
                b.validate(self.assets.get(a.asset).context("Missing class asset")?, d)?;
            }
        }
        Ok(())
    }
    pub(crate) fn class_surface<'a>(&'a self, a: &'a Actor, i: usize) -> Option<&'a Surface> {
        let b = a.world.class.as_ref()?;
        b.materials
            .get(&i)
            .or_else(|| self.world.classes.get(&b.class)?.materials.get(&i))
    }
    pub(crate) fn define_class(&mut self, key: &str, d: Definition) -> Result<()> {
        ensure!(
            !key.is_empty()
                && key == key.trim()
                && key.chars().count() <= 64
                && !key.chars().any(char::is_control),
            "Use a class name of 1-64 characters"
        );
        d.validate(&self.assets[self.class_asset(&d.file)?])?;
        if let Some(old) = self.world.classes.get(key) {
            ensure!(
                old.file == d.file,
                "Changing the class mesh is not supported"
            );
            for a in &mut self.actors {
                if let Some(b) = a.world.class.as_ref().filter(|b| b.class == key) {
                    // A customized single clip belongs to the actor. Sequencer
                    // sections and keyed layers are never rewritten by propagation.
                    if a.playback == old.playback(b) {
                        a.playback = d.playback(b);
                    }
                }
            }
        } else {
            ensure!(self.world.classes.len() < 128, "Class limit reached");
            ensure!(
                !self
                    .world
                    .classes
                    .keys()
                    .any(|n| n.eq_ignore_ascii_case(key)),
                "That class name is already in use"
            );
        }
        self.world.classes.insert(key.to_owned(), d);
        Ok(())
    }
    pub(crate) fn bind_class(
        &mut self,
        index: usize,
        b: Binding,
        replace_cycle: bool,
    ) -> Result<()> {
        let a = self.actors.get_mut(index).context("Select an actor")?;
        let d = self.world.classes.get(&b.class).context("Choose a class")?;
        b.validate(&self.assets[a.asset], d)?;
        if replace_cycle {
            a.playback = d.playback(&b);
        }
        a.world.class = Some(b);
        Ok(())
    }
    pub(crate) fn spawn_class(&mut self, key: &str, position: glam::Vec3) -> Result<usize> {
        let d = self.world.classes.get(key).context("Class missing")?;
        let i = self.class_asset(&d.file)?;
        d.validate(&self.assets[i])?;
        ensure!(
            position.is_finite() && position.abs().max_element() <= 100000.,
            "Invalid placement"
        );
        let actor = self.place(i)?;
        self.actors[actor].position = position;
        self.bind_class(
            actor,
            Binding {
                class: key.into(),
                ..Default::default()
            },
            true,
        )?;
        Ok(actor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rig::Section;
    use glam::Vec3;
    fn fixture(file: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures/import")
            .join(file)
    }
    #[test]
    fn actor_classes_share_cycles_without_overwriting_animation_layers() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut p = Project::create(temp.path(), "Class cycles")?;
        let a = p.import(&fixture("two-joint-arm.glb"))?;
        let mut d = Definition::from_actor(&p.assets[a], None);
        let mut walk = d.cycles[0].clone().unwrap();
        walk.speed = 1.5;
        d.cycles[1] = Some(walk);
        p.define_class("Scout", d.clone())?;
        let first = p.spawn_class("Scout", Vec3::ZERO)?;
        let second = p.spawn_class("Scout", Vec3::X)?;
        let custom = p.spawn_class("Scout", Vec3::Z)?;
        let manual = Playback {
            speed: 0.75,
            repeat: false,
            ..Playback::new(0)
        };
        p.actors[custom].playback = Some(manual);
        let link = Binding {
            class: "Scout".into(),
            cycle: Some(1),
            rate: Some(1.25),
            phase: 7,
            ..Default::default()
        };
        p.bind_class(second, link, true)?;
        let section = Section {
            playback: Playback::new(0),
            end: 24,
        };
        p.actors[first].animation_sections.push(section);
        d.cycles[0].as_mut().unwrap().speed = 2.;
        p.define_class("Scout", d.clone())?;
        assert_eq!(p.actors[first].playback.unwrap().speed, 2.);
        assert_eq!(p.actors[first].animation_sections, [section]);
        assert_eq!(p.actors[custom].playback, Some(manual));
        let other = p.actors[second].playback.unwrap();
        assert_eq!((other.speed, other.phase_frames), (1.25, 7));
        let rig = p.assets[a].mesh.rig.as_ref().unwrap();
        let play = p.actors[first].playback.unwrap();
        let period = rig.clips[0].duration * 24. / play.speed;
        let a0 = rig.pose(Some(play), 0., 24).unwrap();
        let a1 = rig.pose(Some(play), period * 0.5, 24).unwrap();
        let a2 = rig.pose(Some(play), period, 24).unwrap();
        assert!(a0.iter().zip(&a1).any(|(x, y)| x.position != y.position));
        assert!(a0.iter().zip(&a2).all(|(x, y)| x.position == y.position));
        assert_eq!(
            p.actors[first].rig_sample(rig, 4., 24),
            rig.sample(None, &[section], 4., 24)
        );
        p.world.ofpa_enabled = true;
        p.save()?;
        let q = Project::open_existing(&p.root)?;
        assert_eq!(q.world.classes["Scout"], d);
        assert_eq!(q.actors[second].playback, Some(other));
        assert_eq!(q.actors[first].animation_sections, [section]);
        Ok(())
    }
    #[test]
    fn actor_classes_keep_pbr_slots_isolated_and_reject_broken_references() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut p = Project::create(tmp.path(), "Class materials")?;
        let i = p.import(&fixture("material-panels.glb"))?;
        let m = Surface::from_material(&p.assets[i].mesh.materials[0]);
        let mut d = Definition::from_actor(&p.assets[i], None);
        let mut glossy = m.clone();
        glossy.roughness = 0.11;
        d.materials.insert(0, glossy.clone());
        p.define_class("Panel", d.clone())?;
        assert!(p.remove_unused_asset(i).is_err());
        let a = p.spawn_class("Panel", Vec3::ZERO)?;
        let b = p.spawn_class("Panel", Vec3::X)?;
        let mut link = p.actors[b].world.class.clone().unwrap();
        link.materials.insert(0, m.clone());
        p.bind_class(b, link, true)?;
        glossy.metallic = 0.78;
        d.materials.insert(0, glossy.clone());
        p.define_class("Panel", d.clone())?;
        assert_eq!(p.class_surface(&p.actors[a], 0), Some(&glossy));
        assert_eq!(p.class_surface(&p.actors[b], 0), Some(&m));
        assert_eq!(Surface::from_material(&p.assets[i].mesh.materials[0]), m);
        p.save()?;
        let mut q = Project::open_existing(&p.root)?;
        assert_eq!(q.class_surface(&q.actors[b], 0), Some(&m));
        assert_eq!(q.class_surface(&q.actors[a], 0), Some(&glossy));
        let bytes = std::fs::read(p.root.join(Project::MANIFEST))?;
        d.materials.get_mut(&0).unwrap().roughness = f32::NAN;
        assert!(q.define_class("Panel", d).is_err());
        q.actors[a].world.class.as_mut().unwrap().class = "Missing".into();
        assert!(q.save().is_err());
        assert_eq!(std::fs::read(p.root.join(Project::MANIFEST))?, bytes);
        Ok(())
    }
}
