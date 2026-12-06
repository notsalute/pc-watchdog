# pc-watchdog

Small Windows tray app for finding out what's making my PC lag. It graphs CPU, RAM, disk and
network, and when one of them stays maxed out for a few seconds it writes down which exe did it
and why. If you let it, it kills that exe too.

## Building

    cargo build --release

Output is `target/release/watchdog.exe`. Works with either the MSVC or GNU toolchain.

Or open `pc-watchdog.slnx` in Visual Studio 2022 (17.13+) and build from there. It just calls cargo,
so you still need Rust installed, plus the C++ desktop workload for the project type.

The manifest asks for admin, so you get a UAC prompt when you open it yourself. Without admin it
can't see or close half the processes on the system. Turning on "Start with Windows" in settings
adds a scheduled task that starts it in the tray at login with admin and no prompt.

## What it won't kill

- anything under `C:\Windows` and a short list of core Windows processes
- whatever window you have focused (so it doesn't close your game); you can turn this off
- anything you add on the "Never kill" tab

It also skips cases where the load is spread across a bunch of programs instead of one.

## Files

Everything lives next to the exe:

- `settings.ini`: limits and toggles. Defaults are 95% CPU for 10s, 95% RAM for 5s, 95% disk for 5s
- `ignore.txt`: the never-kill list, one exe name per line
- `history.txt`: every lag event with the cause

All of it can be changed from inside the app, so you shouldn't need to edit these by hand.
