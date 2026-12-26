//! Floating Quick Notes panel persisted locally in `%APPDATA%\MacDock\quick_notes.json`.
//!
//! Create, edit, pin/unpin, and delete short notes right from a hot corner, shortcut (Ctrl+Alt+N),
//! or Settings. Notes never leave the machine.

use serde_json::{json, Value};

use crate::config;
use crate::flyout::{white, Cmd, Content, Ui, ACCENT};
use crate::i18n::t;

const W: f32 = 340.0;
const ID_NEW: u32 = 1;
const ID_PIN: u32 = 100;
const ID_DEL: u32 = 200;
const ID_SEL: u32 = 300;
const MAX_NOTES: usize = 30;
const MAX_LEN: usize = 2000;

#[derive(Clone, Debug)]
struct Note {
    id: u64,
    text: String,
    pinned: bool,
}

fn store_path() -> String {
    format!("{}\\quick_notes.json", config::dir())
}

fn load_notes() -> Vec<Note> {
    let raw = std::fs::read_to_string(store_path()).ok();
    let Some(Value::Array(arr)) = raw.and_then(|s| serde_json::from_str::<Value>(&s).ok()) else {
        return Vec::new();
    };
    arr.into_iter()
        .filter_map(|v| {
            Some(Note {
                id: v.get("id")?.as_u64()?,
                text: v.get("text")?.as_str()?.chars().take(MAX_LEN).collect(),
                pinned: v.get("pinned").and_then(Value::as_bool).unwrap_or(false),
            })
        })
        .take(MAX_NOTES)
        .collect()
}

fn save_notes(notes: &[Note]) {
    let _ = std::fs::create_dir_all(config::dir());
    let arr: Vec<Value> = notes
        .iter()
        .map(|n| json!({ "id": n.id, "text": n.text, "pinned": n.pinned }))
        .collect();
    if let Ok(s) = serde_json::to_string_pretty(&Value::Array(arr)) {
        let _ = std::fs::write(store_path(), s);
    }
}

pub struct QuickNotes {
    notes: Vec<Note>,
    selected: usize,
    next_id: u64,
}

impl QuickNotes {
    pub fn new() -> Self {
        let mut notes = load_notes();
        notes.sort_by_key(|n| (!n.pinned, std::cmp::Reverse(n.id)));
        let next_id = notes.iter().map(|n| n.id).max().unwrap_or(0) + 1;
        Self {
            notes,
            selected: 0,
            next_id,
        }
    }

    fn sort_keep_selected(&mut self) {
        let sel_id = self.notes.get(self.selected).map(|n| n.id);
        self.notes
            .sort_by_key(|n| (!n.pinned, std::cmp::Reverse(n.id)));
        if let Some(id) = sel_id {
            self.selected = self.notes.iter().position(|n| n.id == id).unwrap_or(0);
        } else {
            self.selected = 0;
        }
    }

    fn add_note(&mut self) {
        if self.notes.len() >= MAX_NOTES {
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.notes.insert(
            0,
            Note {
                id,
                text: String::new(),
                pinned: false,
            },
        );
        self.sort_keep_selected();
        self.selected = self.notes.iter().position(|n| n.id == id).unwrap_or(0);
        save_notes(&self.notes);
    }
}

impl Content for QuickNotes {
    fn width(&self) -> f32 {
        W
    }

    fn padding(&self) -> (f32, f32) {
        (16.0, 14.0)
    }

