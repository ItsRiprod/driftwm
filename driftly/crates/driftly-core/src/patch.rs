use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::model::{Id, Item, validate_ids};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Patch {
    #[serde(default)]
    pub put: Vec<Item>,
    #[serde(default)]
    pub remove: Vec<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<Vec<Id>>,
}

impl Patch {
    pub fn between(before: &[Item], after: &[Item]) -> Patch {
        let known: HashMap<Id, &Item> = before.iter().map(|item| (item.id, item)).collect();
        let staying: HashSet<Id> = after.iter().map(|item| item.id).collect();
        let put = after
            .iter()
            .filter(|item| known.get(&item.id) != Some(item))
            .cloned()
            .collect();
        let remove = before
            .iter()
            .map(|item| item.id)
            .filter(|id| !staying.contains(id))
            .collect();
        let kept = before
            .iter()
            .map(|item| item.id)
            .filter(|id| staying.contains(id));
        let order = (!kept.eq(after.iter().map(|item| item.id)))
            .then(|| after.iter().map(|item| item.id).collect());
        Patch { put, remove, order }
    }

    pub fn is_empty(&self) -> bool {
        self.put.is_empty() && self.remove.is_empty() && self.order.is_none()
    }

    pub fn apply(self, items: &mut Vec<Item>) -> Result<HashSet<Id>, String> {
        validate_ids(self.put.iter().map(|item| item.id))?;
        self.put.iter().try_for_each(Item::validate)?;
        let known: HashSet<Id> = items.iter().map(|item| item.id).collect();
        let removed: HashSet<Id> = self.remove.into_iter().collect();
        if let Some(missing) = removed.iter().find(|id| !known.contains(id)) {
            return Err(format!("there is no item {missing}"));
        }
        if let Some(both) = self.put.iter().find(|item| removed.contains(&item.id)) {
            return Err(format!("item {} is both put and removed", both.id));
        }
        let kept = items
            .iter()
            .map(|item| item.id)
            .filter(|id| !removed.contains(id));
        let order: Vec<Id> = match self.order {
            Some(order) => {
                let after: HashSet<Id> = kept.chain(self.put.iter().map(|item| item.id)).collect();
                validate_ids(order.iter().copied())?;
                if order.len() != after.len() || !order.iter().all(|id| after.contains(id)) {
                    return Err("the order must list every item once".into());
                }
                order
            }
            None => {
                if let Some(new) = self.put.iter().find(|item| !known.contains(&item.id)) {
                    return Err(format!("item {} is new and needs an order", new.id));
                }
                kept.collect()
            }
        };
        let mut pool: HashMap<Id, Item> = std::mem::take(items)
            .into_iter()
            .filter(|item| !removed.contains(&item.id))
            .map(|item| (item.id, item))
            .collect();
        let mut changed = removed;
        for item in self.put {
            if pool.get(&item.id) != Some(&item) {
                changed.insert(item.id);
            }
            pool.insert(item.id, item);
        }
        *items = order.iter().filter_map(|id| pool.remove(id)).collect();
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Color, Layer, Shape, Style};

    fn rect(id: Id, x: f64) -> Item {
        Item {
            id,
            layer: Layer::Below,
            shape: Shape::Rect {
                rect: crate::model::Rect::new(x, 0.0, 40.0, 40.0),
                fill: false,
                label: String::new(),
            },
            style: Style {
                color: Color([255, 255, 255, 255]),
                width: 2.0,
                font_size: 16.0,
            },
            broken: false,
            runs: Vec::new(),
            tail: false,
        }
    }

    fn ids(items: &[Item]) -> Vec<Id> {
        items.iter().map(|item| item.id).collect()
    }

    #[test]
    fn a_patch_between_two_lists_turns_the_first_into_the_second() {
        let before = vec![rect(1, 0.0), rect(2, 0.0), rect(3, 0.0)];
        let cases = [
            vec![rect(1, 0.0), rect(2, 9.0), rect(3, 0.0)],
            vec![rect(1, 0.0), rect(3, 0.0)],
            vec![rect(3, 0.0), rect(1, 0.0), rect(2, 0.0)],
            vec![rect(1, 0.0), rect(4, 0.0), rect(2, 0.0), rect(3, 0.0)],
            Vec::new(),
        ];
        for after in cases {
            let patch = Patch::between(&before, &after);
            let mut items = before.clone();
            patch.apply(&mut items).unwrap();
            assert_eq!(items, after);
        }
    }

    #[test]
    fn a_patch_carries_only_what_changed() {
        let before = vec![rect(1, 0.0), rect(2, 0.0), rect(3, 0.0)];
        assert!(Patch::between(&before, &before).is_empty());
        let moved = Patch::between(&before, &[rect(1, 0.0), rect(2, 5.0), rect(3, 0.0)]);
        assert_eq!(ids(&moved.put), vec![2]);
        assert!(moved.remove.is_empty() && moved.order.is_none());
        let dropped = Patch::between(&before, &[rect(1, 0.0), rect(3, 0.0)]);
        assert!(dropped.put.is_empty() && dropped.order.is_none());
        assert_eq!(dropped.remove, vec![2]);
    }

    #[test]
    fn a_patch_reports_the_items_it_changed() {
        let mut items = vec![rect(1, 0.0), rect(2, 0.0), rect(3, 0.0)];
        let patch = Patch {
            put: vec![rect(1, 0.0), rect(2, 7.0)],
            remove: vec![3],
            order: None,
        };
        let changed = patch.apply(&mut items).unwrap();
        assert_eq!(changed, HashSet::from([2, 3]));
        assert_eq!(ids(&items), vec![1, 2]);
    }

    #[test]
    fn a_patch_that_does_not_fit_leaves_the_items_alone() {
        let before = vec![rect(1, 0.0), rect(2, 0.0)];
        let wrong = [
            Patch {
                remove: vec![9],
                ..Patch::default()
            },
            Patch {
                put: vec![rect(3, 0.0)],
                ..Patch::default()
            },
            Patch {
                put: vec![rect(2, 0.0)],
                remove: vec![2],
                ..Patch::default()
            },
            Patch {
                order: Some(vec![1]),
                ..Patch::default()
            },
            Patch {
                order: Some(vec![1, 1]),
                ..Patch::default()
            },
            Patch {
                put: vec![rect(1, 0.0), rect(1, 3.0)],
                ..Patch::default()
            },
        ];
        for patch in wrong {
            let mut items = before.clone();
            assert!(patch.clone().apply(&mut items).is_err(), "{patch:?}");
            assert_eq!(items, before);
        }
    }
}
