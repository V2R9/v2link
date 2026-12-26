#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod app;
mod boost;
mod debug;
mod engine;
mod flow;
mod logic;
mod measure;
mod pages;
mod tray;
mod ui;
mod watch;
mod win;

use engine::{sys, sysproxy, timer};
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect(); if engine::chrome::is_launch(&args) { return engine::chrome::run(); } if !engine::instance::only(&args) { return; } sys::log(format!("V2Link {} starting (admin: {}) {}", sys::VERSION, sys::is_admin(), args.join(" "))); sysproxy::recover();
    unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED); }
    win::create("V2Link").unwrap(); app::start(); tray::add(); if let Ok(p) = std::env::var("V2LINK_DEBUG_PORT") { if let Ok(p) = p.parse() { debug::start(p); } }
    if !args.iter().any(|a| a == "--minimized") { win::first_show(); }
    sys::go(app::begin); timer::every("beat", 1000, app::beat); timer::every("warm", 30_000, || { flow::warm(false); 30_000 }); win::run(); engine::core::stop();
}
