// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if std::env::args().any(|a| a == "--spawn-daemon") {
        desktop_lib::spawn_daemon_headless();
        return;
    }

    // Avoid WebKitGTK GBM/DMA-BUF blank-window & protocol crash on Linux Wayland + NVIDIA.
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none()
            && std::env::var_os("WAYLAND_DISPLAY").is_some()
            && std::path::Path::new("/proc/driver/nvidia/version").exists()
        {
            unsafe {
                std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
            }
        }
    }

    desktop_lib::run()
}
