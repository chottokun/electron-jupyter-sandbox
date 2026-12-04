mod config;
mod contents;
mod server;

fn main() {
    let paths = config::RuntimePaths::resolve().expect("failed to resolve paths");
    let app_cfg = config::load_config(&paths);
    let (port, handle) = server::start(paths, app_cfg).expect("failed to start HTTP server");
    let url = format!("http://127.0.0.1:{port}/lab/index.html");
    println!("EJS_SERVER_URL=http://127.0.0.1:{port}");

    if std::env::var("EJS_SERVER_ONLY").as_deref() == Ok("1") {
        handle.join().expect("server thread panicked");
        return;
    }

    tauri::Builder::default()
        .setup(move |app| {
            let parsed = tauri::Url::parse(&url)?;
            tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::External(parsed))
                .title("JupyterLite (Tauri Spike)")
                .inner_size(1280.0, 800.0)
                .initialization_script(
                    "window.ElectronApp = window.ElectronApp || { isElectron: false, isTauriSpike: true };",
                )
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