    fn draw(&mut self, ui: &mut Ui) -> f32 {
        let w = ui.w;
        let mut y = 0.0;

        // Header + New Note button
        ui.text_mid(
            0.0,
            12.0,
            t("Quick Notes"),
            14.0,
            600,
            white(0xF5),
            w - 76.0,
        );
        let btn_w = 64.0;
        let btn_x = w - btn_w;
        let hov = ui.hit(ID_NEW, btn_x, 0.0, btn_w, 24.0);
        ui.fill(
            btn_x,
            0.0,
            btn_w,
            24.0,
            6.0,
            if hov {
                (ACCENT.0, ACCENT.1, ACCENT.2, 235)
            } else {
                (ACCENT.0, ACCENT.1, ACCENT.2, 200)
            },
        );
        ui.text_centre(
            btn_x + btn_w / 2.0,
            12.0,
            t("+ New"),
            11.5,
            600,
            white(0xFF),
        );
        y += 32.0;
        ui.divider(y);
        y += 10.0;

        if self.notes.is_empty() {
            y += ui.text_wrap(
                0.0,
                y,
                t("No notes yet. Click + New to jot something down locally."),
                12.0,
                400,
                white(0x88),
                w,
            );
            y += 6.0;
            return y;
        }

        let sel = self.selected.min(self.notes.len() - 1);
        self.selected = sel;

        // Active editor box
        ui.fill(0.0, y, w, 92.0, 9.0, white(0x14));
        ui.outline(
            0.0,
            y,
            w,
            92.0,
            9.0,
            1.0,
            (ACCENT.0, ACCENT.1, ACCENT.2, 0x70),
        );
        let txt = self.notes[sel].text.clone();
        if txt.is_empty() {
            ui.text(
                10.0,
                y + 10.0,
                t("Start typing…"),
                12.0,
                400,
                white(0x55),
                w - 20.0,
            );
        } else {
            ui.text_wrap(10.0, y + 10.0, &txt, 12.0, 400, white(0xEE), w - 20.0);
        }
        y += 98.0;
        ui.text(
            0.0,
            y,
            t("Type to edit · Enter for newline · Esc to close"),
            10.0,
            400,
            white(0x66),
            w,
        );
        y += 18.0;

        // Note list
        let visible = self.notes.len().min(6);
        for i in 0..visible {
            let n = &self.notes[i];
            let rh = 28.0;
            let active = i == sel;
            let hovered = ui.hit(ID_SEL + i as u32, 0.0, y, w - 50.0, rh);
            if active || hovered {
                ui.fill(
                    0.0,
                    y,
                    w,
                    rh,
                    6.0,
                    if active { white(0x22) } else { white(0x10) },
                );
            }
            let preview = n.text.lines().next().unwrap_or("").trim();
            let label = if preview.is_empty() {
                t("Untitled note")
            } else {
                preview
            };
            if n.pinned {
                ui.circle(10.0, y + rh / 2.0, 3.0, (0xFF, 0x9F, 0x0A, 0xFF));
            }
            ui.text_mid(
                if n.pinned { 20.0 } else { 8.0 },
                y + rh / 2.0,
                label,
                11.5,
                if active { 600 } else { 400 },
                white(0xE8),
                w - 72.0,
            );

            // Pin button
            let px = w - 46.0;
            ui.text_centre(
                px + 10.0,
                y + rh / 2.0,
                if n.pinned { "★" } else { "☆" },
                12.0,
                400,
                if n.pinned {
                    (0xFF, 0x9F, 0x0A, 0xFF)
                } else {
                    white(0x70)
                },
            );
            ui.hit(ID_PIN + i as u32, px, y, 20.0, rh);

            // Delete button
            let dx = w - 22.0;
            ui.text_centre(dx + 10.0, y + rh / 2.0, "×", 13.0, 500, white(0x88));
            ui.hit(ID_DEL + i as u32, dx, y, 20.0, rh);

            y += rh + 3.0;
        }
        y
    }

    fn click(&mut self, id: u32, _fx: f32) -> Cmd {
        if id == ID_NEW {
            self.add_note();
        } else if (ID_SEL..ID_SEL + 100).contains(&id) {
            let i = (id - ID_SEL) as usize;
            if i < self.notes.len() {
                self.selected = i;
            }
        } else if (ID_PIN..ID_PIN + 100).contains(&id) {
            let i = (id - ID_PIN) as usize;
            if let Some(n) = self.notes.get_mut(i) {
                n.pinned = !n.pinned;
                self.sort_keep_selected();
                save_notes(&self.notes);
            }
        } else if (ID_DEL..ID_DEL + 100).contains(&id) {
            let i = (id - ID_DEL) as usize;
            if i < self.notes.len() {
                self.notes.remove(i);
                if self.selected >= self.notes.len() && !self.notes.is_empty() {
                    self.selected = self.notes.len() - 1;
                }
                save_notes(&self.notes);
            }
        }
        Cmd::None
    }

    fn char(&mut self, c: char) -> Cmd {
        if self.notes.is_empty() && !c.is_control() {
            self.add_note();
        }
        if let Some(n) = self.notes.get_mut(self.selected) {
            if c == '\u{08}' {
                n.text.pop();
                save_notes(&self.notes);
            } else if c == '\r' || c == '\n' {
                if n.text.chars().count() < MAX_LEN {
                    n.text.push('\n');
                    save_notes(&self.notes);
                }
            } else if !c.is_control() && n.text.chars().count() < MAX_LEN {
                n.text.push(c);
                save_notes(&self.notes);
            }
        }
        Cmd::None
    }

    fn key(&mut self, vk: u32) -> Cmd {
        if vk == 0x1B {
            return Cmd::Close;
        }
        Cmd::None
    }

    fn drag_area(&self, _x: f32, y: f32) -> bool {
        y < 28.0
    }
}
