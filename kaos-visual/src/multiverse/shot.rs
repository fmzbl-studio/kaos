//! A headless rasteriser for tests that want to show a person what the
//! window would: every triangle egui tessellates, filled with its vertex
//! colours and the font atlas's coverage, over the ground. Set
//! `KAOS_SKY_SHOTS` to a directory for the tests that write PNGs.

use eframe::egui;

use crate::theme::Ink;

/// The font atlas as egui last sent it, and every image texture (icons, the
/// logo) by its id.
#[derive(Default)]
pub(crate) struct Atlas(
    Option<(usize, usize, Vec<f32>)>,
    std::collections::HashMap<egui::TextureId, (usize, usize, Vec<egui::Color32>)>,
);

impl Atlas {
    /// Take whatever part of the font atlas this frame sent.
    pub(crate) fn absorb(&mut self, output: &egui::FullOutput) {
        for (id, delta) in &output.textures_delta.set {
            if let egui::ImageData::Color(image) = &delta.image {
                if delta.pos.is_none() {
                    let [iw, ih] = image.size;
                    self.1.insert(*id, (iw, ih, image.pixels.clone()));
                }
            }
            if let egui::ImageData::Font(font) = &delta.image {
                let [fw, fh] = font.size;
                match (&mut self.0, delta.pos) {
                    (Some((w, _, data)), Some([x, y])) => {
                        for row in 0..fh {
                            for col in 0..fw {
                                data[(y + row) * *w + x + col] = font.pixels[row * fw + col];
                            }
                        }
                    }
                    _ => self.0 = Some((fw, fh, font.pixels.clone())),
                }
            }
        }
    }
}

/// Every triangle egui tessellated, filled with its vertex colours and the
/// font atlas's coverage, over the ground: the plainest rasteriser there
/// is, so a test can show a person what the window would.
pub(crate) fn rasterise(
    ctx: &egui::Context,
    output: egui::FullOutput,
    ink: Ink,
    atlas: &Atlas,
) -> resvg::tiny_skia::Pixmap {
    let screen = ctx.screen_rect();
    let (w, h) = (screen.width() as usize, screen.height() as usize);
    let meshes = ctx.tessellate(output.shapes, 1.0);
    let ground = [ink.ground.r(), ink.ground.g(), ink.ground.b()].map(|c| c as f32 / 255.0);
    let mut canvas = vec![ground; w * h];
    let (aw, ah, data) = atlas.0.as_ref().expect("fonts arrived");
    for clipped in meshes {
        let egui::epaint::Primitive::Mesh(mesh) = clipped.primitive else {
            continue;
        };
        let clip = clipped.clip_rect;
        let font = mesh.texture_id == egui::TextureId::default();
        for tri in mesh.indices.chunks(3) {
            let v = [0, 1, 2].map(|k| &mesh.vertices[tri[k] as usize]);
            let xs = v.map(|v| v.pos.x);
            let ys = v.map(|v| v.pos.y);
            let lo_x = xs
                .iter()
                .copied()
                .fold(f32::MAX, f32::min)
                .max(clip.left())
                .max(0.0);
            let hi_x = xs
                .iter()
                .copied()
                .fold(f32::MIN, f32::max)
                .min(clip.right())
                .min(w as f32 - 1.0);
            let lo_y = ys
                .iter()
                .copied()
                .fold(f32::MAX, f32::min)
                .max(clip.top())
                .max(0.0);
            let hi_y = ys
                .iter()
                .copied()
                .fold(f32::MIN, f32::max)
                .min(clip.bottom())
                .min(h as f32 - 1.0);
            if hi_x < lo_x || hi_y < lo_y {
                continue;
            }
            let area = (xs[1] - xs[0]) * (ys[2] - ys[0]) - (xs[2] - xs[0]) * (ys[1] - ys[0]);
            if area.abs() < 1e-6 {
                continue;
            }
            for y in lo_y as usize..=hi_y as usize {
                for x in lo_x as usize..=hi_x as usize {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let w0 = ((xs[1] - px) * (ys[2] - py) - (xs[2] - px) * (ys[1] - py)) / area;
                    let w1 = ((xs[2] - px) * (ys[0] - py) - (xs[0] - px) * (ys[2] - py)) / area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                        continue;
                    }
                    let weights = [w0, w1, w2];
                    let mut c = [0.0f32; 4];
                    for (k, weight) in weights.into_iter().enumerate() {
                        for (ch, value) in v[k].color.to_array().into_iter().enumerate() {
                            c[ch] += value as f32 / 255.0 * weight;
                        }
                    }
                    if !font {
                        if let Some((iw, ih, pixels)) = atlas.1.get(&mesh.texture_id) {
                            let u: f32 = (0..3).map(|k| v[k].uv.x * weights[k]).sum();
                            let t: f32 = (0..3).map(|k| v[k].uv.y * weights[k]).sum();
                            let tx = ((u * *iw as f32) as usize).min(iw - 1);
                            let ty = ((t * *ih as f32) as usize).min(ih - 1);
                            let texel = pixels[ty * iw + tx].to_array();
                            for (channel, value) in c.iter_mut().zip(texel) {
                                *channel *= value as f32 / 255.0;
                            }
                        }
                    }
                    if font {
                        let u: f32 = (0..3).map(|k| v[k].uv.x * weights[k]).sum();
                        let t: f32 = (0..3).map(|k| v[k].uv.y * weights[k]).sum();
                        let tx = ((u * *aw as f32) as usize).min(aw - 1);
                        let ty = ((t * *ah as f32) as usize).min(ah - 1);
                        let coverage = data[ty * aw + tx].powf(0.55);
                        for channel in &mut c {
                            *channel *= coverage;
                        }
                    }
                    let out = &mut canvas[y * w + x];
                    for k in 0..3 {
                        out[k] = c[k] + out[k] * (1.0 - c[3]);
                    }
                }
            }
        }
    }
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
    for (n, px) in pixmap.pixels_mut().iter_mut().enumerate() {
        let [r, g, b] = canvas[n].map(|c| (c.clamp(0.0, 1.0) * 255.0) as u8);
        *px = resvg::tiny_skia::PremultipliedColorU8::from_rgba(r, g, b, 255).unwrap();
    }
    pixmap
}
