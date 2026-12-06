use std::ptr::null_mut;

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{IntersectClipRect, SelectClipRgn};

use super::frame::{bandwidth, percent, rect, speed, Frame};
use super::theme::{action_color, color, dp, dpf, problem_color, resource_color, CENTER, LINE, RIGHT, WRAP};
use super::{App, Tab, Target};
use crate::history::LagEvent;
use crate::lag::PROTECTED;
use crate::monitor::Resource;

impl App {
    pub(super) fn draw(&mut self, f: &Frame, client: RECT) {
        self.hits.clear();
        self.clip = client;
        let pad = dp(16);
        let (left, right) = (pad, client.right - pad);

        f.card(rect(left, dp(12), right, dp(48)), color::CARD);
        let tab_width = (right - left - dp(8)) / Tab::ALL.len() as i32;
        for (i, tab) in Tab::ALL.into_iter().enumerate() {
            let x = left + dp(4) + i as i32 * tab_width;
            let r = rect(x, dp(16), x + tab_width, dp(44));
            if tab == self.tab {
                f.canvas.round_rect(&r, dp(8), color::OFF, 255);
            } else if self.hovered(Target::Tab(tab)) {
                f.canvas.round_rect(&r, dp(8), color::CARD_HOVER, 255);
            }
            let ink = if tab == self.tab { color::TEXT } else { color::MUTED };
            f.text(tab.title(), r, self.fonts.small_bold, ink, CENTER);
            self.hit(r, Target::Tab(tab));
        }

        let y = dp(56);
        let (dot, status) = if !self.admin {
            (color::AMBER, "Not running as admin \u{2014} click to fix")
        } else if self.dog.cooling_down() {
            (color::AMBER, "Cooling down after a lag event")
        } else {
            (color::ACCENT, "Watching your PC")
        };
        f.canvas
            .circle((left + dp(6)) as f32, (y + dp(10)) as f32, dpf(4), dot, 255);
        let status_rect = rect(left + dp(16), y, right - dp(110), y + dp(20));
        f.text(
            status,
            status_rect,
            self.fonts.small,
            if self.admin { color::MUTED } else { color::AMBER },
            LINE,
        );
        if !self.admin {
            self.hit(rect(left, y, right - dp(110), y + dp(20)), Target::FixAdmin);
        }
        let (label, ink) = if self.settings.auto_kill {
            ("Auto-kill on", color::ACCENT)
        } else {
            ("Auto-kill off", color::MUTED)
        };
        f.text(
            label,
            rect(right - dp(110), y, right, y + dp(20)),
            self.fonts.small,
            ink,
            RIGHT,
        );

        let top = dp(86);
        self.view_height = client.bottom - top;
        let content = rect(0, top, client.right, client.bottom);
        self.clip = content;
        unsafe { IntersectClipRect(f.hdc, content.left, content.top, content.right, content.bottom) };
        f.canvas.clip(&content);

        let i = self.tab_index();
        let start = top - self.scroll[i];
        let end = match self.tab {
            Tab::Live => self.draw_live(f, left, right, start),
            Tab::History => self.draw_history(f, left, right, start),
            Tab::NeverKill => self.draw_never_kill(f, left, right, start),
            Tab::Settings => self.draw_settings(f, left, right, start),
        };
        self.content_height[i] = end - start + dp(8);

        let total = self.content_height[i];
        if self.tab.scrolls() && total > self.view_height {
            let thumb = (self.view_height * self.view_height / total).max(dp(30));
            let ty = top + (self.view_height - thumb) * self.scroll[i] / (total - self.view_height).max(1);
            f.canvas.round_rect(
                &rect(
                    client.right - dp(7),
                    ty + dp(2),
                    client.right - dp(3),
                    ty + thumb - dp(2),
                ),
                dp(2),
                color::OFF,
                255,
            );
        }

        f.canvas.unclip();
        unsafe { SelectClipRgn(f.hdc, null_mut()) };
        self.clip = client;
    }

