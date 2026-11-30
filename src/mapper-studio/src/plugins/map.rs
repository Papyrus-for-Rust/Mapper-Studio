use super::{MapMonument, MapPath, MapSnapshot, PathKind, SNAPSHOT_VERSION};
use papyrus_terrain::content;
use std::{
    fs::File,
    io::Read,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

/// Reads the map through Mapper's bounded Rust map reader.
pub fn map_snapshot(path: &Path, cancel: &AtomicBool) -> Result<MapSnapshot, String> {
    snapshot_from_file(File::open(path).map_err(|error| error.to_string())?, cancel)
}

pub fn snapshot_from_file(mut file: File, cancel: &AtomicBool) -> Result<MapSnapshot, String> {
    let mut bytes = Vec::new();
    let mut input = (&mut file).take(content::MAX_SOURCE as u64 + 1);
    let mut block = [0; 32 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("Plugin cancelled".into());
        }
        let count = input.read(&mut block).map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&block[..count]);
    }
    let map = content::read_map(&bytes, || cancel.load(Ordering::Relaxed))?;
    Ok(MapSnapshot {
        schema: SNAPSHOT_VERSION,
        size: map.size,
        seeds: Default::default(),
        required_missing: None,
        monuments: map
            .prefabs
            .into_iter()
            .filter(|prefab| prefab.category.eq_ignore_ascii_case("Monument"))
            .map(|prefab| MapMonument {
                name: None,
                prefab_path: None,
                prefab_id: Some(prefab.id),
                position: [prefab.position.x, prefab.position.y, prefab.position.z],
                yaw: prefab.rotation.y,
            })
            .collect(),
        paths: map
            .paths
            .into_iter()
            .map(|path| {
                let kind = match path.name.split_ascii_whitespace().next() {
                    Some("Road") if path.hierarchy == 2 => PathKind::Trail,
                    Some("Road") => PathKind::Road,
                    Some("Trail") => PathKind::Trail,
                    Some("Rail") => PathKind::Rail,
                    Some("River") => PathKind::River,
                    _ => PathKind::Other,
                };
                MapPath {
                    name: path.name,
                    kind,
                    controls: path
                        .nodes
                        .into_iter()
                        .map(|point| [point.x, point.z])
                        .collect(),
                }
            })
            .collect(),
    })
}
