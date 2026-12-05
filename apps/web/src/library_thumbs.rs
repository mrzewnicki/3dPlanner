//! Furniture-library thumbnails: server PNG for imports, CPU isometric preview for procedural meshes.

use bevy::prelude::*;
use bevy_egui::egui;
use furniture::{FurnitureDefinition, FurnitureGenerator, GeometrySpec};
use geometry::MeshData;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const THUMB_PX: u32 = 96;

#[derive(Clone)]
enum ThumbState {
    Loading,
    Ready(egui::TextureHandle),
    Failed,
}

enum ThumbInbox {
    Bytes { def_id: String, bytes: Vec<u8> },
    Error { def_id: String },
}

#[derive(Resource)]
pub struct LibraryThumbCache {
    by_id: HashMap<String, ThumbState>,
    inbox: Arc<Mutex<Vec<ThumbInbox>>>,
}

impl Default for LibraryThumbCache {
    fn default() -> Self {
        Self {
            by_id: HashMap::new(),
            inbox: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

impl LibraryThumbCache {
    pub fn texture(&self, def_id: &str) -> Option<&egui::TextureHandle> {
        match self.by_id.get(def_id) {
            Some(ThumbState::Ready(tex)) => Some(tex),
            _ => None,
        }
    }

    pub fn is_loading(&self, def_id: &str) -> bool {
        matches!(self.by_id.get(def_id), Some(ThumbState::Loading))
    }

    /// Ensure a thumbnail exists (or is loading) for `def`. Call from UI with egui `Context`.
    pub fn ensure(
        &mut self,
        ctx: &egui::Context,
        def: &FurnitureDefinition,
        server_url: &str,
    ) {
        if self.by_id.contains_key(&def.id) {
            return;
        }

        match &def.geometry {
            GeometrySpec::ImportedModel {
                thumbnail_path,
                ..
            } => {
                let url = resolve_thumb_url(def, thumbnail_path.as_deref(), server_url);
                if let Some(url) = url {
                    self.by_id.insert(def.id.clone(), ThumbState::Loading);
                    spawn_thumb_download(def.id.clone(), url, Arc::clone(&self.inbox));
                } else {
                    // No remote thumb — fall back to a solid category swatch.
                    let tex = ctx.load_texture(
                        format!("lib_thumb_swatch_{}", def.id),
                        category_swatch(def),
                        Default::default(),
                    );
                    self.by_id.insert(def.id.clone(), ThumbState::Ready(tex));
                }
            }
            _ => {
                let image = render_procedural_thumb(def);
                let tex = ctx.load_texture(
                    format!("lib_thumb_{}", def.id),
                    image,
                    Default::default(),
                );
                self.by_id.insert(def.id.clone(), ThumbState::Ready(tex));
            }
        }
    }

    /// Apply finished downloads into egui textures (call once per frame from UI).
    pub fn drain_inbox(&mut self, ctx: &egui::Context) {
        let drained: Vec<ThumbInbox> = self
            .inbox
            .lock()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_default();

        for item in drained {
            match item {
                ThumbInbox::Bytes { def_id, bytes } => match decode_thumb_png(&bytes) {
                    Ok(image) => {
                        let tex = ctx.load_texture(
                            format!("lib_thumb_{def_id}"),
                            image,
                            Default::default(),
                        );
                        self.by_id.insert(def_id, ThumbState::Ready(tex));
                    }
                    Err(_) => {
                        self.by_id.insert(def_id, ThumbState::Failed);
                    }
                },
                ThumbInbox::Error { def_id } => {
                    self.by_id.insert(def_id, ThumbState::Failed);
                }
            }
        }
    }

    /// Drop cached thumbs when a catalog entry is removed so a re-add can reload.
    pub fn invalidate(&mut self, def_id: &str) {
        self.by_id.remove(def_id);
    }
}

fn resolve_thumb_url(
    def: &FurnitureDefinition,
    thumbnail_path: Option<&str>,
    server_url: &str,
) -> Option<String> {
    let base = server_url.trim_end_matches('/');
    if let Some(path) = thumbnail_path.filter(|p| !p.is_empty()) {
        let key = path
            .trim_start_matches('/')
            .trim_start_matches("api/assets/");
        return Some(format!("{base}/api/assets/{key}"));
    }
    def.image_urls.first().map(|u| {
        if u.starts_with("http://") || u.starts_with("https://") {
            u.clone()
        } else if u.starts_with('/') {
            format!("{base}{u}")
        } else {
            format!("{base}/api/assets/{u}")
        }
    })
}

fn decode_thumb_png(bytes: &[u8]) -> Result<egui::ColorImage, String> {
    let dyn_img = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    let rgba = dyn_img
        .resize_exact(
            THUMB_PX,
            THUMB_PX,
            image::imageops::FilterType::Triangle,
        )
        .into_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        size,
        rgba.as_raw(),
    ))
}

fn category_swatch(def: &FurnitureDefinition) -> egui::ColorImage {
    let [r, g, b] = def
        .materials
        .first()
        .map(|m| m.color)
        .unwrap_or([0.55, 0.58, 0.62]);
    let color = egui::Color32::from_rgb(
        (r * 255.0) as u8,
        (g * 255.0) as u8,
        (b * 255.0) as u8,
    );
    let n = (THUMB_PX as usize) * (THUMB_PX as usize);
    egui::ColorImage::new([THUMB_PX as usize, THUMB_PX as usize], vec![color; n])
}

/// Soft isometric raster of a procedural furniture mesh for library cards.
fn render_procedural_thumb(def: &FurnitureDefinition) -> egui::ColorImage {
    let mesh = FurnitureGenerator::generate_sized_with_frame(def, def.dimensions, false)
        .unwrap_or_else(|_| MeshData::new());
    if mesh.is_empty() {
        return category_swatch(def);
    }

    let base = def
        .materials
        .first()
        .map(|m| m.color)
        .unwrap_or([0.62, 0.58, 0.52]);
    let accent = def
        .materials
        .get(1)
        .map(|m| m.color)
        .unwrap_or([base[0] * 0.75, base[1] * 0.75, base[2] * 0.75]);

    let size = THUMB_PX as usize;
    let mut pixels = vec![35u8, 37, 40, 255]
        .into_iter()
        .cycle()
        .take(size * size * 4)
        .collect::<Vec<_>>();
    let mut zbuf = vec![f32::INFINITY; size * size];

    // Isometric-ish view: look from (+X,+Y,+Z).
    let project = |p: [f32; 3]| -> (f32, f32, f32) {
        let x = p[0];
        let y = p[1];
        let z = p[2];
        let sx = (x - z) * 0.72;
        let sy = y * 0.92 + (x + z) * 0.36;
        let depth = x + z + y * 0.35;
        (sx, sy, depth)
    };

    let mut min_sx = f32::INFINITY;
    let mut max_sx = f32::NEG_INFINITY;
    let mut min_sy = f32::INFINITY;
    let mut max_sy = f32::NEG_INFINITY;
    for p in &mesh.positions {
        let (sx, sy, _) = project(*p);
        min_sx = min_sx.min(sx);
        max_sx = max_sx.max(sx);
        min_sy = min_sy.min(sy);
        max_sy = max_sy.max(sy);
    }
    let span = (max_sx - min_sx).max(max_sy - min_sy).max(1e-4);
    let pad = 0.12;
    let scale = (THUMB_PX as f32) * (1.0 - 2.0 * pad) / span;
    let cx = (min_sx + max_sx) * 0.5;
    let cy = (min_sy + max_sy) * 0.5;
    let mid = (THUMB_PX as f32) * 0.5;

    let to_px = |sx: f32, sy: f32| -> (f32, f32) {
        (
            mid + (sx - cx) * scale,
            mid - (sy - cy) * scale, // flip Y for image space
        )
    };

    let light = glam::Vec3::new(0.45, 0.85, 0.35).normalize();

    for tri in mesh.indices.chunks_exact(3) {
        let i0 = tri[0] as usize;
        let i1 = tri[1] as usize;
        let i2 = tri[2] as usize;
        if i0 >= mesh.positions.len() || i1 >= mesh.positions.len() || i2 >= mesh.positions.len() {
            continue;
        }
        let p0 = mesh.positions[i0];
        let p1 = mesh.positions[i1];
        let p2 = mesh.positions[i2];
        let (sx0, sy0, d0) = project(p0);
        let (sx1, sy1, d1) = project(p1);
        let (sx2, sy2, d2) = project(p2);
        let (x0, y0) = to_px(sx0, sy0);
        let (x1, y1) = to_px(sx1, sy1);
        let (x2, y2) = to_px(sx2, sy2);

        let n = if i0 < mesh.normals.len() {
            let n = mesh.normals[i0];
            glam::Vec3::new(n[0], n[1], n[2]).normalize_or_zero()
        } else {
            glam::Vec3::Y
        };
        let ndot = n.dot(light).clamp(0.0, 1.0);
        let shade = 0.28 + 0.72 * ndot;
        // Mix base/accent by height so multi-material pieces read more clearly.
        let elev = ((p0[1] + p1[1] + p2[1]) / 3.0) / def.dimensions.y.max(1e-4);
        let mat = [
            base[0] * (1.0 - elev) + accent[0] * elev,
            base[1] * (1.0 - elev) + accent[1] * elev,
            base[2] * (1.0 - elev) + accent[2] * elev,
        ];
        let r = ((mat[0] * shade) * 255.0).clamp(0.0, 255.0) as u8;
        let g = ((mat[1] * shade) * 255.0).clamp(0.0, 255.0) as u8;
        let b = ((mat[2] * shade) * 255.0).clamp(0.0, 255.0) as u8;

        fill_triangle(
            &mut pixels,
            &mut zbuf,
            size,
            (x0, y0, d0),
            (x1, y1, d1),
            (x2, y2, d2),
            [r, g, b],
        );
    }

    egui::ColorImage::from_rgba_unmultiplied([size, size], &pixels)
}

fn fill_triangle(
    pixels: &mut [u8],
    zbuf: &mut [f32],
    size: usize,
    a: (f32, f32, f32),
    b: (f32, f32, f32),
    c: (f32, f32, f32),
    rgb: [u8; 3],
) {
    let min_x = a.0.min(b.0).min(c.0).floor().max(0.0) as i32;
    let max_x = a.0.max(b.0).max(c.0).ceil().min((size - 1) as f32) as i32;
    let min_y = a.1.min(b.1).min(c.1).floor().max(0.0) as i32;
    let max_y = a.1.max(b.1).max(c.1).ceil().min((size - 1) as f32) as i32;
    if min_x > max_x || min_y > max_y {
        return;
    }

    let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    if area.abs() < 1e-8 {
        return;
    }

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            // Barycentric weights for vertices A, B, C.
            let ba = ((b.0 - px) * (c.1 - py) - (b.1 - py) * (c.0 - px)) / area;
            let bb = ((c.0 - px) * (a.1 - py) - (c.1 - py) * (a.0 - px)) / area;
            let bc = 1.0 - ba - bb;
            if ba < 0.0 || bb < 0.0 || bc < 0.0 {
                continue;
            }
            let depth = ba * a.2 + bb * b.2 + bc * c.2;
            let idx = y as usize * size + x as usize;
            if depth >= zbuf[idx] {
                continue;
            }
            zbuf[idx] = depth;
            let o = idx * 4;
            pixels[o] = rgb[0];
            pixels[o + 1] = rgb[1];
            pixels[o + 2] = rgb[2];
            pixels[o + 3] = 255;
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn spawn_thumb_download(def_id: String, url: String, inbox: Arc<Mutex<Vec<ThumbInbox>>>) {
    std::thread::spawn(move || {
        let outcome = match ureq::get(&url).call() {
            Ok(resp) => {
                use std::io::Read;
                let mut buf = Vec::new();
                match resp.into_reader().take(8 * 1024 * 1024).read_to_end(&mut buf) {
                    Ok(_) if !buf.is_empty() => ThumbInbox::Bytes { def_id, bytes: buf },
                    _ => ThumbInbox::Error { def_id },
                }
            }
            Err(_) => ThumbInbox::Error { def_id },
        };
        if let Ok(mut g) = inbox.lock() {
            g.push(outcome);
        }
    });
}

#[cfg(target_arch = "wasm32")]
fn spawn_thumb_download(def_id: String, url: String, inbox: Arc<Mutex<Vec<ThumbInbox>>>) {
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::{JsFuture, spawn_local};
    use web_sys::{Request, RequestInit, RequestMode, Response};

    spawn_local(async move {
        let result: Result<Vec<u8>, ()> = async {
            let init = RequestInit::new();
            init.set_method("GET");
            init.set_mode(RequestMode::Cors);
            let req = Request::new_with_str_and_init(&url, &init).map_err(|_| ())?;
            let win = web_sys::window().ok_or(())?;
            let resp_val = JsFuture::from(win.fetch_with_request(&req))
                .await
                .map_err(|_| ())?;
            let resp: Response = resp_val.dyn_into().map_err(|_| ())?;
            if !resp.ok() {
                return Err(());
            }
            let ab = JsFuture::from(resp.array_buffer().map_err(|_| ())?)
                .await
                .map_err(|_| ())?;
            Ok(js_sys::Uint8Array::new(&ab).to_vec())
        }
        .await;

        let outcome = match result {
            Ok(bytes) if !bytes.is_empty() => ThumbInbox::Bytes { def_id, bytes },
            _ => ThumbInbox::Error { def_id },
        };
        if let Ok(mut g) = inbox.lock() {
            g.push(outcome);
        }
    });
}
