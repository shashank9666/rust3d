//! Makes a text glTF and its local sidecars into a relocatable binary GLB.
//! Indices of existing nodes, accessors, buffer views and animations do not change.
use anyhow::{anyhow, bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    borrow::Cow,
    fs,
    io::Read,
    path::{Component, Path},
};

pub(crate) fn pack(source: &Path) -> Result<Vec<u8>> {
    let source = source.canonicalize().context("Resolve glTF file")?;
    let root = source
        .parent()
        .context("The glTF file has no parent folder")?;
    let mut doc: Value =
        serde_json::from_reader(fs::File::open(&source)?).context("Read glTF JSON")?;
    ensure!(
        doc.pointer("/asset/version").and_then(Value::as_str) == Some("2.0"),
        "Expected a glTF 2.0 asset"
    );
    let doc = doc.as_object_mut().context("Expected a glTF object")?;
    let buffers = match doc.remove("buffers") {
        Some(Value::Array(a)) => a,
        Some(_) => bail!("Invalid glTF buffers list"),
        None => Vec::new(),
    };
    let mut packed = Vec::new();
    let mut ranges = Vec::with_capacity(buffers.len());
    for buffer in buffers {
        let uri = buffer
            .get("uri")
            .and_then(Value::as_str)
            .context("A text glTF buffer needs a URI")?;
        let declared = size(buffer.get("byteLength"), "buffer length")?;
        let (_, bytes) = read_resource(root, uri, &["bin", "glbin", "glbuf"], Some(declared))?;
        ensure!(
            bytes.len() >= declared,
            "A glTF buffer is shorter than its declared length"
        );
        let at = append_aligned(&mut packed, &bytes[..declared])?;
        ranges.push((at, declared));
    }

    let mut views = match doc.remove("bufferViews") {
        Some(Value::Array(a)) => a,
        Some(_) => bail!("Invalid glTF buffer views"),
        None => Vec::new(),
    };
    for view in &mut views {
        ensure!(
            view.pointer("/extensions/EXT_meshopt_compression")
                .is_none(),
            "Meshopt-compressed glTF sidecars are not supported"
        );
        let id = size(view.get("buffer"), "buffer view index")?;
        let &(base, original_size) = ranges.get(id).context("Invalid glTF buffer index")?;
        let offset = match view.get("byteOffset") {
            None => 0,
            v => size(v, "buffer view offset")?,
        };
        let len = size(view.get("byteLength"), "buffer view length")?;
        ensure!(
            offset
                .checked_add(len)
                .is_some_and(|end| end <= original_size),
            "A glTF buffer view exceeds its original buffer"
        );
        let view = view.as_object_mut().context("Invalid glTF buffer view")?;
        view.insert("buffer".into(), json!(0));
        view.insert("byteOffset".into(), json!(base + offset));
    }

    if let Some(images) = doc.get_mut("images") {
        let images = images.as_array_mut().context("Invalid glTF images list")?;
        for image in images {
            let image = image.as_object_mut().context("Invalid glTF image")?;
            if let Some(uri) = image.remove("uri") {
                ensure!(
                    !image.contains_key("bufferView"),
                    "A glTF image cannot have both URI and buffer view"
                );
                let uri = uri.as_str().context("Invalid glTF image URI")?;
                let (mime, bytes) = read_resource(root, uri, &["png", "jpg", "jpeg"], None)?;
                let actual = match bytes.as_slice() {
                    b if b.starts_with(b"\x89PNG\r\n\x1a\n") => "image/png",
                    b if b.starts_with(&[0xff, 0xd8, 0xff]) => "image/jpeg",
                    _ => bail!("Only PNG and JPEG glTF images are supported"),
                };
                if let Some(declared) = image.get("mimeType").and_then(Value::as_str).or(mime) {
                    ensure!(
                        declared == actual,
                        "A glTF image does not match its declared format"
                    );
                }
                let at = append_aligned(&mut packed, &bytes)?;
                image.insert("mimeType".into(), json!(actual));
                image.insert("bufferView".into(), json!(views.len()));
                views.push(json!({ "buffer": 0, "byteOffset": at, "byteLength": bytes.len() }));
            }
        }
    }
    if !views.is_empty() || !packed.is_empty() {
        doc.insert("bufferViews".into(), Value::Array(views));
        doc.insert("buffers".into(), json!([{ "byteLength": packed.len() }]));
    }
    let json = serde_json::to_vec(&doc)?;
    let total = 20_u64
        + (json.len() as u64).next_multiple_of(4)
        + if packed.is_empty() {
            0
        } else {
            8 + (packed.len() as u64).next_multiple_of(4)
        };
    ensure!(
        total <= u64::from(u32::MAX),
        "This glTF exceeds the binary GLB address space"
    );
    gltf::binary::Glb {
        header: gltf::binary::Header {
            magic: *b"glTF",
            version: 2,
            length: 0,
        },
        json: Cow::Owned(json),
        bin: (!packed.is_empty()).then_some(Cow::Owned(packed)),
    }
    .to_vec()
    .context("Pack self-contained glTF")
}