    fn draw_live(&mut self, f: &Frame, left: i32, right: i32, mut y: i32) -> i32 {
        let m = self.dog.metrics.clone();
        for r in Resource::ALL {
            let value = m.get(r);
            let limit = self.settings.limit(r);
            let over = limit > 0 && value.is_some_and(|v| v >= f64::from(limit));
            let tint = if over { color::RED } else { resource_color(r) };
            let detail = match r {
                Resource::Cpu => format!("{} threads", self.dog.cores),
                Resource::Ram => format!("{:.1} of {:.0} GB", m.ram_used_gb, m.ram_total_gb),
                Resource::Disk if m.disk_name.is_empty() => "busy time".into(),
                Resource::Disk => format!("drive {}", m.disk_name),
            };
            f.card(rect(left, y, right, y + dp(70)), color::CARD);
            f.canvas.circle(
                (left + dp(18)) as f32,
                (y + dp(17)) as f32,
                dpf(4),
                resource_color(r),
                255,
            );
            f.text(
                r.label(),
                rect(left + dp(28), y + dp(8), left + dp(120), y + dp(26)),
                self.fonts.bold,
                color::SOFT,
                LINE,
            );
            f.text(
                &percent(value),
                rect(left + dp(13), y + dp(21), left + dp(120), y + dp(51)),
                self.fonts.big,
                if over { color::RED } else { color::TEXT },
                LINE,
            );
            f.text(
                &detail,
                rect(left + dp(14), y + dp(51), left + dp(124), y + dp(65)),
                self.fonts.tiny,
                color::MUTED,
                LINE,
            );
            f.graph(
                rect(left + dp(128), y + dp(12), right - dp(14), y + dp(58)),
                &self.dog.graphs[r.index()],
                tint,
                limit,
            );
            y += dp(78);
        }

        let mid = (left + right) / 2;
        let halves = [
            (
                rect(left, y, mid - dp(4), y + dp(58)),
                "DISK SPEED",
                format!("\u{2193} {}   \u{2191} {}", speed(m.disk_read), speed(m.disk_write)),
            ),
            (
                rect(mid + dp(4), y, right, y + dp(58)),
                "NETWORK",
                format!("\u{2193} {}   \u{2191} {}", bandwidth(m.net_down), bandwidth(m.net_up)),
            ),
        ];
        for (r, label, value) in halves {
            f.card(r, color::CARD);
            f.text(
                label,
                rect(r.left + dp(14), y + dp(9), r.right, y + dp(25)),
                self.fonts.tiny,
                color::MUTED,
                LINE,
            );
            f.text(
                &value,
                rect(r.left + dp(14), y + dp(26), r.right - dp(8), y + dp(48)),
                self.fonts.bold,
                color::TEXT,
                LINE,
            );
        }
        y += dp(66);

        f.card(rect(left, y, right, y + dp(100)), color::CARD);
        f.text(
            "USING THE MOST RIGHT NOW",
            rect(left + dp(14), y + dp(9), right, y + dp(25)),
            self.fonts.tiny,
            color::MUTED,
            LINE,
        );
        let rows = [("CPU", color::CPU, 0), ("Disk", color::DISK, 1), ("RAM", color::RAM, 2)];
        let mut ry = y + dp(28);
        for (label, tint, slot) in rows {
            let top = self
                .dog
                .busiest
                .as_ref()
                .map(|b| &b[slot])
                .filter(|t| !t.name.is_empty());
            f.canvas
                .circle((left + dp(18)) as f32, (ry + dp(10)) as f32, dpf(3), tint, 255);
            f.text(
                label,
                rect(left + dp(28), ry, left + dp(70), ry + dp(20)),
                self.fonts.small,
                color::MUTED,
                LINE,
            );
            match top {
                Some(t) => {
                    f.text(
                        &t.name,
                        rect(left + dp(70), ry, right - dp(90), ry + dp(20)),
                        self.fonts.small_bold,
                        color::TEXT,
                        LINE,
                    );
                    f.text(
                        &t.value,
                        rect(right - dp(90), ry, right - dp(14), ry + dp(20)),
                        self.fonts.small_bold,
                        color::SOFT,
                        RIGHT,
                    );
                }
                None => f.text(
                    "measuring...",
                    rect(left + dp(70), ry, right - dp(90), ry + dp(20)),
                    self.fonts.small_bold,
                    color::MUTED,
                    LINE,
                ),
            }
            ry += dp(22);
        }
        y + dp(108)
    }

