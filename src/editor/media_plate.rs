//! Portable still-image media plates for the scene editor.
use super::{egui, Editor, Vec3, BLUE, ERROR};
use anyhow::{bail, ensure, Context, Result};
use serde_json::json;
use std::{
    fs::File,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
};

const MAX_IMAGE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_DIMENSION: u32 = 4096;

pub(super) struct Request {
    at: Option<Vec3>,
    path: String,
    error: Option<String>,
}

impl Editor {
    pub(super) fn place_media_plate(&mut self, at: Option<Vec3>) -> bool {
        #[cfg(target_os = "windows")]
        {
            let Some(path) = rfd::FileDialog::new()
                .set_title("Choose a still image for Media Plate")
                .add_filter("Images", &["png", "jpg", "jpeg"])
                .pick_file()
            else {
                return false;
            };
            match self.import_media_plate(&path, at) {
                Ok(()) => true,
                Err(err) => {
                    self.status = (false, format!("Media Plate: {err:#}"));
                    false
                }
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            self.media_plate_request = Some(Request {
                at,
                path: String::new(),
                error: None,
            });
            true
        }
    }

    pub(super) fn media_plate_prompt(&mut self, ctx: &egui::Context) {
        let Some(mut request) = self.media_plate_request.take() else {
            return;
        };
        let mut cancel = false;
        let mut accepted = false;
        let response = egui::Modal::new(egui::Id::new("import_still_media_plate")).show(ctx, |ui| {
            ui.set_min_width(380.0);
            ui.heading("Add Media Plate");
            ui.label("Enter a local PNG or JPEG path. This creates a still-image plane; video playback is not supported.");
            ui.add(egui::TextEdit::singleline(&mut request.path)
                .desired_width(ui.available_width())
                .hint_text("Path to an image"));
            if let Some(error) = &request.error {
                ui.colored_label(ERROR, error);
            }
            ui.horizontal(|ui| {
                let add = ui.add_enabled(
                    !request.path.trim().is_empty(), egui::Button::new("Add plate").fill(BLUE),
                );
                #[cfg(test)]
                ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new("test-accept-media-plate"), add.rect));
                accepted = add.clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
        if cancel || response.should_close() {
            return;
        }
        if accepted {
            let path = PathBuf::from(request.path.trim().trim_matches('"'));
            match self.import_media_plate(&path, request.at) {
                Ok(()) => return,
                Err(error) => request.error = Some(format!("{error:#}")),
            }
        }
        self.media_plate_request = Some(request);
    }

    fn import_media_plate(&mut self, source: &Path, at: Option<Vec3>) -> Result<()> {
        ensure!(
            self.project.actors.len() < 1024,
            "This scene already has 1024 actors."
        );
        let temp = tempfile::tempdir().context("create temporary media workspace")?;
        let stem = source
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Image");
        let stem: String = stem
            .chars()
            .map(|ch| {
                if ch.is_control() || "<>:\"/\\|?*".contains(ch) {
                    '_'
                } else {
                    ch
                }
            })
            .take(64)
            .collect();
        let generated = temp.path().join(format!(
            "Media Plate - {}.glb",
            stem.trim().trim_end_matches('.')
        ));
        let mut file = File::create(&generated)?;
        write_plate(source, &mut file)?;
        drop(file);
        if !self.import_file(generated, false) {
            bail!("{}", self.status.1);
        }
        let asset = self
            .selected_asset
            .context("media asset not selected after import")?;
        let actors = self.project.actors.len();
        // The plane's local origin is its bottom edge. Normal placement and
        // translating to a picked floor point therefore both leave it upright.
        self.place_asset(asset, at);
        ensure!(self.project.actors.len() == actors + 1, "{}", self.status.1);
        self.status.1.push_str(" · still image");
        Ok(())
    }
}

fn write_plate(source: &Path, dest: &mut impl Write) -> Result<()> {
    let info =
        std::fs::metadata(source).with_context(|| format!("find image {}", source.display()))?;
    ensure!(
        info.is_file() && info.len() <= MAX_IMAGE_BYTES,
        "Choose a regular PNG or JPEG file no larger than 32 MiB."
    );
    let input = File::open(source).with_context(|| format!("open image {}", source.display()))?;
    ensure!(input.metadata()?.is_file(), "Choose a regular image file.");
    let mut encoded = Vec::new();
    input.take(MAX_IMAGE_BYTES + 1).read_to_end(&mut encoded)?;
    ensure!(
        encoded.len() as u64 <= MAX_IMAGE_BYTES,
        "Image exceeds 32 MiB."
    );
    let format = image::guess_format(&encoded).context("Choose a PNG or JPEG image.")?;
    let (mime, alpha) = match format {
        image::ImageFormat::Png => ("image/png", "MASK"),
        image::ImageFormat::Jpeg => ("image/jpeg", "OPAQUE"),
        _ => bail!("Media Plate supports PNG and JPEG still images only."),
    };
    let mut reader = image::ImageReader::with_format(Cursor::new(&encoded), format);
    let mut limits = image::Limits::default();
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let checked = reader
        .decode()
        .context("Decode Media Plate image (maximum 4096 × 4096).")?;
    let (width, height) = (checked.width(), checked.height());
    drop(checked);
    let ratio = 2. / width.max(height) as f32;
    let (w, h) = (width as f32 * ratio, height as f32 * ratio);
    let mut bin = Vec::new();
    for v in [
        -w / 2.,
        0.,
        0.,
        w / 2.,
        0.,
        0.,
        w / 2.,
        h,
        0.,
        -w / 2.,
        h,
        0.,
    ] {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    for v in [0_f32, 1., 1., 1., 1., 0., 0., 0.] {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    for index in [0_u16, 1, 2, 0, 2, 3] {
        bin.extend_from_slice(&index.to_le_bytes());
    }
    let image_offset = bin.len();
    bin.extend_from_slice(&encoded);
    let mut json = serde_json::to_vec(&json!({
        "asset": {"version":"2.0", "generator":"Rust Engine 5 Media Plate"},
        "extensionsUsed": ["KHR_materials_unlit"],
        "scene": 0, "scenes": [{"nodes":[0]}], "nodes":[{"mesh":0}],
        "meshes":[{"name":"Media Plate","primitives":[{"attributes":{"POSITION":0,"TEXCOORD_0":1},"indices":2,"material":0}]}],
        "materials":[{"name":"Media Plate Image","extensions":{"KHR_materials_unlit":{}},
            "alphaMode":alpha,"alphaCutoff":0.5,"doubleSided":true,
            "pbrMetallicRoughness":{"baseColorTexture":{"index":0},"metallicFactor":0.0,"roughnessFactor":1.0}}],
        "textures":[{"source":0,"sampler":0}],
        "samplers":[{"wrapS":33071,"wrapT":33071,"minFilter":9729,"magFilter":9729}],
        "images":[{"name":"Media Plate Image","bufferView":3,"mimeType":mime}],
        "buffers":[{"byteLength":bin.len()}],
        "bufferViews":[{"buffer":0,"byteLength":48,"target":34962},
            {"buffer":0,"byteOffset":48,"byteLength":32,"target":34962},
            {"buffer":0,"byteOffset":80,"byteLength":12,"target":34963},
            {"buffer":0,"byteOffset":image_offset,"byteLength":encoded.len()}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[-w/2.,0.,0.],"max":[w/2.,h,0.]},
            {"bufferView":1,"componentType":5126,"count":4,"type":"VEC2"},
            {"bufferView":2,"componentType":5123,"count":6,"type":"SCALAR"}]
    }))?;
    json.resize(json.len().next_multiple_of(4), b' ');
    bin.resize(bin.len().next_multiple_of(4), 0);
    dest.write_all(b"glTF")?;
    dest.write_all(&2_u32.to_le_bytes())?;
    dest.write_all(&((28 + json.len() + bin.len()) as u32).to_le_bytes())?;
    dest.write_all(&(json.len() as u32).to_le_bytes())?;
    dest.write_all(b"JSON")?;
    dest.write_all(&json)?;
    dest.write_all(&(bin.len() as u32).to_le_bytes())?;
    dest.write_all(b"BIN\0")?;
    dest.write_all(&bin)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paint(path: &Path, format: image::ImageFormat) -> Result<()> {
        image::RgbImage::from_fn(12, 8, |x, _| {
            image::Rgb(if x < 6 { [245, 22, 10] } else { [21, 228, 16] })
        })
        .save_with_format(path, format)?;
        Ok(())
    }

    #[test]
    fn malformed_still_does_not_write_a_placeholder_plate() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("broken.png");
        std::fs::write(&source, b"\x89PNG\r\n\x1a\nnot an image")?;
        let mut out = Vec::new();
        assert!(write_plate(&source, &mut out).is_err());
        assert!(out.is_empty());
        Ok(())
    }

    #[test]
    fn png_jpeg_plates_keep_aspect_and_embed_original_texture() -> Result<()> {
        let dir = tempfile::tempdir()?;
        for (ext, format) in [
            ("png", image::ImageFormat::Png),
            ("jpeg", image::ImageFormat::Jpeg),
        ] {
            let image = dir.path().join(format!("stripe.{ext}"));
            let plate = dir.path().join("plate.glb");
            paint(&image, format)?;
            write_plate(&image, &mut File::create(&plate)?)?;
            std::fs::remove_file(image)?;
            let mesh = crate::import::load(&plate)?;
            assert!(mesh.warnings.is_empty(), "{:?}", mesh.warnings);
            assert_eq!(mesh.vertices.len(), 6);
            assert_eq!(mesh.vertices[2].position, [1., 4. / 3., 0.]);
            assert!(mesh.materials[0].unlit);
            let texture = &mesh.materials[0].base_color_texture.as_ref().unwrap().image;
            assert_eq!((texture.width, texture.height), (12, 8));
            assert_eq!(texture.rgba.len(), 12 * 8 * 4);
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires native wgpu adapter and checks actual plate pixels"]
    fn media_plate_places_draws_and_reopens_without_source_image() -> Result<()> {
        let state = super::super::tests::offscreen_gpu()?;
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("Backdrop.png");
        paint(&source, image::ImageFormat::Png)?;
        let root = dir.path().join("Project");
        std::fs::create_dir(&root)?;
        let project = crate::project::Project::open(&root)?;
        let mut app = Editor::from_project(crate::viewport::Viewport::new(&state), project)?;
        let position = Vec3::new(3., 0.5, -4.);
        #[cfg(not(target_os = "windows"))]
        {
            // Exercise the same request and submit controls as the Add menu.
            assert!(app.place_media_plate(Some(position)));
            app.media_plate_request.as_mut().unwrap().path = source.to_string_lossy().into_owned();
            let ctx = egui::Context::default();
            let run = |app: &mut Editor, events| {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(800., 500.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| app.media_plate_prompt(ctx),
                );
            };
            run(&mut app, vec![]);
            run(&mut app, vec![]);
            let pos = ctx
                .data(|data| data.get_temp::<egui::Rect>(egui::Id::new("test-accept-media-plate")))
                .unwrap()
                .center();
            for pressed in [true, false] {
                run(
                    &mut app,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            pressed,
                            button: egui::PointerButton::Primary,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
            assert!(app.media_plate_request.is_none(), "{}", app.status.1);
        }
        // On Windows automated tests cannot choose a path in the OS picker.
        #[cfg(target_os = "windows")]
        app.import_media_plate(&source, Some(position))?;
        assert_eq!(app.project.actors[0].position, position);
        assert_eq!(app.project.actors[0].name, "Media Plate - Backdrop");
        app.project.save()?;
        std::fs::remove_file(source)?;
        let project = crate::project::Project::open(&root)?;
        let map = project.assets[0].mesh.materials[0]
            .base_color_texture
            .as_ref()
            .unwrap();
        assert_eq!(map.image.width, 12);
        let mut app = Editor::from_project(crate::viewport::Viewport::new(&state), project)?;
        app.selected_actor = None;
        app.camera.yaw = 0.;
        app.camera.pitch = 0.;
        let ctx = egui::Context::default();
        super::super::theme(&ctx);
        let mut deltas = egui::TexturesDelta::default();
        let mut shapes = vec![];
        for _ in 0..2 {
            let frame = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000., 680.),
                    )),
                    ..Default::default()
                },
                |ctx| app.draw(ctx),
            );
            shapes = frame.shapes;
            deltas.append(frame.textures_delta);
        }
        let capture = dir.path().join("media-plate-render.png");
        super::super::tests::snapshot(&state, &ctx, shapes, deltas, [1000, 680], &capture)?;
        let rendered = image::open(capture)?.to_rgb8();
        let mut red = 0;
        let mut green = 0;
        for pixel in rendered.pixels() {
            let [r, g, b] = pixel.0;
            red += usize::from(r > 180 && g < 90 && b < 90);
            green += usize::from(g > 180 && r < 90 && b < 90);
        }
        assert!(
            red > 200 && green > 200,
            "expected both bands: {red} red and {green} green"
        );
        Ok(())
    }
}