fn size(value: Option<&Value>, what: &str) -> Result<usize> {
    value
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .with_context(|| format!("Invalid glTF {what}"))
}

fn append_aligned(target: &mut Vec<u8>, bytes: &[u8]) -> Result<usize> {
    let at = target
        .len()
        .checked_add(3)
        .context("glTF buffer is too large")?
        & !3;
    let end = at
        .checked_add(bytes.len())
        .context("glTF buffer is too large")?;
    ensure!(
        end <= u32::MAX as usize,
        "This glTF exceeds the binary GLB address space"
    );
    target
        .try_reserve(end - target.len())
        .context("Not enough memory to pack the glTF buffer")?;
    target.resize(at, 0);
    target.extend_from_slice(bytes);
    Ok(at)
}

fn decode_uri_path(text: &str) -> Result<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let nibble =
                |b: Option<u8>| b.and_then(|c| char::from(c).to_digit(16)).map(|v| v as u8);
            let high = nibble(bytes.next()).context("Invalid percent-encoded glTF URI")?;
            let low = nibble(bytes.next()).context("Invalid percent-encoded glTF URI")?;
            out.push(high << 4 | low);
        } else {
            out.push(b);
        }
    }
    Ok(String::from_utf8(out).context("glTF URI is not valid UTF-8")?)
}

fn read_resource<'a>(
    root: &Path,
    uri: &'a str,
    extensions: &[&str],
    limit: Option<usize>,
) -> Result<(Option<&'a str>, Vec<u8>)> {
    if let Some(data) = uri.strip_prefix("data:") {
        let (tag, data) = data.split_once(',').context("Invalid glTF data URI")?;
        let mime = tag
            .strip_suffix(";base64")
            .context("Only base64 glTF data URIs are supported")?;
        return Ok((Some(mime), decode_base64(data)?));
    }
    let decoded = decode_uri_path(uri)?;
    ensure!(
        !decoded.is_empty()
            && !decoded.starts_with('/')
            && !decoded
                .bytes()
                .any(|b| b.is_ascii_control() || matches!(b, b':' | b'\\' | b'?' | b'#')),
        "Use a local relative glTF sidecar path"
    );
    ensure!(
        decoded.split('/').all(|part| {
            let stem = part
                .split('.')
                .next()
                .unwrap_or_default()
                .trim_end()
                .to_ascii_uppercase();
            let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
                || ["COM", "LPT"].iter().any(|prefix| {
                    stem.strip_prefix(*prefix).is_some_and(|tail| {
                        matches!(
                            tail,
                            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                        )
                    })
                });
            !part.is_empty()
                && part != "."
                && part != ".."
                && !part.ends_with('.')
                && !part.ends_with(' ')
                && !device
        }),
        "glTF sidecars must stay beneath their source folder"
    );
    let relative = Path::new(&decoded);
    ensure!(
        relative
            .components()
            .all(|c| matches!(c, Component::Normal(_))),
        "Invalid glTF sidecar path"
    );
    ensure!(
        relative
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| extensions
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(ext))),
        "Unsupported glTF sidecar format"
    );
    let path = root
        .join(relative)
        .canonicalize()
        .with_context(|| format!("Find glTF sidecar {decoded}"))?;
    ensure!(
        path.starts_with(root) && path.is_file(),
        "The glTF sidecar must be a regular file inside its source folder"
    );
    let file = fs::File::open(&path).with_context(|| format!("Read glTF sidecar {decoded}"))?;
    let available = file.metadata()?.len();
    let count = limit.map_or(available, |n| n as u64);
    ensure!(
        count <= u64::from(u32::MAX),
        "This glTF resource exceeds the binary GLB address space"
    );
    ensure!(
        count <= available,
        "A glTF buffer is shorter than its declared length"
    );
    let mut bytes = Vec::new();
    file.take(count).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == count,
        "A glTF sidecar changed while being read"
    );
    Ok((None, bytes))
}

