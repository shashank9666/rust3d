use crate::{import, mesh::Mesh, sequence::Sequence};
use anyhow::{anyhow, bail, Context, Result};
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Actor {
    pub name: String,
    pub asset: usize,
    pub position: Vec3,
    pub rotation: Vec3,
    pub scale: f32,
    pub visible: bool,
}

impl Actor {
    pub fn transform(&self) -> Mat4 {
        let r = self.rotation.to_array().map(f32::to_radians);
        Mat4::from_scale_rotation_translation(
            Vec3::splat(self.scale),
            Quat::from_euler(glam::EulerRot::XYZ, r[0], r[1], r[2]),
            self.position,
        )
    }
}

pub struct Asset {
    pub name: String,
    pub file: String,
    pub mesh: Mesh,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    assets: Vec<AssetRef>,
    actors: Vec<Actor>,
    #[serde(default)]
    sequence: Sequence,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AssetRef {
    name: String,
    file: String,
}

pub struct Project {
    pub root: PathBuf,
    pub assets: Vec<Asset>,
    pub actors: Vec<Actor>,
    pub sequence: Sequence,
}

impl Project {
    pub fn open(root: &Path) -> Result<Self> {
        fs::create_dir_all(root).context("create project directory")?;
        let root = root.canonicalize()?;
        fs::create_dir_all(root.join("Content"))?;
        let content = root.join("Content").canonicalize()?;
        if content.parent() != Some(root.as_path()) {
            bail!("project Content must be a directory inside the project");
        }
        let mut project = Self {
            root,
            assets: vec![],
            actors: vec![],
            sequence: Sequence::default(),
        };
        let manifest = match fs::File::open(project.root.join("scene.re5.json")) {
            Ok(file) => file,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(project),
            Err(err) => return Err(err).context("open scene manifest"),
        };
        let manifest: Manifest = serde_json::from_reader(manifest.take(2 * 1024 * 1024))
            .context("read scene manifest")?;
        if manifest.version != 1 || manifest.assets.len() > 256 || manifest.actors.len() > 1024 {
            bail!("unsupported manifest version or scene size");
        }
        for item in manifest.assets {
            let leaf = Path::new(&item.file);
            if item.name.trim().is_empty()
                || leaf.file_name() != Some(leaf.as_os_str())
                || item.file.contains([':', '\\', '/'])
            {
                bail!("invalid project asset entry");
            }
            let full = content
                .join(leaf)
                .canonicalize()
                .with_context(|| format!("locate {}", item.name))?;
            if full.parent() != Some(content.as_path()) {
                bail!("asset points outside project Content");
            }
            let mesh = import::load(&full).with_context(|| format!("load {}", item.name))?;
            project.assets.push(Asset {
                name: item.name,
                file: item.file,
                mesh,
            });
        }
        for actor in &manifest.actors {
            if actor.asset >= project.assets.len()
                || actor.name.trim().is_empty()
                || !actor.position.is_finite()
                || actor.position.abs().max_element() > 100_000.
                || !actor.rotation.is_finite()
                || actor.rotation.abs().max_element() > 360_000.
                || !(0.001..=1000.).contains(&actor.scale)
            {
                bail!("invalid actor in saved scene");
            }
        }
        manifest.sequence.validate(manifest.actors.len())?;
        project.sequence = manifest.sequence;
        project.actors = manifest.actors;
        Ok(project)
    }

