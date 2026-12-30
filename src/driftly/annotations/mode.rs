use driftly_core::protocol::{Event, MAX_HINT, SelectMode, split_mode_key};
use smithay::input::keyboard::{Keysym, ModifiersState, keysyms, xkb};

use crate::state::DriftWm;
use driftwm::config::{KeyCombo, ModKey, Modifiers, parse_key_combo};

pub struct ModeKey {
    pub combo: KeyCombo,
    pub spec: String,
}

fn named(key: &str) -> String {
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(only), None) if !only.is_ascii_alphanumeric() => {
            xkb::keysym_get_name(xkb::utf32_to_keysym(u32::from(only)))
        }
        _ => key.to_string(),
    }
}

pub fn parse(specs: &[String]) -> Result<Vec<ModeKey>, String> {
    specs
        .iter()
        .map(|spec| {
            let (modifiers, key) = split_mode_key(spec);
            let combo = match modifiers {
                "" => named(key),
                modifiers => format!("{modifiers}+{}", named(key)),
            };
            let mut combo = parse_key_combo(&combo, ModKey::Super)
                .map_err(|e| format!("keys: '{spec}': {e}"))?;
            if combo.modifiers.logo {
                return Err(format!(
                    "keys: '{spec}': a key with Super is not a mode key"
                ));
            }
            combo.normalize();
            Ok(ModeKey {
                combo,
                spec: spec.clone(),
            })
        })
        .collect()
}

pub fn lookup<'a>(
    keys: &'a [ModeKey],
    modifiers: &ModifiersState,
    sym: Keysym,
    raw: Option<Keysym>,
) -> Option<&'a str> {
    let held = Modifiers::from_state(modifiers);
    let shifted = raw.filter(|raw| *raw != sym);
    let folded = |sym: Keysym| {
        let mut combo = KeyCombo {
            modifiers: Modifiers::default(),
            sym,
        };
        combo.normalize();
        combo.sym
    };
    let new_symbol = shifted.is_some_and(|raw| folded(raw) != folded(sym));
    let mut tries = vec![(held.clone(), sym)];
    if held.shift && new_symbol {
        tries.push((
            Modifiers {
                shift: false,
                ..held.clone()
            },
            sym,
        ));
    }
    tries.extend(shifted.map(|raw| (held, raw)));
    tries.into_iter().find_map(|(modifiers, sym)| {
        let mut combo = KeyCombo { modifiers, sym };
        combo.normalize();
        keys.iter()
            .find(|key| key.combo == combo)
            .map(|key| key.spec.as_str())
    })
}

impl DriftWm {
    pub(crate) fn set_annotation_mode(&mut self, pen: Option<String>) -> Result<(), String> {
        if pen.is_some() && self.annotations.subscribers.is_empty() {
            return Err("nothing is subscribed to receive the mode's keys".into());
        }
        if pen
            .as_ref()
            .is_some_and(|pen| pen.chars().count() > MAX_HINT)
        {
            return Err(format!("the pen label is at most {MAX_HINT} characters"));
        }
        if pen.is_none() {
            self.cancel_annotation_pick();
        }
        self.annotations.mode = pen;
        self.mark_all_dirty();
        Ok(())
    }

    pub(crate) fn end_annotation_mode(&mut self) {
        if self.annotations.mode.take().is_none() {
            return;
        }
        self.cancel_annotation_pick();
        self.mark_all_dirty();
        if !self.annotations.subscribers.is_empty() {
            self.emit_annotation(&Event::ModeEnded);
        }
    }

    fn mode_owns_keyboard(&self) -> bool {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return false;
        };
        keyboard
            .current_focus()
            .is_none_or(|focus| self.window_for_surface(&focus.0).is_some())
    }

    fn holds_mod(&self, modifiers: &ModifiersState) -> bool {
        modifiers.logo
            || match self.config.mod_key {
                ModKey::Super => false,
                ModKey::Alt => modifiers.alt,
                ModKey::Mod3 => modifiers.iso_level5_shift,
            }
    }

    pub(super) fn annotation_mode_key(
        &mut self,
        modifiers: &ModifiersState,
        sym: Keysym,
        raw: Option<Keysym>,
    ) -> bool {
        if self.annotations.mode.is_none()
            || sym.is_modifier_key()
            || self.holds_mod(modifiers)
            || !self.mode_owns_keyboard()
        {
            return false;
        }
        if sym.raw() == keysyms::KEY_Escape {
            if self.annotations.selected.is_empty() {
                self.end_annotation_mode();
            } else {
                self.annotations.selected.clear();
                self.annotations.drop_chrome();
                self.mark_all_dirty();
                self.emit_annotation(&Event::Selected {
                    ids: Vec::new(),
                    mode: SelectMode::Replace,
                });
            }
            return true;
        }
        if let Some(key) = lookup(&self.annotations.keys, modifiers, sym, raw) {
            let key = key.to_string();
            self.emit_annotation(&Event::ModeKey { key });
        }
        true
    }

    pub(crate) fn annotation_mode_chip(&self) -> Option<String> {
        let annotations = &self.annotations;
        let pen = annotations.mode.as_ref()?;
        let tool = annotations
            .pick
            .as_ref()
            .map(|pick| pick.pick.tool.as_str())
            .filter(|tool| !tool.is_empty());
        let parts = ["Whiteboard"]
            .into_iter()
            .chain(tool)
            .chain(Some(pen.as_str()).filter(|pen| !pen.is_empty()))
            .chain(annotations.locked.then_some("locked"))
            .chain(annotations.hidden.then_some("hidden"));
        Some(parts.collect::<Vec<_>>().join("  ·  "))
    }
}