    fn draw_history(&mut self, f: &Frame, left: i32, right: i32, mut y: i32) -> i32 {
        let count = self.history.events.len();
        let summary = match count {
            0 => "No lag recorded yet".to_string(),
            1 => "1 lag event".to_string(),
            n => format!("{n} lag events"),
        };
        f.text(
            &summary,
            rect(left + dp(2), y, right - dp(80), y + dp(24)),
            self.fonts.small,
            color::MUTED,
            LINE,
        );
        if count > 0 {
            let r = rect(right - dp(64), y, right, y + dp(24));
            let hot = self.hovered(Target::ClearHistory);
            if hot {
                f.canvas.round_rect(&r, dp(8), color::CARD_HOVER, 255);
            }
            f.text(
                "Clear",
                r,
                self.fonts.small_bold,
                if hot { color::RED } else { color::MUTED },
                CENTER,
            );
            self.hit(r, Target::ClearHistory);
        }
        y += dp(32);

        if count == 0 {
            f.card(rect(left, y, right, y + dp(110)), color::CARD);
            f.text(
                "All quiet \u{2014} nothing has lagged your PC.",
                rect(left, y + dp(30), right, y + dp(52)),
                self.fonts.bold,
                color::SOFT,
                CENTER,
            );
            f.text(
                "When CPU, RAM or disk gets pinned, it shows up here",
                rect(left, y + dp(54), right, y + dp(72)),
                self.fonts.small,
                color::MUTED,
                CENTER,
            );
            f.text(
                "with the exe that caused it and why.",
                rect(left, y + dp(72), right, y + dp(90)),
                self.fonts.small,
                color::MUTED,
                CENTER,
            );
            return y + dp(110);
        }

        let width = right - left;
        for index in (0..count).rev() {
            let event: &LagEvent = &self.history.events[index];
            let open = self.expanded == Some(index);
            let details_height = if open {
                f.wrapped_height(&event.details, self.fonts.small, width - dp(28))
            } else {
                0
            };
            let height = dp(58) + if open { details_height + dp(14) } else { 0 };
            let card = rect(left, y, right, y + height);
            f.card(
                card,
                if open || self.hovered(Target::Row(index)) {
                    color::CARD_HOVER
                } else {
                    color::CARD
                },
            );

            let tint = problem_color(&event.problem);
            let badge = event.problem.to_uppercase();
            let badge_rect = rect(
                left + dp(12),
                y + dp(10),
                left + dp(28) + f.width(&badge, self.fonts.tiny),
                y + dp(28),
            );
            f.canvas.round_rect(&badge_rect, dp(9), tint, 40);
            f.text(&badge, badge_rect, self.fonts.tiny, tint, CENTER);
            f.text(
                &event.short_time(),
                rect(right - dp(140), y + dp(10), right - dp(14), y + dp(28)),
                self.fonts.small,
                color::MUTED,
                RIGHT,
            );

            let action_width = f.width(&event.action, self.fonts.small).min(width / 2);
            f.text(
                &event.program,
                rect(left + dp(14), y + dp(32), right - dp(24) - action_width, y + dp(50)),
                self.fonts.bold,
                color::TEXT,
                LINE,
            );
            f.text(
                &event.action,
                rect(right - dp(14) - action_width, y + dp(32), right - dp(14), y + dp(50)),
                self.fonts.small,
                action_color(&event.action),
                RIGHT,
            );

            if open {
                f.divider(left + dp(14), right - dp(14), y + dp(58));
                f.text(
                    &event.details,
                    rect(left + dp(14), y + dp(66), right - dp(14), y + dp(66) + details_height),
                    self.fonts.small,
                    color::SOFT,
                    WRAP,
                );
            }
            self.hit(card, Target::Row(index));
            y += height + dp(8);
        }
        y
    }

