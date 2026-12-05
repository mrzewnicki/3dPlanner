//! Runtime binary `.glb` loader for `apps/web` (native + `wasm32-unknown-unknown`).
//!
//! Registers an in-memory `generated://` Bevy asset source backed by `MemoryAssetReader`,
//! downloads validated `.glb` files from `/api/assets/{*key}` asynchronously, and extracts
//! ready-to-spawn `(Handle<Mesh>, Handle<StandardMaterial>, Transform)` parts from `bevy::gltf::Gltf`.

use bevy::asset::io::{
    AssetSourceBuilder,
    memory::{Dir, MemoryAssetReader},
};
use bevy::gltf::{Gltf, GltfMaterial, GltfMesh, GltfNode};
use bevy::prelude::*;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::workspace::Workspace;

#[derive(Debug, Clone)]
pub struct LoadedGlbPart {
    pub mesh: Handle<Mesh>,
    pub material: Handle<StandardMaterial>,
    pub local_transform: Transform,
}

#[derive(Debug, Clone)]
pub enum GlbLoadState {
    Downloading,
    Parsing(Handle<Gltf>),
    Ready {
        #[allow(dead_code)]
        gltf_handle: Handle<Gltf>,
        parts: Vec<LoadedGlbPart>,
    },
    #[allow(dead_code)]
    Failed(String),
}

enum DownloadOutcome {
    Bytes { key: String, bytes: Vec<u8> },
    Error { key: String, error: String },
}

#[derive(Resource, Clone)]
pub struct GeneratedGlbCache {
    memory_dir: Dir,
    states: HashMap<String, GlbLoadState>,
    inbox: Arc<Mutex<Vec<DownloadOutcome>>>,
}

