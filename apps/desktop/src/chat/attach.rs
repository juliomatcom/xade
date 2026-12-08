//! Attaching points the CLI at a file: it expands `@path` and reads what it can, so any size and
//! type may be attached, as long as it is there. Also saves pasted clipboard images.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Pasted images older than this are deleted when a new one is saved.
const KEEP: Duration = Duration::from_secs(7 * 24 * 3600);

/// The note naming the paths that were not attached because they could not be found or reached.
pub fn rejected_message(rejected: &[PathBuf]) -> String {
    let names: Vec<String> = rejected
        .iter()
        .map(|path| {
            path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into(),
            )
        })
        .collect();
    (crate::i18n::t().chat.attach_not_found)(&names.join(", "))
}

/// Saves a pasted clipboard image as a PNG under the temp dir and returns its path.
/// Blocking: encoding a large screenshot takes a while.
pub fn save_pasted_image(image: &egui::ColorImage) -> Result<PathBuf, String> {
    let t = &crate::i18n::t().chat;
    let dir = std::env::temp_dir().join("xade-attachments");
    std::fs::create_dir_all(&dir).map_err(|e| (t.attach_save_failed)(&e.to_string()))?;
    prune(&dir);
    let rgba: Vec<u8> = image
        .pixels
        .iter()
        .flat_map(|c| c.to_srgba_unmultiplied())
        .collect();
    let id = uuid::Uuid::new_v4().simple().to_string();
    let path = dir.join(format!("pasted-{}.png", &id[..8]));
    image::save_buffer_with_format(
        &path,
        &rgba,
        image.size[0] as u32,
        image.size[1] as u32,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .map_err(|e| (t.attach_save_failed)(&e.to_string()))?;
    Ok(path)
}

/// Deletes old pasted images.
fn prune(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .is_some_and(|age| age > KEEP);
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_message_names_each_missing_file() {
        let msg = rejected_message(&["/p/a.mov".into(), "/p/b.zip".into()]);
        assert_eq!(msg, "Not attached, file not found: a.mov, b.zip");
    }

    #[test]
    fn a_pasted_image_is_saved_as_a_readable_png() {
        let pixels = vec![egui::Color32::from_rgb(255, 0, 0); 4 * 3];
        let image = egui::ColorImage {
            size: [4, 3],
            source_size: egui::vec2(4.0, 3.0),
            pixels,
        };
        let path = save_pasted_image(&image).unwrap();
        assert!(path.extension().is_some_and(|e| e == "png"));
        let back = eframe::icon_data::from_png_bytes(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!((back.width, back.height), (4, 3));
        assert_eq!(&back.rgba[..4], &[255, 0, 0, 255]);
        let _ = std::fs::remove_file(&path);
    }
}
