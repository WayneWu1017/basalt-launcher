use tauri::{WebviewUrl, WebviewWindowBuilder};

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title("Basalt Launcher")
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running");
}