impl GeneratedGlbCache {
    pub fn new(memory_dir: Dir) -> Self {
        Self {
            memory_dir,
            states: HashMap::new(),
            inbox: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn get_state(&self, raw_key: &str) -> Option<&GlbLoadState> {
        let key = sanitize_key(raw_key);
        self.states.get(&key)
    }

    /// Ensure an asynchronous download + Bevy glTF load has been started for `raw_key`.
    pub fn ensure_requested(&mut self, raw_key: &str, server_url: &str) {
        let key = sanitize_key(raw_key);
        if key.is_empty() || self.states.contains_key(&key) {
            return;
        }
        self.states.insert(key.clone(), GlbLoadState::Downloading);
        let url = format!("{}/api/assets/{}", server_url.trim_end_matches('/'), key);
        spawn_glb_download(key, url, Arc::clone(&self.inbox));
    }

    /// Force reload of a key (e.g. when the user re-scales an asset during preview/approval).
    pub fn invalidate(&mut self, raw_key: &str) {
        let key = sanitize_key(raw_key);
        self.states.remove(&key);
    }

    /// Insert raw GLB bytes directly into the in-memory asset source (used by tests or local cache).
    #[allow(dead_code)]
    pub fn insert_bytes_directly(
        &mut self,
        raw_key: &str,
        bytes: Vec<u8>,
        asset_server: &AssetServer,
    ) {
        let key = sanitize_key(raw_key);
        self.memory_dir.insert_asset(Path::new(&key), bytes);
        let handle: Handle<Gltf> = asset_server.load(format!("generated://{key}"));
        self.states.insert(key, GlbLoadState::Parsing(handle));
    }
}

/// Register the `generated://` `MemoryAssetReader` source on `App` BEFORE `DefaultPlugins`.
pub fn register_generated_glb_source(app: &mut App) -> GeneratedGlbCache {
    let dir = Dir::default();
    let reader_dir = dir.clone();
    app.register_asset_source(
        "generated",
        AssetSourceBuilder::new(move || {
            Box::new(MemoryAssetReader {
                root: reader_dir.clone(),
            })
        }),
    );
    GeneratedGlbCache::new(dir)
}

fn sanitize_key(raw: &str) -> String {
    raw.trim()
        .trim_start_matches('/')
        .trim_start_matches("api/assets/")
        .replace('\\', "/")
}

#[cfg(not(target_arch = "wasm32"))]
fn spawn_glb_download(key: String, url: String, inbox: Arc<Mutex<Vec<DownloadOutcome>>>) {
    std::thread::spawn(move || {
        let outcome = match ureq::get(&url).call() {
            Ok(resp) => {
                use std::io::Read;
                let mut buf = Vec::new();
                match resp
                    .into_reader()
                    .take(64 * 1024 * 1024)
                    .read_to_end(&mut buf)
                {
                    Ok(_) if buf.len() >= 20 && &buf[0..4] == b"glTF" => {
                        DownloadOutcome::Bytes { key, bytes: buf }
                    }
                    Ok(_) => DownloadOutcome::Error {
                        key,
                        error: "downloaded payload is not a valid binary GLB".into(),
                    },
                    Err(e) => DownloadOutcome::Error {
                        key,
                        error: format!("failed reading GLB stream: {e}"),
                    },
                }
            }
            Err(ureq::Error::Status(code, _)) => DownloadOutcome::Error {
                key,
                error: format!("HTTP {code} fetching GLB"),
            },
            Err(e) => DownloadOutcome::Error {
                key,
                error: format!("network error fetching GLB: {e}"),
            },
        };
        if let Ok(mut guard) = inbox.lock() {
            guard.push(outcome);
        }
    });
}

#[cfg(target_arch = "wasm32")]
fn spawn_glb_download(key: String, url: String, inbox: Arc<Mutex<Vec<DownloadOutcome>>>) {
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::{JsFuture, spawn_local};
    use web_sys::{Request, RequestInit, RequestMode, Response};

    spawn_local(async move {
        let result: Result<Vec<u8>, String> = async {
            let init = RequestInit::new();
            init.set_method("GET");
            init.set_mode(RequestMode::Cors);
            let req = Request::new_with_str_and_init(&url, &init).map_err(|e| format!("{e:?}"))?;
            let win = web_sys::window().ok_or_else(|| "no window".to_string())?;
            let resp_val = JsFuture::from(win.fetch_with_request(&req))
                .await
                .map_err(|e| format!("{e:?}"))?;
            let resp: Response = resp_val
                .dyn_into()
                .map_err(|_| "Response cast failed".to_string())?;
            if !resp.ok() {
                return Err(format!("HTTP {}", resp.status()));
            }
            let ab_promise = resp.array_buffer().map_err(|e| format!("{e:?}"))?;
            let ab = JsFuture::from(ab_promise)
                .await
                .map_err(|e| format!("{e:?}"))?;
            let bytes = js_sys::Uint8Array::new(&ab).to_vec();
            if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
                return Err("payload is not a valid binary GLB".into());
            }
            Ok(bytes)
        }
        .await;

        let outcome = match result {
            Ok(bytes) => DownloadOutcome::Bytes { key, bytes },
            Err(error) => DownloadOutcome::Error { key, error },
        };
        if let Ok(mut guard) = inbox.lock() {
            guard.push(outcome);
        }
    });
}

/// Bevy `Update` system advancing downloaded `.glb` buffers into ready `LoadedGlbPart`s.
#[allow(clippy::too_many_arguments)]
pub fn poll_glb_asset_loads_system(
    mut cache: ResMut<GeneratedGlbCache>,
    asset_server: Res<AssetServer>,
    gltf_assets: Res<Assets<Gltf>>,
    gltf_meshes: Res<Assets<GltfMesh>>,
    gltf_nodes: Res<Assets<GltfNode>>,
    gltf_materials: Res<Assets<GltfMaterial>>,
    mut std_materials: ResMut<Assets<StandardMaterial>>,
    mut workspace: ResMut<Workspace>,
) {
    let drained: Vec<DownloadOutcome> = cache
        .inbox
        .lock()
        .map(|mut g| std::mem::take(&mut *g))
        .unwrap_or_default();

    let mut changed = false;

    for item in drained {
        match item {
            DownloadOutcome::Bytes { key, bytes } => {
                cache.memory_dir.insert_asset(Path::new(&key), bytes);
                let handle: Handle<Gltf> = asset_server.load(format!("generated://{key}"));
                cache.states.insert(key, GlbLoadState::Parsing(handle));
            }
            DownloadOutcome::Error { key, error } => {
                bevy::log::warn!("GLB asset `{key}` failed to load: {error}");
                cache.states.insert(key, GlbLoadState::Failed(error));
                changed = true;
            }
        }
    }

    let parsing_keys: Vec<(String, Handle<Gltf>)> = cache
        .states
        .iter()
        .filter_map(|(k, st)| match st {
            GlbLoadState::Parsing(h) => Some((k.clone(), h.clone())),
            _ => None,
        })
        .collect();

    for (key, handle) in parsing_keys {
        if let Some(load_state) = asset_server.get_load_state(&handle)
            && load_state.is_failed()
        {
            cache.states.insert(
                key,
                GlbLoadState::Failed("Bevy GltfLoader failed parsing GLB".into()),
            );
            changed = true;
            continue;
        }

        let Some(gltf) = gltf_assets.get(&handle) else {
            continue;
        };

        if let Some(parts) = extract_gltf_parts(
            gltf,
            &gltf_meshes,
            &gltf_nodes,
            &gltf_materials,
            &mut std_materials,
        ) {
            cache.states.insert(
                key,
                GlbLoadState::Ready {
                    gltf_handle: handle,
                    parts,
                },
            );
            changed = true;
        }
    }

    if changed {
        workspace.mark_furniture_mesh_dirty();
    }
}

fn extract_gltf_parts(
    gltf: &Gltf,
    gltf_meshes: &Assets<GltfMesh>,
    gltf_nodes: &Assets<GltfNode>,
    gltf_materials: &Assets<GltfMaterial>,
    std_materials: &mut Assets<StandardMaterial>,
) -> Option<Vec<LoadedGlbPart>> {
    // Ensure all GltfMesh subassets are ready.
    for mh in &gltf.meshes {
        if gltf_meshes.get(mh).is_none() {
            return None;
        }
    }
    for mat_h in &gltf.materials {
        if gltf_materials.get(mat_h).is_none() {
            return None;
        }
    }

    let mut converted_mats: HashMap<AssetId<GltfMaterial>, Handle<StandardMaterial>> =
        HashMap::new();
    let default_mat = std_materials.add(StandardMaterial {
        base_color: Color::srgb(0.82, 0.80, 0.77),
        perceptual_roughness: 0.75,
        metallic: 0.05,
        ..default()
    });

    let mut parts = Vec::new();

    // If nodes are present and loaded, respect node transforms; otherwise iterate gltf.meshes directly.
    let all_nodes_loaded =
        !gltf.nodes.is_empty() && gltf.nodes.iter().all(|nh| gltf_nodes.get(nh).is_some());

    if all_nodes_loaded {
        // Identify root nodes (nodes not referenced as a child of another node).
        let mut child_ids = std::collections::HashSet::new();
        for nh in &gltf.nodes {
            if let Some(n) = gltf_nodes.get(nh) {
                for ch in &n.children {
                    child_ids.insert(ch.id());
                }
            }
        }
        for nh in &gltf.nodes {
            if !child_ids.contains(&nh.id())
                && let Some(root_node) = gltf_nodes.get(nh)
            {
                collect_node_parts(
                    root_node,
                    Transform::IDENTITY,
                    gltf_nodes,
                    gltf_meshes,
                    gltf_materials,
                    std_materials,
                    &mut converted_mats,
                    &default_mat,
                    &mut parts,
                );
            }
        }
    }

    if parts.is_empty() {
        for mh in &gltf.meshes {
            if let Some(gmesh) = gltf_meshes.get(mh) {
                for prim in &gmesh.primitives {
                    let mat_handle = resolve_std_material(
                        prim.material.as_ref(),
                        gltf_materials,
                        std_materials,
                        &mut converted_mats,
                        &default_mat,
                    );
                    parts.push(LoadedGlbPart {
                        mesh: prim.mesh.clone(),
                        material: mat_handle,
                        local_transform: Transform::IDENTITY,
                    });
                }
            }
        }
    }

    Some(parts)
}

#[allow(clippy::too_many_arguments)]
fn collect_node_parts(
    node: &GltfNode,
    parent_tf: Transform,
    gltf_nodes: &Assets<GltfNode>,
    gltf_meshes: &Assets<GltfMesh>,
    gltf_materials: &Assets<GltfMaterial>,
    std_materials: &mut Assets<StandardMaterial>,
    converted_mats: &mut HashMap<AssetId<GltfMaterial>, Handle<StandardMaterial>>,
    default_mat: &Handle<StandardMaterial>,
    out: &mut Vec<LoadedGlbPart>,
) {
    let world_tf = parent_tf * node.transform;
    if let Some(mh) = &node.mesh
        && let Some(gmesh) = gltf_meshes.get(mh)
    {
        for prim in &gmesh.primitives {
            let mat_handle = resolve_std_material(
                prim.material.as_ref(),
                gltf_materials,
                std_materials,
                converted_mats,
                default_mat,
            );
            out.push(LoadedGlbPart {
                mesh: prim.mesh.clone(),
                material: mat_handle,
                local_transform: world_tf,
            });
        }
    }
    for ch in &node.children {
        if let Some(child_node) = gltf_nodes.get(ch) {
            collect_node_parts(
                child_node,
                world_tf,
                gltf_nodes,
                gltf_meshes,
                gltf_materials,
                std_materials,
                converted_mats,
                default_mat,
                out,
            );
        }
    }
}

fn resolve_std_material(
    gltf_mat_handle: Option<&Handle<GltfMaterial>>,
    gltf_materials: &Assets<GltfMaterial>,
    std_materials: &mut Assets<StandardMaterial>,
    converted_mats: &mut HashMap<AssetId<GltfMaterial>, Handle<StandardMaterial>>,
    default_mat: &Handle<StandardMaterial>,
) -> Handle<StandardMaterial> {
    let Some(h) = gltf_mat_handle else {
        return default_mat.clone();
    };
    if let Some(existing) = converted_mats.get(&h.id()) {
        return existing.clone();
    }
    let Some(gm) = gltf_materials.get(h) else {
        return default_mat.clone();
    };
    let std_mat = StandardMaterial {
        base_color: gm.base_color,
        base_color_channel: gm.base_color_channel.clone(),
        base_color_texture: gm.base_color_texture.clone(),
        emissive: gm.emissive,
        emissive_channel: gm.emissive_channel.clone(),
        emissive_texture: gm.emissive_texture.clone(),
        perceptual_roughness: gm.perceptual_roughness.clamp(0.45, 1.0),
        metallic: gm.metallic.clamp(0.0, 0.25),
        metallic_roughness_channel: gm.metallic_roughness_channel.clone(),
        metallic_roughness_texture: gm.metallic_roughness_texture.clone(),
        reflectance: gm.reflectance.clamp(0.15, 0.45),
        normal_map_channel: gm.normal_map_channel.clone(),
        normal_map_texture: gm.normal_map_texture.clone(),
        occlusion_channel: gm.occlusion_channel.clone(),
        occlusion_texture: gm.occlusion_texture.clone(),
        double_sided: true,
        cull_mode: None,
        unlit: gm.unlit,
        alpha_mode: gm.alpha_mode,
        uv_transform: gm.uv_transform,
        ..default()
    };
    let created = std_materials.add(std_mat);
    converted_mats.insert(h.id(), created.clone());
    created
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    fn minimal_glb_fixture() -> Vec<u8> {
        const PNG_1X1: &[u8] = &[
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H',
            b'D', b'R', 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00,
            0x00, 0x90, 0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, b'I', b'D', b'A', b'T', 0x78,
            0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0xC9, 0xFE, 0x92,
            0xEF, 0x00, 0x00, 0x00, 0x00, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82,
        ];
        let positions: [[f32; 3]; 3] = [[-0.5, 0.0, 0.0], [0.5, 0.0, 0.0], [0.0, 0.8, 0.0]];
        let normals: [[f32; 3]; 3] = [[0.0, 0.0, 1.0]; 3];
        let uvs: [[f32; 2]; 3] = [[0.0, 0.0], [1.0, 0.0], [0.5, 1.0]];
        let indices: [u16; 3] = [0, 1, 2];

        let mut bin = Vec::new();
        let off_pos = bin.len();
        for p in positions {
            for c in p {
                bin.extend_from_slice(&c.to_le_bytes());
            }
        }
        let len_pos = bin.len() - off_pos;
        let off_norm = bin.len();
        for n in normals {
            for c in n {
                bin.extend_from_slice(&c.to_le_bytes());
            }
        }
        let len_norm = bin.len() - off_norm;
        let off_uv = bin.len();
        for u in uvs {
            for c in u {
                bin.extend_from_slice(&c.to_le_bytes());
            }
        }
        let len_uv = bin.len() - off_uv;
        let off_idx = bin.len();
        for i in indices {
            bin.extend_from_slice(&i.to_le_bytes());
        }
        let len_idx = bin.len() - off_idx;
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let off_png = bin.len();
        bin.extend_from_slice(PNG_1X1);
        let len_png = PNG_1X1.len();
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }

        let json_val = serde_json::json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": [{ "mesh": 0 }],
            "materials": [{
                "pbrMetallicRoughness": {
                    "baseColorTexture": { "index": 0 },
                    "metallicFactor": 0.05,
                    "roughnessFactor": 0.8
                }
            }],
            "textures": [{ "source": 0 }],
            "images": [{ "bufferView": 4, "mimeType": "image/png" }],
            "meshes": [{
                "primitives": [{
                    "attributes": { "POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2 },
                    "indices": 3,
                    "material": 0
                }]
            }],
            "bufferViews": [
                { "buffer": 0, "byteOffset": off_pos, "byteLength": len_pos, "target": 34962 },
                { "buffer": 0, "byteOffset": off_norm, "byteLength": len_norm, "target": 34962 },
                { "buffer": 0, "byteOffset": off_uv, "byteLength": len_uv, "target": 34962 },
                { "buffer": 0, "byteOffset": off_idx, "byteLength": len_idx, "target": 34963 },
                { "buffer": 0, "byteOffset": off_png, "byteLength": len_png }
            ],
            "accessors": [
                { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [-0.5, 0.0, 0.0], "max": [0.5, 0.8, 0.0] },
                { "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3" },
                { "bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2" },
                { "bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR" }
            ],
            "buffers": [{ "byteLength": bin.len() }]
        });
        let mut jb = serde_json::to_vec(&json_val).unwrap();
        while !jb.len().is_multiple_of(4) {
            jb.push(b' ');
        }
        let total = 12 + 8 + jb.len() + 8 + bin.len();
        let mut glb = Vec::with_capacity(total);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2_u32.to_le_bytes());
        glb.extend_from_slice(&(total as u32).to_le_bytes());
        glb.extend_from_slice(&(jb.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4E4F534A_u32.to_le_bytes());
        glb.extend_from_slice(&jb);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004E4942_u32.to_le_bytes());
        glb.extend_from_slice(&bin);
        glb
    }

    #[test]
    fn headless_bevy_memory_asset_reader_loads_generated_glb() {
        let mut app = App::new();
        let cache = register_generated_glb_source(&mut app);
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            ImagePlugin::default(),
            bevy::world_serialization::WorldSerializationPlugin,
            bevy::scene::ScenePlugin,
            bevy::gltf::GltfPlugin::default(),
        ))
        .init_asset::<Mesh>()
        .init_asset::<StandardMaterial>()
        .init_asset::<bevy::mesh::skinning::SkinnedMeshInverseBindposes>()
        .init_asset::<bevy::animation::AnimationClip>()
        .init_resource::<Workspace>()
        .insert_resource(cache)
        .add_systems(Update, poll_glb_asset_loads_system);

        app.finish();
        app.cleanup();

        // Also load real GPU-generated GLB from Phase 1 PoC if present on disk!
        let poc_glb = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join(".cache")
            .join("poc_out")
            .join("job0.glb");
        let glb_bytes = if poc_glb.is_file() {
            std::fs::read(&poc_glb).unwrap()
        } else {
            minimal_glb_fixture()
        };

        {
            let asset_server = app.world().resource::<AssetServer>().clone();
            let mut c = app.world_mut().resource_mut::<GeneratedGlbCache>();
            c.insert_bytes_directly(
                "furniture-assets/test/optimized-model.glb",
                glb_bytes,
                &asset_server,
            );
        }

        let start = Instant::now();
        let mut loaded_parts = 0;
        while start.elapsed() < Duration::from_secs(10) {
            app.update();
            let c = app.world().resource::<GeneratedGlbCache>();
            if let Some(GlbLoadState::Ready { parts, .. }) =
                c.get_state("furniture-assets/test/optimized-model.glb")
            {
                loaded_parts = parts.len();
                break;
            }
            if let Some(GlbLoadState::Failed(err)) =
                c.get_state("furniture-assets/test/optimized-model.glb")
            {
                panic!("Bevy GltfLoader failed: {err}");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            loaded_parts >= 1,
            "expected at least 1 loaded GLB mesh part"
        );
    }
}
