#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod updates;
mod window;
mod workspace;

use tauri::{Manager, RunEvent, Url, WebviewUrl, WebviewWindowBuilder, webview::NewWindowResponse};
use tauri_plugin_deep_link::DeepLinkExt;

fn is_launch_url(url: &Url) -> bool {
    matches!(url.as_str(), "ky-studio://open" | "ky-studio://open/")
}

// WebKit can check navigation before requesting a new window, even for target="_blank".
// Cancel external navigation as soon as the link is handed to the browser.
fn navigate(workspace: &Url, url: &Url, open_external: impl FnOnce(&str)) -> bool {
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return false;
    }
    if url.origin() == workspace.origin() {
        return true;
    }
    open_external(url.as_str());
    false
}

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            // The plugin forwards protocol launches to on_open_url before this callback.
            if !args.get(1).is_some_and(|arg| arg.starts_with("ky-studio:")) {
                window::show(app);
            }
        }))
        .plugin(tauri_plugin_deep_link::init())
        .invoke_handler(tauri::generate_handler![window::set_window_theme])
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            #[cfg(all(debug_assertions, windows))]
            app.deep_link().register_all()?;
            let handle = app.handle().clone();
            app.deep_link().on_open_url(move |event| {
                if event.urls().iter().any(is_launch_url) {
                    window::show(&handle);
                }
            });

            // Cargo copies bundle resources beside the development executable.
            let resources = if tauri::is_dev() {
                std::env::current_exe()?.parent().unwrap().to_owned()
            } else {
                app.path().resource_dir()?
            };
            // Windows would display the application menu inside the main window.
            #[cfg(not(windows))]
            app.set_menu(window::menu(app)?)?;
            let updates = updates::setup(app)?;
            let (service, start_url) = tauri::async_runtime::block_on(workspace::start(
                resources,
                app.path().app_data_dir()?,
                updates.clone(),
            ))?;
            app.manage(service);
            window::setup(app, &start_url)?;
            let entry = WebviewUrl::External(start_url.clone());
            let handle_link = move |url: &Url| {
                navigate(&start_url, url, |link| {
                    if let Err(error) = open::that_detached(link) {
                        eprintln!("Could not open the default browser: {error}");
                    }
                })
            };
            let builder = WebviewWindowBuilder::new(app, "main", entry);
            #[cfg(target_os = "macos")]
            let builder = builder
                .title(&app.package_info().name)
                .hidden_title(true)
                .title_bar_style(tauri::TitleBarStyle::Overlay)
                // Align the native buttons with the 72pt header in desktop.css.
                .traffic_light_position(tauri::LogicalPosition::new(18., 38.));
            #[cfg(not(target_os = "macos"))]
            let builder = builder.title("");
            let _window = builder
                .background_color(window::INITIAL_COLOR)
                .inner_size(1280., 840.)
                .min_inner_size(640., 480.)
                .initialization_script(format!(
                    "window.__SKIFF_DESKTOP__ = '{}';",
                    std::env::consts::OS
                ))
                .disable_drag_drop_handler()
                .on_navigation(handle_link.clone())
                .on_new_window(move |url, _| {
                    handle_link(&url);
                    NewWindowResponse::Deny
                })
                .build()?;
            #[cfg(windows)]
            window::set_caption_color(&_window, window::INITIAL_COLOR)?;
            updates.check_on_startup();
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Could not open the desktop app");
    app.run(|app, event| match event {
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => window::show(app),
        RunEvent::Exit => workspace::shutdown(app),
        _ => {}
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_website_launch_url_restores_the_window() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let scheme = &config["plugins"]["deep-link"]["desktop"]["schemes"][0];
        let launch = Url::parse("ky-studio://open").unwrap();
        assert_eq!(scheme, launch.scheme());
        assert!(is_launch_url(&launch));
        assert!(is_launch_url(&Url::parse("ky-studio://open/").unwrap()));
        for other in [
            "https://open",
            "ky-studio://other",
            "ky-studio://open/file",
            "ky-studio://open?url=https://example.org",
        ] {
            assert!(!is_launch_url(&Url::parse(other).unwrap()));
        }
    }

    #[test]
    fn external_links_open_in_the_browser_and_leave_the_workspace_in_place() {
        let workspace = Url::parse("http://127.0.0.1:49152/desktop/session").unwrap();
        for link in [
            "https://docs.comfy.org/zh/tutorials/flux/flux-2-klein",
            "https://huggingface.co/black-forest-labs/FLUX.2-klein-9B/blob/main/LICENSE.md",
            "https://github.com/microsoft/MoGe?tab=readme#%EF%B8%8F-license",
        ] {
            let mut opened = None;
            assert!(!navigate(&workspace, &Url::parse(link).unwrap(), |url| {
                opened = Some(url.to_owned());
            }));
            assert_eq!(opened.as_deref(), Some(link));
        }
    }

    #[test]
    fn local_routes_stay_in_app_and_other_protocols_are_blocked() {
        let workspace = Url::parse("http://127.0.0.1:49152/desktop/session").unwrap();
        let no_browser = |_: &str| panic!("Unexpected browser launch");
        for path in [
            "/desktop/session",
            "/",
            "/#/create/t2i",
            "/api/assets/1/file",
        ] {
            assert!(navigate(
                &workspace,
                &workspace.join(path).unwrap(),
                no_browser
            ));
        }
        for link in [
            "file:///tmp/index.html",
            "javascript:void(0)",
            "data:text/html,test",
            "about:blank",
            "https://user:password@example.com/",
        ] {
            assert!(!navigate(
                &workspace,
                &Url::parse(link).unwrap(),
                no_browser
            ));
        }
    }
}
