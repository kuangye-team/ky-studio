use tauri::{
    App, AppHandle, Manager, Theme, Url, WebviewWindow, ipc::CapabilityBuilder, window::Color,
};

pub const INITIAL_COLOR: Color = Color(0xfb, 0xf8, 0xf1, 255);

pub fn setup(app: &App, workspace: &Url) -> tauri::Result<()> {
    // Only the workspace served on this launch's loopback port needs window access.
    let capability = CapabilityBuilder::new("workspace-window")
        .window("main")
        .local(false)
        .remote(workspace.origin().ascii_serialization())
        .permission("allow-set-window-theme")
        .permission("core:event:allow-listen")
        .permission("core:event:allow-unlisten")
        .permission("core:window:allow-hide")
        .permission("core:window:allow-destroy");
    #[cfg(target_os = "macos")]
    let capability = capability
        .permission("core:window:allow-start-dragging")
        .permission("core:window:allow-internal-toggle-maximize")
        .permission("core:window:allow-is-fullscreen");
    app.add_capability(capability)?;
    #[cfg(windows)]
    install_tray(app)?;
    Ok(())
}

pub fn show(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

// The native Quit item terminates the process without requesting a window close.
// Route it through the same confirmation as the window's close button.
#[cfg(not(windows))]
pub fn menu(app: &App) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    let menu = tauri::menu::Menu::default(app.handle())?;
    #[cfg(target_os = "macos")]
    if let Some(submenu) = menu.items()?.first().and_then(|item| item.as_submenu())
        && let Some(quit) = submenu
            .items()?
            .last()
            .and_then(|item| item.as_predefined_menuitem())
    {
        let request =
            tauri::menu::MenuItem::with_id(app, "request-quit", quit.text()?, true, Some("Cmd+Q"))?;
        submenu.remove(quit)?;
        submenu.append(&request)?;
        app.on_menu_event(|app, event| {
            if event.id() == "request-quit" {
                show(app);
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.close();
                }
            }
        });
    }
    Ok(menu)
}

#[cfg(windows)]
fn install_tray(app: &App) -> tauri::Result<()> {
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    TrayIconBuilder::new()
        .icon(tauri::include_image!("icons/32x32.png"))
        .tooltip(&app.package_info().name)
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                show(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

#[tauri::command]
pub fn set_window_theme(window: WebviewWindow, scheme: Theme, color: Color) -> tauri::Result<()> {
    window.set_theme(Some(scheme))?;
    window.set_background_color(Some(color))?;
    #[cfg(windows)]
    set_caption_color(&window, color)?;
    Ok(())
}

#[cfg(any(windows, test))]
fn color_ref(color: Color) -> u32 {
    u32::from_le_bytes([color.0, color.1, color.2, 0])
}

#[cfg(windows)]
pub fn set_caption_color(window: &WebviewWindow, color: Color) -> tauri::Result<()> {
    use windows::Win32::{
        Foundation::COLORREF,
        Graphics::Dwm::{DWMWA_CAPTION_COLOR, DwmSetWindowAttribute},
    };
    let hwnd = window.hwnd()?;
    let value = COLORREF(color_ref(color));
    // Windows 11 draws the caption separately. Earlier versions keep the system theme.
    // SAFETY: DWM reads one COLORREF synchronously from this live window.
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR,
            (&value as *const COLORREF).cast(),
            std::mem::size_of::<COLORREF>() as u32,
        )
    };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_caption_uses_bgr_without_alpha() {
        assert_eq!(color_ref(INITIAL_COLOR), 0x00f1_f8fb);
        let moon: Color = serde_json::from_str(r##""#070f1f""##).unwrap();
        assert_eq!(color_ref(moon), 0x001f_0f07);
    }
}
