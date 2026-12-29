//! Qui implémente quoi. Une structure n'en implémente jamais une autre qui l'implémente déjà, même
//! de loin : il existe donc toujours un ordre où chacune arrive après ce qu'elle implémente.

use crate::*;
use std::collections::HashMap;

/// Longueur de la plus longue chaîne d'implémentations sous chaque classe : 0 pour celle qui
/// n'implémente aucune des autres. Se termine même sur une boucle, venue de données abîmées.
pub(crate) fn implementation_depths<'a>(
    classes: impl IntoIterator<Item = &'a Class>,
) -> HashMap<ClassId, usize> {
    let implemented: HashMap<ClassId, Vec<ClassId>> = (classes.into_iter())
        .map(|c| (c.id, implemented_classes(c)))
        .collect();
    let mut depths: HashMap<ClassId, usize> = HashMap::new();
    let mut opened: HashMap<ClassId, ()> = HashMap::new();
    for start in implemented.keys() {
        // Pile explicite : une chaîne peut être longue.
        let mut stack = vec![*start];
        while let Some(id) = stack.last().copied() {
            let below = implemented.get(&id).map_or(&[][..], Vec::as_slice);
            if depths.contains_key(&id) {
                stack.pop();
            } else if opened.insert(id, ()).is_none() {
                let unknown =
                    |id: &&ClassId| implemented.contains_key(*id) && !opened.contains_key(*id);
                stack.extend(below.iter().filter(unknown));
            } else {
                let known = below.iter().filter_map(|id| depths.get(id));
                let depth = known.max().map_or(0, |deepest| deepest + 1);
                depths.insert(id, depth);
                stack.pop();
            }
        }
    }
    depths
}

fn implemented_classes(class: &Class) -> Vec<ClassId> {
    class.implements.iter().flat_map(TypeRef::classes).collect()
}

impl Project {
    /// Une boucle ne peut venir que de données abîmées : les commandes la refusent.
    pub(crate) fn implementations_have_no_loop(&self) -> bool {
        // Dans une boucle, aucune ne peut être plus haute que celle qu'elle implémente.
        let depths = implementation_depths(self.classes());
        self.classes().all(|class| {
            let mut implemented = implemented_classes(class).into_iter();
            implemented.all(|below| depths.get(&class.id) > depths.get(&below))
        })
    }

    /// Les classes d'une boucle qui repasse par `class`, s'il y en a une.
    pub(crate) fn implementation_loop(&self, class: ClassId) -> Option<Vec<ClassId>> {
        let above = |id| self.class(id).map(implemented_classes).unwrap_or_default();
        let mut reached_from: HashMap<ClassId, ClassId> = HashMap::new();
        let mut pending = vec![class];
        while let Some(id) = pending.pop() {
            for next in above(id) {
                if next == class {
                    let path = std::iter::successors(Some(id), |id| reached_from.get(id).copied());
                    let mut path: Vec<_> = path.collect();
                    if path.last() != Some(&class) {
                        path.push(class);
                    }
                    return Some(path);
                }
                if reached_from.insert(next, id).is_none() {
                    pending.push(next);
                }
            }
        }
        None
    }
}