    pub fn import(&mut self, source: &Path) -> Result<usize> {
        if self.assets.len() >= 256 {
            bail!("this prototype supports up to 256 assets");
        }
        let name = source
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| anyhow!("asset needs a UTF-8 filename"))?
            .to_owned();
        let ext = source
            .extension()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !import::EXTENSIONS.contains(&ext.as_str()) {
            bail!("choose a .glb, .vrm, .fbx, or .obj file");
        }
        let content = self.root.join("Content").canonicalize()?;
        if content.parent() != Some(self.root.as_path()) {
            bail!("invalid project Content directory");
        }
        let mut input = fs::File::open(source).with_context(|| format!("open {name}"))?;
        const LIMIT: u64 = 64 * 1024 * 1024;
        let meta = input.metadata()?;
        if !meta.is_file() || meta.len() > LIMIT {
            bail!("choose a regular mesh file no larger than 64 MiB");
        }
        let suffix = format!(".{ext}");
        let mut copy = tempfile::Builder::new()
            .prefix(".import-")
            .suffix(&suffix)
            .tempfile_in(&content)?;
        if std::io::copy(
            &mut Read::by_ref(&mut input).take(LIMIT + 1),
            copy.as_file_mut(),
        )? > LIMIT
        {
            bail!("asset exceeds 64 MiB");
        }
        let mesh = import::load(copy.path()).with_context(|| format!("import {name}"))?;
        for i in 1..=10000 {
            let file = format!("asset-{i:04}.{ext}");
            let dest = content.join(&file);
            match copy.persist_noclobber(&dest) {
                Ok(_) => {
                    self.assets.push(Asset { name, file, mesh });
                    return Ok(self.assets.len() - 1);
                }
                Err(err) if err.error.kind() == std::io::ErrorKind::AlreadyExists => {
                    copy = err.file
                }
                Err(err) => return Err(err.error).context("save imported asset"),
            }
        }
        bail!("no free asset filename");
    }

    pub fn place(&mut self, asset: usize) -> Result<usize> {
        if self.actors.len() >= 1024 {
            bail!("this prototype supports up to 1024 objects");
        }
        let item = self.assets.get(asset).context("select an imported asset")?;
        let stem = Path::new(&item.name)
            .file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or("Mesh");
        let mut name = stem.to_owned();
        let mut suffix = 2;
        while self.actors.iter().any(|actor| actor.name == name) {
            name = format!("{stem} {suffix}");
            suffix += 1;
        }
        self.actors.push(Actor {
            name,
            asset,
            position: Vec3::ZERO,
            rotation: Vec3::ZERO,
            scale: 1.,
            visible: true,
        });
        Ok(self.actors.len() - 1)
    }

    pub fn save(&self) -> Result<()> {
        let manifest = Manifest {
            version: 1,
            assets: self
                .assets
                .iter()
                .map(|a| AssetRef {
                    name: a.name.clone(),
                    file: a.file.clone(),
                })
                .collect(),
            actors: self.actors.clone(),
            sequence: self.sequence.clone(),
        };
        let mut file = tempfile::NamedTempFile::new_in(&self.root)?;
        serde_json::to_writer_pretty(file.as_file_mut(), &manifest)?;
        file.write_all(b"\n")?;
        file.as_file().sync_all()?;
        file.persist(self.root.join("scene.re5.json"))
            .context("save scene manifest")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn import_place_save_and_reopen_independent_objects() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("Triangle.obj");
        fs::write(&path, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")?;
        let root = dir.path().join("project");
        let mut project = Project::open(&root)?;
        let asset = project.import(&path)?;
        let first = project.place(asset)?;
        let second = project.place(asset)?;
        project.actors[second].position.x = 2.;
        project.actors[second].visible = false;
        project.save()?;
        fs::remove_file(&path)?;
        let opened = Project::open(&root)?;
        assert_eq!(opened.assets[0].mesh.vertices.len(), 3);
        assert_eq!(opened.actors[first].name, "Triangle");
        assert_eq!(opened.actors[second].name, "Triangle 2");
        assert_eq!(opened.actors[second].position.x, 2.);
        assert!(!opened.actors[second].visible);
        Ok(())
    }

    #[test]
    fn malformed_asset_leaves_no_entry_or_copy() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("empty.obj");
        fs::write(&path, "")?;
        let mut project = Project::open(&dir.path().join("project"))?;
        assert!(project.import(&path).is_err());
        assert!(project.assets.is_empty());
        assert_eq!(fs::read_dir(project.root.join("Content"))?.count(), 0);
        Ok(())
    }
}
