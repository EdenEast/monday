//! The desktop entry point. Mobile apps load [`monday_lib`] instead.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    monday_lib::run();
}