fn decode_base64(input: &str) -> Result<Vec<u8>> {
    fn value(b: u8) -> Result<u8> {
        match b {
            b'A'..=b'Z' => Ok(b - b'A'),
            b'a'..=b'z' => Ok(b - b'a' + 26),
            b'0'..=b'9' => Ok(b - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(anyhow!("Invalid base64 glTF resource")),
        }
    }
    ensure!(input.len() % 4 == 0, "Invalid base64 glTF resource length");
    let mut out = Vec::new();
    out.try_reserve(input.len() / 4 * 3)
        .context("Not enough memory for the glTF resource")?;
    let chunks = input.as_bytes().chunks_exact(4);
    let count = chunks.len();
    for (i, c) in chunks.enumerate() {
        let a = value(c[0])?;
        let b = value(c[1])?;
        out.push(a << 2 | b >> 4);
        if c[2] == b'=' {
            ensure!(
                i + 1 == count && c[3] == b'=' && b & 15 == 0,
                "Invalid base64 glTF padding"
            );
            continue;
        }
        let d = value(c[2])?;
        out.push(b << 4 | d >> 2);
        if c[3] == b'=' {
            ensure!(i + 1 == count && d & 3 == 0, "Invalid base64 glTF padding");
        } else {
            out.push(d << 6 | value(c[3])?);
        }
    }
    Ok(out)
}

#[test]
fn gltf_pack_preserves_animation_indices_and_aligns_multiple_sidecars() -> Result<()> {
    let d = tempfile::tempdir()?;
    fs::create_dir(d.path().join("textures"))?;
    fs::write(d.path().join("first.bin"), [1, 2, 3])?;
    fs::write(d.path().join("second file.bin"), [4, 5, 6, 7])?;
    fs::write(
        d.path().join("textures/color.png"),
        b"\x89PNG\r\n\x1a\nfake-sig",
    )?;
    let path = d.path().join("test.gltf");
    let doc = json!({
        "asset":{"version":"2.0"},
        "buffers":[{"uri":"first.bin","byteLength":3},{"uri":"second%20file.bin","byteLength":4},
                   {"uri":"data:application/octet-stream;base64,AQI=","byteLength":2}],
        "bufferViews":[{"buffer":0,"byteLength":3},{"buffer":1,"byteOffset":1,"byteLength":3},{"buffer":2,"byteLength":2}],
        "images":[{"uri":"textures/color.png"}],
        "animations":[{"name":"Motion","channels":[],"samplers":[]}]
    });
    fs::write(&path, serde_json::to_vec(&doc)?)?;
    let bytes = pack(&path)?;
    let glb = gltf::binary::Glb::from_slice(&bytes)?;
    let actual: Value = serde_json::from_slice(&glb.json)?;
    assert_eq!(actual["animations"], doc["animations"]);
    assert_eq!(actual["bufferViews"][1]["byteOffset"], 5);
    assert_eq!(actual["bufferViews"][2]["byteOffset"], 8);
    assert_eq!(actual["images"][0]["bufferView"], 3);
    assert_eq!(actual["bufferViews"][3]["byteOffset"], 12);
    assert_eq!(&glb.bin.unwrap()[..10], &[1, 2, 3, 0, 4, 5, 6, 7, 1, 2]);
    Ok(())
}

#[test]
fn gltf_pack_rejects_remote_traversal_and_inconsistent_views() -> Result<()> {
    let d = tempfile::tempdir()?;
    fs::write(d.path().join("shape.bin"), [1, 2, 3])?;
    let path = d.path().join("test.gltf");
    for uri in [
        "../shape.bin",
        "%2e%2e/shape.bin",
        "/shape.bin",
        "https://example.com/shape.bin",
        r"foo\shape.bin",
        "shape.bin:stream",
    ] {
        fs::write(
            &path,
            serde_json::to_vec(&json!({
                "asset":{"version":"2.0"},
                "buffers":[{"uri":uri,"byteLength":3}]
            }))?,
        )?;
        assert!(pack(&path).is_err(), "{uri}");
    }
    fs::write(
        &path,
        serde_json::to_vec(&json!({
            "asset":{"version":"2.0"}, "buffers":[{"uri":"shape.bin","byteLength":3}],
            "bufferViews":[{"buffer":0,"byteOffset":1,"byteLength":3}]
        }))?,
    )?;
    assert!(pack(&path).is_err());
    Ok(())
}

#[test]
fn text_gltf_import_reopens_the_animated_rig_without_its_original_sidecar() -> Result<()> {
    use crate::project::Project;
    let src = tempfile::tempdir()?;
    let dst = tempfile::tempdir()?;
    let glb =
        gltf::binary::Glb::from_slice(include_bytes!("../fixtures/import/two-joint-arm.glb"))?;
    let mut doc: Value = serde_json::from_slice(&glb.json)?;
    doc["buffers"][0]["uri"] = json!("embedded%20arm.bin");
    let binary = glb.bin.context("Missing fixture buffer")?;
    fs::write(src.path().join("embedded arm.bin"), binary.as_ref())?;
    let path = src.path().join("Animated arm.gltf");
    fs::write(&path, serde_json::to_vec(&doc)?)?;
    let mut project = Project::create(dst.path(), "Interchange")?;
    let index = project.import(&path)?;
    assert_eq!(project.assets[index].name, "Animated arm.gltf");
    assert!(project.assets[index].file.ends_with(".glb"));
    project.place(index)?;
    project.save()?;
    let root = project.root.clone();
    drop(src);
    let restored = Project::open_existing(&root)?;
    let rig = restored.assets[index]
        .mesh
        .rig
        .as_ref()
        .context("Packed animated rig is missing")?;
    assert!(rig.clips.iter().any(|clip| clip.name == "Arm Test"));
    assert!(!restored.assets[index].mesh.vertices.is_empty());
    Ok(())
}

#[test]
fn text_gltf_import_keeps_material_maps_from_external_images() -> Result<()> {
    let src = tempfile::tempdir()?;
    let glb =
        gltf::binary::Glb::from_slice(include_bytes!("../fixtures/import/material-panels.glb"))?;
    let mut document: Value = serde_json::from_slice(&glb.json)?;
    let binary = glb.bin.context("No material fixture binary")?;
    fs::write(src.path().join("mesh.bin"), binary.as_ref())?;
    document["buffers"][0]["uri"] = json!("mesh.bin");
    let mut images = document["images"]
        .as_array()
        .context("No material fixture images")?
        .clone();
    for (i, image) in images.iter_mut().enumerate() {
        let view = size(image.get("bufferView"), "image view")?;
        let data = &document["bufferViews"][view];
        let offset = data.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let len = size(data.get("byteLength"), "image buffer length")?;
        let name = format!("map-{i}.png");
        fs::write(src.path().join(&name), &binary[offset..offset + len])?;
        let object = image.as_object_mut().context("Invalid fixture image")?;
        object.remove("bufferView");
        object.insert("uri".into(), json!(name));
    }
    document["images"] = Value::Array(images);
    let path = src.path().join("surface.gltf");
    fs::write(&path, serde_json::to_vec(&document)?)?;
    let mesh = crate::import::load(&path)?;
    assert!(mesh
        .materials
        .iter()
        .any(|m| m.base_color_texture.is_some()));
    assert!(!mesh.vertices.is_empty());
    Ok(())
}

#[test]
#[ignore = "set RUST3D_FBX_BRIDGE_TEST_GLB to the Blender-converted two-joint FBX fixture"]
fn fbx_bridge_glb_preserves_a_playable_skin_after_reopening() -> Result<()> {
    let source =
        std::env::var_os("RUST3D_FBX_BRIDGE_TEST_GLB").context("Set RUST3D_FBX_BRIDGE_TEST_GLB")?;
    let temp = tempfile::tempdir()?;
    let mut project = crate::project::Project::open(temp.path())?;
    let asset = project.import(Path::new(&source))?;
    project.place(asset)?;
    project.save()?;
    let reopened = crate::project::Project::open(temp.path())?;
    let rig = reopened.assets[asset]
        .mesh
        .rig
        .as_ref()
        .context("Converted asset has no skin")?;
    let clip = rig
        .clips
        .iter()
        .position(|c| c.duration > 0.9)
        .context("Converted asset has no timed clip")?;
    let play = crate::rig::Playback {
        repeat: false,
        ..crate::rig::Playback::new(clip)
    };
    let a = rig
        .pose(Some(play), 0., 24)
        .context("Cannot evaluate converted bind frame")?;
    let b = rig
        .pose(Some(play), 36., 24)
        .context("Cannot evaluate converted motion frame")?;
    assert_eq!(a.len(), b.len());
    assert!(!a.is_empty());
    assert!(
        a.iter()
            .zip(&b)
            .any(|(a, b)| glam::Vec3::from_array(a.position)
                .distance(glam::Vec3::from_array(b.position))
                > 0.05),
        "the saved converted skin must visibly deform"
    );
    Ok(())
}
