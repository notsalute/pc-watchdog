#![windows_subsystem = "windows"]

mod gdiplus;
mod history;
mod lag;
mod monitor;
mod settings;
mod startup;
mod ui;
mod util;

use util::InstanceLock;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut start_hidden = false;
    let mut takeover = false;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--tray" => start_hidden = true,
            "--takeover" => takeover = true,
            "--install-startup" => {
                let user = iter.next().cloned().unwrap_or_else(startup::current_user);
                std::process::exit(if startup::install(&user).is_ok() { 0 } else { 1 });
            }
            "--remove-startup" => {
                std::process::exit(if startup::remove().is_ok() { 0 } else { 1 });
            }
            _ => {}
        }
    }

    let Some(lock) = InstanceLock::acquire(takeover) else {
        ui::focus_existing_window();
        return;
    };

    util::prefer_efficiency_cores();
    ui::run(start_hidden, lock);
}
