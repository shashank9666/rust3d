//! Rasterize the authored UI once in output-pixel space, then composite
//! after temporal and spatial scene resolve, before either output encoder.
use crate::widget_blueprint::{Event, Runtime, WidgetBlueprint, WidgetKind, CANVAS};
use anyhow::{ensure, Context, Result};
use eframe::egui::{self, Color32, Pos2, Rect, Vec2};

pub(super) struct Overlay {
    size: [u32; 2],
    // Sparse rows avoid revisiting fully transparent screen areas on every frame.
    spans: Vec<(usize, Vec<[u8; 4]>)>,
}

impl Overlay {
    pub(super) fn new(doc: &WidgetBlueprint, size: [u32; 2]) -> Result<Option<Self>> {
        if doc.widgets.is_empty() {
            return Ok(None);
        }
        doc.validate()?;
        let mut runtime = Runtime::new(doc);
        // Startup lays out the slate. There is no input device or interactive
        // Sequencer in offline export; transport and other side effects are ignored.
        let _ = runtime.fire(doc, Event::Start);
        let [w, h] = size;
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(w as f32, h as f32));
        let scale = (w as f32 / CANVAS[0]).min(h as f32 / CANVAS[1]);
        let origin = screen.center() - Vec2::new(CANVAS[0], CANVAS[1]) * (scale * 0.5);
        let ctx = egui::Context::default();
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                let painter = ctx
                    .layer_painter(egui::LayerId::new(
                        egui::Order::Foreground,
                        egui::Id::new("movie-widget-overlay"),
                    ))
                    .with_clip_rect(screen);
                for widget in runtime.widgets.iter().filter(|w| w.visible) {
                    let [x, y, ww, hh] = widget.rect;
                    let rect = Rect::from_min_size(
                        origin + Vec2::new(x, y) * scale,
                        Vec2::new(ww, hh) * scale,
                    );
                    let layer = painter.with_clip_rect(rect.intersect(screen));
                    if matches!(widget.kind, WidgetKind::Panel | WidgetKind::Button) {
                        let [r, g, b] = widget.color;
                        layer.rect_filled(
                            rect,
                            (4. * scale).clamp(1., 12.),
                            Color32::from_rgb(r, g, b),
                        );
                    }
                    let text = if widget.kind == WidgetKind::Checkbox {
                        format!(
                            "{}  {}",
                            if widget.checked { "[x]" } else { "[ ]" },
                            widget.text
                        )
                    } else {
                        widget.text.clone()
                    };
                    if !text.is_empty() {
                        layer.text(
                            rect.left_center() + Vec2::new(7. * scale, 0.),
                            egui::Align2::LEFT_CENTER,
                            text,
                            egui::FontId::proportional(14. * scale),
                            Color32::WHITE,
                        );
                    }
                }
            },
        );
        let meshes = ctx.tessellate(out.shapes, out.pixels_per_point);
        if meshes.is_empty() {
            return Ok(None);
        }
        let atlas = out
            .textures_delta
            .set
            .into_iter()
            .find(|(id, _)| *id == egui::TextureId::default())
            .context("Widget overlay font atlas was not generated")?
            .1;
        ensure!(
            atlas.pos.is_none(),
            "Widget overlay did not receive a complete atlas"
        );
        let atlas_size = atlas.image.size();
        let colors: Vec<_> = match atlas.image {
            egui::ImageData::Color(img) => img.pixels.iter().copied().collect(),
            egui::ImageData::Font(img) => img.srgba_pixels(None).collect(),
        };
        let mut pixels = vec![[0u8; 4]; w as usize * h as usize];
        for clipped in meshes {
            let egui::epaint::Primitive::Mesh(mesh) = clipped.primitive else {
                continue;
            };
            ensure!(
                mesh.texture_id == egui::TextureId::default(),
                "Unexpected widget overlay texture"
            );
            for indices in mesh.indices.chunks_exact(3) {
                let a = mesh.vertices[indices[0] as usize];
                let b = mesh.vertices[indices[1] as usize];
                let c = mesh.vertices[indices[2] as usize];
                raster(
                    [a, b, c],
                    clipped.clip_rect.intersect(screen),
                    size,
                    atlas_size,
                    &colors,
                    &mut pixels,
                );
            }
        }
        let mut spans = Vec::new();
        for (y, row) in pixels.chunks_exact(w as usize).enumerate() {
            let mut x = 0;
            while x < row.len() {
                let Some(gap) = row[x..].iter().position(|p| p[3] != 0) else {
                    break;
                };
                x += gap;
                let len = row[x..]
                    .iter()
                    .position(|p| p[3] == 0)
                    .unwrap_or(row.len() - x);
                spans.push(((y * w as usize + x) * 4, row[x..x + len].to_vec()));
                x += len;
            }
        }
        Ok((!spans.is_empty()).then_some(Self { size, spans }))
    }

    pub(super) fn composite(&self, pixels: &mut [u8]) -> Result<()> {
        ensure!(
            pixels.len() == self.size[0] as usize * self.size[1] as usize * 4,
            "Widget overlay output size mismatch"
        );
        for (offset, span) in &self.spans {
            for (dst, src) in pixels[*offset..*offset + span.len() * 4]
                .chunks_exact_mut(4)
                .zip(span)
            {
                let a = src[3];
                for i in 0..4 {
                    dst[i] = over(src[i], a, dst[i]);
                }
            }
        }
        Ok(())
    }
}

