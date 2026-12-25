//! The desktop entry point. Mobile apps load [`stenna_lib`] instead.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    stenna_lib::run();
}
