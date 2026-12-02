// A GUI app on Windows: no console window behind it. `xade::run` re-attaches the parent shell's.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() -> Result<(), Box<dyn std::error::Error>> {
    xade::run()
}