fn over(src: u8, alpha: u8, dst: u8) -> u8 {
    let remaining = u16::from(255 - alpha);
    src.saturating_add(((u16::from(dst) * remaining + 127) / 255) as u8)
}

fn edge(a: Pos2, b: Pos2, p: Pos2) -> f32 {
    (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)
}

fn owns_edge(a: Pos2, b: Pos2) -> bool {
    a.y < b.y || (a.y == b.y && a.x > b.x)
}

fn raster(
    mut v: [egui::epaint::Vertex; 3],
    clip: Rect,
    size: [u32; 2],
    atlas: [usize; 2],
    texels: &[Color32],
    pixels: &mut [[u8; 4]],
) {
    let mut area = edge(v[0].pos, v[1].pos, v[2].pos);
    if area == 0. {
        return;
    }
    if area < 0. {
        v.swap(1, 2);
        area = -area;
    }
    let [a, b, c] = v.map(|v| v.pos);
    let min_x = a.x.min(b.x).min(c.x).max(clip.min.x).floor().max(0.) as u32;
    let min_y = a.y.min(b.y).min(c.y).max(clip.min.y).floor().max(0.) as u32;
    let max_x = (a.x.max(b.x).max(c.x).min(clip.max.x).ceil() as u32).min(size[0]);
    let max_y = (a.y.max(b.y).max(c.y).min(clip.max.y).ceil() as u32).min(size[1]);
    let inclusive = [owns_edge(b, c), owns_edge(c, a), owns_edge(a, b)];
    let colors = v.map(|v| v.color.to_array());
    for y in min_y..max_y {
        for x in min_x..max_x {
            let p = Pos2::new(x as f32 + 0.5, y as f32 + 0.5);
            if !clip.contains(p) {
                continue;
            }
            let es = [edge(b, c, p), edge(c, a, p), edge(a, b, p)];
            if es
                .iter()
                .zip(inclusive)
                .any(|(&n, inc)| n < 0. || (n == 0. && !inc))
            {
                continue;
            }
            let [r, s, t] = es.map(|n| n / area);
            let u = r * v[0].uv.x + s * v[1].uv.x + t * v[2].uv.x;
            let v = r * v[0].uv.y + s * v[1].uv.y + t * v[2].uv.y;
            let texture = sample_atlas(u, v, atlas, texels);
            let srgba: [u8; 4] = std::array::from_fn(|i| {
                let color = r * f32::from(colors[0][i])
                    + s * f32::from(colors[1][i])
                    + t * f32::from(colors[2][i]);
                (color * texture[i] / 255.).round() as u8
            });
            let dst = &mut pixels[(y * size[0] + x) as usize];
            for i in 0..4 {
                dst[i] = over(srgba[i], srgba[3], dst[i]);
            }
        }
    }
}

fn sample_atlas(u: f32, v: f32, [w, h]: [usize; 2], texels: &[Color32]) -> [f32; 4] {
    let x = (u * w as f32 - 0.5).clamp(0., (w - 1) as f32);
    let y = (v * h as f32 - 0.5).clamp(0., (h - 1) as f32);
    let x0 = x.floor() as usize;
    let y0 = y.floor() as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let tx = x.fract();
    let ty = y.fract();
    let samples = [
        texels[y0 * w + x0],
        texels[y0 * w + x1],
        texels[y1 * w + x0],
        texels[y1 * w + x1],
    ]
    .map(|pixel| pixel.to_array());
    std::array::from_fn(|i| {
        let upper = f32::from(samples[0][i]) * (1. - tx) + f32::from(samples[1][i]) * tx;
        let lower = f32::from(samples[2][i]) * (1. - tx) + f32::from(samples[3][i]) * tx;
        upper * (1. - ty) + lower * ty
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widget_blueprint::{Op, Wire};

    #[test]
    fn overlay_draws_startup_text_and_panel_with_transparent_margins() -> Result<()> {
        let mut doc = WidgetBlueprint::default();
        let id = doc.add_widget(WidgetKind::Panel).unwrap();
        doc.widgets[0].rect = [80., 40., 220., 100.];
        doc.widgets[0].color = [201, 52, 24];
        doc.widgets[0].text.clear();
        let on_start = doc.add_node(Op::OnStart).unwrap();
        let text = doc
            .add_node(Op::SetText {
                widget: Some(id),
                text: "ACT ONE".into(),
            })
            .unwrap();
        doc.connect(Wire {
            from: on_start,
            port: 0,
            to: text,
        })?;
        for (w, h) in [(640u32, 360u32), (360, 640)] {
            let overlay = Overlay::new(&doc, [w, h])?.unwrap();
            let mut pixels = [11, 17, 23, 255].repeat((w * h) as usize);
            overlay.composite(&mut pixels)?;
            assert_eq!(&pixels[..4], &[11, 17, 23, 255]);
            assert!(
                pixels
                    .chunks_exact(4)
                    .filter(|p| *p == [201, 52, 24, 255])
                    .count()
                    > 5000
            );
            assert!(
                pixels
                    .chunks_exact(4)
                    .filter(|p| p[1] > 140 && p[2] > 140)
                    .count()
                    > 8
            );
            assert!(doc.widgets[0].text.is_empty());
        }
        Ok(())
    }
}
