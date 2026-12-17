// SPDX-License-Identifier: GPL-3.0-only
//! DrawPlus style layers: every top-level object sits on one of 32
//! layers, kept in bits 8 to 12 of its object type word as DrawPlus does,
//! so DrawPlus sees the same layers. Layers can be hidden or locked.
//!
//! DrawPlus keeps layer names in its settings object, whose format is not
//! published, so drawplus stores names, the hidden and locked flags and
//! the current layer in an object of its own (type [`NAMES_KIND`]),
//! which other programs skip as an unknown object.

use crate::drawfile::{Bbox, Drawing, Object, Opaque};

/// Number of layers.
pub const COUNT: u8 = 32;
/// Object type of the layer names object. Not registered with RISC OS
/// Open; chosen to stay clear of the documented types.
pub const NAMES_KIND: u32 = 0x4C;

const HIDDEN: u8 = 1;
const LOCKED: u8 = 2;

/// What is known about one layer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layer {
    pub name: Option<String>,
    pub hidden: bool,
    pub locked: bool,
}

/// All layers and the one new objects go on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layers {
    pub current: u8,
    layers: Vec<Layer>,
}

impl Default for Layers {
    fn default() -> Self {
        Layers {
            current: 0,
            layers: vec![Layer::default(); usize::from(COUNT)],
        }
    }
}

impl Layers {
    /// The layers as stored in `d`, all plain if it has no names object.
    pub fn from_drawing(d: &Drawing) -> Layers {
        let mut layers = Layers::default();
        let Some(data) = d.objects.iter().find_map(names_data) else {
            return layers;
        };
        layers.current = data.first().copied().unwrap_or(0) % COUNT;
        let mut at = 1;
        while at + 2 <= data.len() && data[at] < COUNT {
            let (n, flags) = (data[at], data[at + 1]);
            let rest = &data[at + 2..];
            let len = rest.iter().position(|&b| b == 0).unwrap_or(rest.len());
            let name: String = rest[..len].iter().map(|&b| char::from(b)).collect();
            layers.layers[usize::from(n)] = Layer {
                name: (!name.is_empty()).then_some(name),
                hidden: flags & HIDDEN != 0,
                locked: flags & LOCKED != 0,
            };
            at += 2 + len + 1;
        }
        layers
    }

    /// Writes the layers into `d`'s names object, adding one after the
    /// font table and options when there is something to keep; returns
    /// where it was added.
    pub fn store(&self, d: &mut Drawing) -> Option<usize> {
        let data = self.to_bytes();
        let existing = d.objects.iter_mut().find_map(|o| match o {
            Object::Opaque(o) if o.kind == NAMES_KIND => Some(o),
            _ => None,
        });
        if let Some(o) = existing {
            o.data = data;
            return None;
        }
        if *self == Layers::default() {
            return None;
        }
        let at = d
            .objects
            .iter()
            .position(|o| !matches!(o, Object::FontTable(_)) && crate::edit::selectable(o))
            .unwrap_or(d.objects.len());
        d.objects.insert(
            at,
            Object::Opaque(Opaque {
                high: 0,
                kind: NAMES_KIND,
                bbox: Bbox::default(),
                data,
            }),
        );
        Some(at)
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut data = vec![self.current];
        for (n, l) in self.layers.iter().enumerate() {
            if *l == Layer::default() {
                continue;
            }
            let hidden = if l.hidden { HIDDEN } else { 0 };
            let locked = if l.locked { LOCKED } else { 0 };
            let flags = hidden | locked;
            data.extend_from_slice(&[n as u8, flags]);
            let name = l.name.as_deref().unwrap_or_default();
            data.extend(name.chars().map(|c| c as u32 as u8));
            data.push(0);
        }
        data.push(0xFF);
        data
    }

    pub fn get(&self, n: u8) -> &Layer {
        &self.layers[usize::from(n % COUNT)]
    }

    pub fn get_mut(&mut self, n: u8) -> &mut Layer {
        &mut self.layers[usize::from(n % COUNT)]
    }

    /// The name shown for layer `n`.
    pub fn name(&self, n: u8) -> String {
        self.get(n)
            .name
            .clone()
            .unwrap_or_else(|| format!("Layer {n}"))
    }

    /// One bit per hidden layer.
    pub fn hidden_mask(&self) -> u32 {
        (0..COUNT)
            .filter(|&n| self.get(n).hidden)
            .fold(0, |m, n| m | 1 << n)
    }

    /// Whether objects on layer `n` can be picked: shown and not locked.
    pub fn usable(&self, n: u8) -> bool {
        let l = self.get(n);
        !l.hidden && !l.locked
    }

    /// Layers worth listing in a menu: named, changed, current or used by
    /// an object of `d`, in order.
    pub fn listed(&self, d: &Drawing) -> Vec<u8> {
        (0..COUNT)
            .filter(|&n| {
                n == self.current
                    || *self.get(n) != Layer::default()
                    || d.objects
                        .iter()
                        .any(|o| crate::edit::selectable(o) && o.layer() == n)
            })
            .collect()
    }

    /// The first layer that is neither listed nor in use.
    pub fn free(&self, d: &Drawing) -> Option<u8> {
        let listed = self.listed(d);
        (0..COUNT).find(|n| !listed.contains(n))
    }
}

fn names_data(o: &Object) -> Option<&[u8]> {
    match o {
        Object::Opaque(o) if o.kind == NAMES_KIND => Some(&o.data),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawfile::{self, FontTable};

    #[test]
    fn names_and_flags_survive_saving() {
        let mut layers = Layers {
            current: 3,
            ..Layers::default()
        };
        layers.get_mut(1).name = Some("Walls".into());
        layers.get_mut(3).hidden = true;
        layers.get_mut(4).locked = true;
        let mut d = Drawing::default();
        d.objects.push(Object::FontTable(FontTable::default()));
        assert_eq!(layers.store(&mut d), Some(1));
        assert_eq!(layers.store(&mut d), None, "updated in place");
        let back = drawfile::parse(&drawfile::write(&d)).expect("parses");
        assert_eq!(Layers::from_drawing(&back), layers);
        assert_eq!(layers.hidden_mask(), 1 << 3);
        assert_eq!(
            (layers.name(1), layers.name(2)),
            ("Walls".into(), "Layer 2".into())
        );
        assert!(!layers.usable(3) && !layers.usable(4) && layers.usable(1));
    }

    #[test]
    fn plain_layers_add_nothing() {
        let mut d = Drawing::default();
        assert_eq!(Layers::default().store(&mut d), None);
        assert!(d.objects.is_empty());
    }

    #[test]
    fn lists_layers_in_use() {
        let mut d = Drawing::default();
        let mut o = Object::Opaque(Opaque {
            high: 0,
            kind: 5,
            bbox: Bbox::default(),
            data: Vec::new(),
        });
        o.set_layer(5);
        d.objects.push(o);
        let mut layers = Layers::default();
        layers.get_mut(2).name = Some("Notes".into());
        assert_eq!(layers.listed(&d), [0, 2, 5]);
        assert_eq!(layers.free(&d), Some(1));
    }
}