    fn draw_never_kill(&mut self, f: &Frame, left: i32, right: i32, mut y: i32) -> i32 {
        let intro = "PC Watchdog will never close these. Add your games, editors, or anything that's supposed to work your PC hard.";
        let intro_height = f.wrapped_height(intro, self.fonts.small, right - left - dp(4));
        f.text(
            intro,
            rect(left + dp(2), y, right, y + intro_height),
            self.fonts.small,
            color::MUTED,
            WRAP,
        );
        y += intro_height + dp(12);

        self.add_button = rect(left, y, right, y + dp(38));
        let fill = if self.hovered(Target::AddProgram) {
            color::ACCENT_HOVER
        } else {
            color::ACCENT
        };
        f.canvas.round_rect(&self.add_button, dp(10), fill, 255);
        f.text(
            "+   Add a program",
            self.add_button,
            self.fonts.bold,
            color::ON_ACCENT,
            CENTER,
        );
        self.hit(self.add_button, Target::AddProgram);
        y += dp(52);

        let names = self.never_kill.names().to_vec();
        f.text(
            &format!("YOUR LIST  \u{00B7}  {}", names.len()),
            rect(left + dp(2), y, right, y + dp(18)),
            self.fonts.tiny,
            color::MUTED,
            LINE,
        );
        y += dp(22);
        if names.is_empty() {
            let r = rect(left, y, right, y + dp(48));
            f.card(r, color::CARD);
            f.text(
                "Nothing yet \u{2014} tap \"Add a program\" to protect one.",
                r,
                self.fonts.small,
                color::MUTED,
                CENTER,
            );
            y += dp(48);
        } else {
            let row = dp(42);
            f.card(rect(left, y, right, y + row * names.len() as i32), color::CARD);
            for (i, name) in names.iter().enumerate() {
                let ry = y + i as i32 * row;
                if i > 0 {
                    f.divider(left + dp(14), right - dp(14), ry);
                }
                f.canvas.circle(
                    (left + dp(20)) as f32,
                    ry as f32 + row as f32 / 2.0,
                    dpf(3),
                    color::ACCENT,
                    255,
                );
                f.text(
                    name,
                    rect(left + dp(32), ry, right - dp(50), ry + row),
                    self.fonts.body,
                    color::TEXT,
                    LINE,
                );
                let x = rect(
                    right - dp(40),
                    ry + (row - dp(26)) / 2,
                    right - dp(14),
                    ry + (row + dp(26)) / 2,
                );
                let hot = self.hovered(Target::Remove(i));
                if hot {
                    f.canvas.circle(
                        (x.left + x.right) as f32 / 2.0,
                        (x.top + x.bottom) as f32 / 2.0,
                        dpf(13),
                        color::RED,
                        40,
                    );
                }
                f.text(
                    "\u{2715}",
                    x,
                    self.fonts.small_bold,
                    if hot { color::RED } else { color::MUTED },
                    CENTER,
                );
                self.hit(x, Target::Remove(i));
            }
            y += row * names.len() as i32;
        }
        y += dp(20);

        f.text(
            "ALWAYS PROTECTED",
            rect(left + dp(2), y, right, y + dp(18)),
            self.fonts.tiny,
            color::MUTED,
            LINE,
        );
        y += dp(22);
        let foreground = if self.settings.protect_foreground {
            "\u{2022}  The app you're using right now (your game)"
        } else {
            "\u{2022}  The app you're using \u{2014} currently OFF in Settings"
        };
        let note = format!(
            "\u{2022}  Everything inside C:\\Windows\n\u{2022}  PC Watchdog itself\n{foreground}\n\u{2022}  These Windows programs:"
        );
        let note_height = f.wrapped_height(&note, self.fonts.small, right - left - dp(28));
        let chip_height = dp(24);
        let (mut cx, mut cy) = (left + dp(14), y + dp(14) + note_height + dp(10));
        let mut chips = Vec::with_capacity(PROTECTED.len());
        for name in PROTECTED {
            let w = f.width(name, self.fonts.tiny) + dp(18);
            if cx + w > right - dp(14) {
                cx = left + dp(14);
                cy += chip_height + dp(6);
            }
            chips.push((rect(cx, cy, cx + w, cy + chip_height), *name));
            cx += w + dp(6);
        }
        let bottom = cy + chip_height + dp(14);
        f.card(rect(left, y, right, bottom), color::CARD);
        f.text(
            &note,
            rect(left + dp(14), y + dp(14), right - dp(14), y + dp(14) + note_height),
            self.fonts.small,
            color::SOFT,
            WRAP,
        );
        for (r, name) in chips {
            f.canvas.round_rect(&r, dp(12), color::CHIP, 255);
            f.text(name, r, self.fonts.tiny, color::MUTED, CENTER);
        }
        bottom + dp(8)
    }

    fn stepper(&mut self, f: &Frame, right: i32, cy: i32, value: &str, minus: Target, plus: Target) {
        let size = dp(24);
        let plus_rect = rect(right - size, cy - size / 2, right, cy + size / 2);
        let value_rect = rect(plus_rect.left - dp(48), plus_rect.top, plus_rect.left, plus_rect.bottom);
        let minus_rect = rect(value_rect.left - size, plus_rect.top, value_rect.left, plus_rect.bottom);
        for (r, label, target) in [(minus_rect, "\u{2212}", minus), (plus_rect, "+", plus)] {
            let fill = if self.hovered(target) { color::OFF } else { color::CHIP };
            f.canvas
                .circle((r.left + r.right) as f32 / 2.0, cy as f32, size as f32 / 2.0, fill, 255);
            f.text(label, r, self.fonts.bold, color::TEXT, CENTER);
            self.hit(r, target);
        }
        f.text(value, value_rect, self.fonts.bold, color::TEXT, CENTER);
    }

