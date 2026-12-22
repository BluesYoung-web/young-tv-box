//! Runs the Rust application directly on the machine's native backend.

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as platform;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn main() -> impl std::process::Termination {
    env_logger::init();
    #[cfg(target_os = "macos")]
    platform::set_components(young_tv_player::register);
    let root = platform::Root::of::<nsh_app_young_tv_box::App>()
        .tokens(nsh_base::tokens_of(Some(include_str!("../theme.json"))).expect("valid theme"))
        .appearance(nsh_core::platform::Appearance::Dark);
    platform::run_app(
        platform::AppSource::Rust(root),
        platform::AppOptions {
            title: "Young TV Box".to_owned(),
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            app_id: "com.example.youngtvbox".to_owned(),
            size: (1280, 820),
            ..Default::default()
        },
    )
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
compile_error!(
    "Run this binary on macOS, Windows or Linux; use the TSX entry with nsh run for iOS and Android."
);
