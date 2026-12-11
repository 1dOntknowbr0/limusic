//! The user's own stylesheet: `custom.css` in the app data folder.
//!
//! The SPA asks for it on start and again every time the window regains focus, so editing the
//! file and switching back to Limusic is all it takes to see a change. No file, no effect.

use tauri::{AppHandle, Manager};

fn file(app: &AppHandle) -> Option<std::path::PathBuf> {
    app.path().app_data_dir().ok().map(|d| d.join("custom.css"))
}

/// The stylesheet's text, or an empty string when there is none (or it can't be read).
#[tauri::command]
pub fn custom_css(app: AppHandle) -> String {
    file(&app).and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default()
}

/// Where `custom.css` goes. Creates the folder so the user can drop the file straight in.
#[tauri::command]
pub fn custom_css_path(app: AppHandle) -> Option<String> {
    let p = file(&app)?;
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    Some(p.to_string_lossy().into_owned())
}