    fn draw_settings(&mut self, f: &Frame, left: i32, right: i32, mut y: i32) -> i32 {
        let switches = [
            (
                "Auto-kill the culprit",
                "Off = only record lag in History",
                self.settings.auto_kill,
                Target::AutoKill,
            ),
            (
                "Protect the app I'm using",
                "Never close the window you're in (your game)",
                self.settings.protect_foreground,
                Target::ProtectForeground,
            ),
            (
                "Start with Windows",
                "Runs hidden in the tray, as admin, no prompt",
                self.startup_on,
                Target::Startup,
            ),
        ];
        let row = dp(56);
        f.card(rect(left, y, right, y + row * 3), color::CARD);
        for (i, (title, subtitle, on, target)) in switches.into_iter().enumerate() {
            let ry = y + i as i32 * row;
            let r = rect(left, ry, right, ry + row);
            if self.hovered(target) {
                f.card(r, color::CARD_HOVER);
            }
            if i > 0 {
                f.divider(left + dp(14), right - dp(14), ry);
            }
            f.text(
                title,
                rect(left + dp(14), ry + dp(10), right - dp(70), ry + dp(30)),
                self.fonts.bold,
                color::TEXT,
                LINE,
            );
            f.text(
                subtitle,
                rect(left + dp(14), ry + dp(30), right - dp(70), ry + dp(46)),
                self.fonts.small,
                color::MUTED,
                LINE,
            );
            f.switch(rect(right - dp(54), ry + dp(17), right - dp(14), ry + dp(39)), on);
            self.hit(r, target);
        }
        y += row * 3 + dp(18);

        f.text(
            "LIMITS  \u{00B7}  ACT WHEN IT STAYS THIS HIGH FOR THIS LONG",
            rect(left + dp(2), y, right, y + dp(18)),
            self.fonts.tiny,
            color::MUTED,
            LINE,
        );
        y += dp(22);
        let row = dp(46);
        f.card(rect(left, y, right, y + row * 3), color::CARD);
        for (i, r) in [Resource::Cpu, Resource::Ram, Resource::Disk].into_iter().enumerate() {
            let ry = y + i as i32 * row;
            let cy = ry + row / 2;
            if i > 0 {
                f.divider(left + dp(14), right - dp(14), ry);
            }
            f.canvas
                .circle((left + dp(20)) as f32, cy as f32, dpf(4), resource_color(r), 255);
            f.text(
                r.label(),
                rect(left + dp(32), ry, left + dp(90), ry + row),
                self.fonts.bold,
                color::TEXT,
                LINE,
            );
            let secs = format!("{} s", self.settings.secs(r));
            self.stepper(
                f,
                right - dp(14),
                cy,
                &secs,
                Target::Seconds(r, false),
                Target::Seconds(r, true),
            );
            let limit = match self.settings.limit(r) {
                0 => "Off".to_string(),
                v => format!("{v}%"),
            };
            self.stepper(
                f,
                right - dp(124),
                cy,
                &limit,
                Target::Limit(r, false),
                Target::Limit(r, true),
            );
        }
        y += row * 3 + dp(14);

        let mid = (left + right) / 2;
        let folder = rect(left, y, mid - dp(4), y + dp(36));
        let exit = rect(mid + dp(4), y, right, y + dp(36));
        f.canvas.round_rect(
            &folder,
            dp(10),
            if self.hovered(Target::OpenFolder) {
                color::CARD_HOVER
            } else {
                color::CARD
            },
            255,
        );
        f.canvas.round_rect(
            &exit,
            dp(10),
            if self.hovered(Target::Exit) {
                color::CARD_HOVER
            } else {
                color::CARD
            },
            255,
        );
        f.text("Open data folder", folder, self.fonts.small_bold, color::SOFT, CENTER);
        f.text(
            "Exit PC Watchdog",
            exit,
            self.fonts.small_bold,
            if self.hovered(Target::Exit) {
                color::RED
            } else {
                color::SOFT
            },
            CENTER,
        );
        self.hit(folder, Target::OpenFolder);
        self.hit(exit, Target::Exit);
        y + dp(44)
    }
}
