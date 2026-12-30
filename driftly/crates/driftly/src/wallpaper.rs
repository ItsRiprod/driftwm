use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::compositor::Compositor;

const KINDS: [(&str, &str); 3] = [("", "still"), ("static", "still"), ("animated", "moving")];

fn name(path: &Path) -> String {
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().replace('_', " "))
        .unwrap_or_default();
    let mut letters = stem.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

pub fn shaders(wallpapers: &Path) -> Vec<Value> {
    KINDS
        .iter()
        .flat_map(|(folder, kind)| {
            let mut found: Vec<PathBuf> = std::fs::read_dir(wallpapers.join(folder))
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "glsl"))
                .collect();
            found.sort();
            found.into_iter().map(move |path| {
                json!({ "name": name(&path), "path": path.to_string_lossy(), "kind": kind })
            })
        })
        .collect()
}

pub fn list() -> Result<Value, String> {
    Ok(Value::Array(shaders(
        &crate::paths::extras()?.join("wallpapers"),
    )))
}

pub fn write(file: &Path, path: &str) -> Result<String, String> {
    let path = crate::paths::expand(path)?;
    if !Path::new(&path).is_file() {
        return Err(format!("{path} is not a file"));
    }
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)
            .map_err(|e| format!("cannot create {}: {e}", folder.display()))?;
    }
    std::fs::write(file, format!("{path}\n"))
        .map_err(|e| format!("cannot write {}: {e}", file.display()))?;
    Ok(path)
}

pub fn set(path: &str) -> Result<Value, String> {
    let file = crate::paths::wallpaper_file();
    let path = write(&file, path)?;
    Compositor::connect()
        .and_then(|mut compositor| compositor.driftwm(&json!({ "Action": "reload-config" })))
        .map_err(|e| {
            format!(
                "wrote {} but could not reload the config: {e}",
                file.display()
            )
        })?;
    Ok(json!({ "wallpaper": path }))
}

pub fn choose() -> Result<Value, String> {
    let token = format!("driftly{}", std::process::id());
    let folder = crate::paths::expand("~/Pictures").ok();
    match crate::desktop::choose(&token, folder.as_deref(), &crate::desktop::PICTURE)? {
        Some(path) => set(&path),
        None => Ok(json!({ "cancelled": true })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::tests::scratch;

    #[test]
    fn the_shipped_shaders_are_listed_still_ones_first_without_the_textured_ones() {
        let root = scratch("wallpaper-list");
        for file in [
            "dot_grid.glsl",
            "static/dark_sea.glsl",
            "static/blue_drift.glsl",
            "animated/acid_lava.glsl",
            "textured/ripple.glsl",
            "static/readme.txt",
        ] {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        let names: Vec<(String, String)> = shaders(&root)
            .iter()
            .map(|shader| {
                (
                    shader["name"].as_str().unwrap().to_string(),
                    shader["kind"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        let expected = [
            ("Dot grid", "still"),
            ("Blue drift", "still"),
            ("Dark sea", "still"),
            ("Acid lava", "moving"),
        ]
        .map(|(name, kind)| (name.to_string(), kind.to_string()));
        assert_eq!(names, expected);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_wallpaper_file_gets_one_absolute_path_and_a_missing_picture_is_refused() {
        let root = scratch("wallpaper-write");
        let picture = root.join("beach.jpg");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(&picture, "").unwrap();
        let file = root.join("config/driftly/wallpaper");
        let written = write(&file, picture.to_str().unwrap()).unwrap();
        assert_eq!(written, picture.to_str().unwrap());
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            format!("{written}\n")
        );
        assert!(write(&file, root.join("gone.png").to_str().unwrap()).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
